use std::{
    collections::{BTreeMap, HashMap},
    fs::File,
    path::Path,
};

use containr::{
    edit::{EditEntry, EditList},
    mp4::{Demuxer, MuxOptions, Muxer, PacketIn, SampleEntrySpec, TrackSpec, VisualCodec},
    CodecConfig, Packet, Track, TrackKind,
};
use rusty_h264::{Decoder, Encoder, EncoderConfig, Preset};

const MAX_VIDEO_BYTES: u64 = 512 * 1024 * 1024;
const MAX_B_FRAME_REORDER: usize = 16;

struct OutputCleanup<'a> {
    path: &'a Path,
    keep: bool,
}

impl Drop for OutputCleanup<'_> {
    fn drop(&mut self) {
        if !self.keep {
            let _ = std::fs::remove_file(self.path);
        }
    }
}

/// Re-encodes MP4/MOV H.264 without FFmpeg, preserving compatible tracks.
/// B-frame presentation order is reconstructed from POC with a 16-frame reorder cap.
pub fn transcode_mp4(
    input: &str,
    out: &Path,
    quality: u8,
    small: bool,
    mut progress: impl FnMut(f64),
) -> Result<(), String> {
    if quality > 100 {
        return Err("Kualitas video harus 0–100".into());
    }
    let input_size = std::fs::metadata(input).map_err(|e| e.to_string())?.len();
    if input_size > MAX_VIDEO_BYTES {
        return Err("Video terlalu besar untuk diproses".into());
    }
    let target = File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .open(out)
        .map_err(|e| e.to_string())?;
    let mut target = Some(target);
    let mut cleanup = OutputCleanup {
        path: out,
        keep: false,
    };
    let mut demux = Demuxer::open_path(input).map_err(|e| e.to_string())?;
    let video_tracks: Vec<&Track> = demux
        .tracks()
        .iter()
        .filter(|track| track.kind == TrackKind::Video)
        .collect();
    if video_tracks.len() != 1 {
        let entries = video_tracks
            .iter()
            .flat_map(|track| track.sample_entries.iter())
            .map(|entry| String::from_utf8_lossy(&entry.fourcc.0).into_owned())
            .collect::<Vec<_>>();
        return Err(format!("Ditemukan {} track video dengan sample entry [{}]; didukung satu track video dengan satu sample entry avc1/avc3 ber-avcC valid", video_tracks.len(), entries.join(", ")));
    }
    let video_track = video_tracks[0].clone();
    validate_video_edit_list(&video_track.edit_list)?;
    let entries = &video_track.sample_entries;
    if entries.len() != 1 || !matches!(&entries[0].fourcc.0, b"avc1" | b"avc3") {
        let fourccs = entries
            .iter()
            .map(|entry| String::from_utf8_lossy(&entry.fourcc.0).into_owned())
            .collect::<Vec<_>>();
        return Err(format!("Track video memiliki {} sample entry [{}]; didukung satu avc1 atau avc3 dengan avcC valid", entries.len(), fourccs.join(", ")));
    }
    let entry = &entries[0];
    let CodecConfig::Avc(avcc) = entry
        .codec_config
        .as_ref()
        .ok_or("Konfigurasi H.264 hilang")?
    else {
        return Err("Konfigurasi H.264 tidak valid".into());
    };
    let (nal_length_size, sps, pps) = parse_avcc(avcc)?;
    let video_packets: Vec<Packet> = demux
        .track_packets(video_track.id)
        .map_err(|e| e.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())?;
    if video_packets
        .iter()
        .any(|packet| packet.description_index != 1)
    {
        return Err("Track video memakai sample description selain 1; hanya satu konfigurasi avc1/avc3 yang didukung".into());
    }
    if video_packets.is_empty() || !video_packets[0].sync {
        return Err("Track video kosong atau tidak diawali frame keyframe".into());
    }
    let width = entry.video.ok_or("Ukuran video tidak tersedia")?.width as usize;
    let height = entry.video.ok_or("Ukuran video tidak tersedia")?.height as usize;
    if width == 0 || height == 0 || (width as u64) * (height as u64) * 3 / 2 > MAX_VIDEO_BYTES {
        return Err("Resolusi video tidak didukung".into());
    }
    let all_packets: Vec<Packet> = demux
        .packets()
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())?;

    let mut config = EncoderConfig::new(width, height);
    config.qp = (51 - (quality as u16 * 51 / 100)) as u8;
    config.lookahead = 0;
    config.scenecut = 0;
    config.preset = if small { Preset::Quality } else { Preset::Fast };
    let mut encoder = Encoder::new(config).map_err(|e| e.to_string())?;
    let mut decoder = Decoder::new();
    let mut queue = BTreeMap::new();
    let mut mux: Option<Muxer<File>> = None;
    let mut ids = HashMap::new();
    let mut next_pts: Option<i64> = None;
    let mut last_poc: Option<i32> = None;
    let total = (video_packets.len()
        + all_packets
            .iter()
            .filter(|p| p.track_id != video_track.id)
            .count())
    .max(1) as f64;
    let mut done = 0usize;
    let movie_timescale = if video_track.edit_list.is_empty() {
        MuxOptions::default().movie_timescale
    } else {
        video_track.edit_list.movie_timescale
    };
    let metadata = demux.metadata().to_vec();
    let chapters = demux.chapters().to_vec();
    let track_specs: Vec<_> = demux
        .tracks()
        .iter()
        .map(|track| {
            Ok((
                track.id,
                TrackSpec::copy_from(track).map_err(|e| e.to_string())?,
            ))
        })
        .collect::<Result<_, String>>()?;
    let mut emit = |packet: &Packet, frame: rusty_h264::YuvFrame| -> Result<(), String> {
        let encoded = encoder.encode(&frame);
        if encoded.is_empty() {
            return Err("Encoder H.264 menahan frame".into());
        }
        let (avcc, sample, _) = encoded_sample(&encoded)?;
        if packet.duration.unwrap_or(0) == 0
            || next_pts.is_some_and(|expected| packet.pts != expected)
        {
            return Err("Timestamp video tidak kontigu; mux DTS=PTS tidak aman".into());
        }
        next_pts = Some(
            packet
                .pts
                .checked_add(packet.duration.unwrap() as i64)
                .ok_or("Timestamp video meluap")?,
        );
        if mux.is_none() {
            if avcc.is_empty() {
                return Err("Encoder H.264 tidak menghasilkan konfigurasi SPS/PPS".into());
            }
            let mut output = Muxer::new(
                target.take().ok_or("Muxer target hilang")?,
                MuxOptions {
                    faststart: true,
                    movie_timescale,
                    ..MuxOptions::default()
                },
            )
            .map_err(|e| e.to_string())?;
            output
                .set_metadata(metadata.clone())
                .map_err(|e| e.to_string())?;
            output
                .set_chapters(chapters.clone())
                .map_err(|e| e.to_string())?;
            for (track_id, mut spec) in track_specs.iter().cloned() {
                if track_id == video_track.id {
                    spec.sample_entry = SampleEntrySpec::Visual {
                        codec: VisualCodec::Avc,
                        config: avcc.clone(),
                        width: width as u16,
                        height: height as u16,
                    };
                }
                ids.insert(track_id, output.add_track(spec).map_err(|e| e.to_string())?);
            }
            mux = Some(output);
        }
        let id = *ids
            .get(&video_track.id)
            .ok_or("Track output tidak ditemukan")?;
        mux.as_mut()
            .ok_or("Muxer belum siap")?
            .write_packet(
                id,
                &PacketIn {
                    data: &sample,
                    pts: packet.pts,
                    dts: packet.pts,
                    duration: packet.duration,
                    sync: is_idr(&sample),
                },
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    };
    for (index, packet) in video_packets.iter().enumerate() {
        if packet.sync {
            while let Some((_, (queued_packet, frame))) = queue.pop_first() {
                emit(queued_packet, frame)?;
            }
            last_poc = None;
        }
        let data = demux.read_packet(packet).map_err(|e| e.to_string())?;
        let frame = decoder
            .decode(&avcc_to_annex_b(
                &data,
                nal_length_size,
                &sps,
                &pps,
                index == 0,
            )?)
            .map_err(|e| e.to_string())?
            .ok_or("Frame H.264 tidak menghasilkan gambar")?;
        let poc = decoder.last_poc();
        if queue.insert(poc, (packet, frame)).is_some() {
            return Err("POC H.264 duplikat; pairing timestamp tidak aman".into());
        }
        if queue.len() > MAX_B_FRAME_REORDER {
            let (poc, (queued_packet, frame)) = queue.pop_first().ok_or("Antrean POC kosong")?;
            ensure_poc_after(&mut last_poc, poc)?;
            emit(queued_packet, frame)?;
        }
        done += 1;
        progress(0.05 + done as f64 / total * 0.9);
    }
    while let Some((poc, (packet, frame))) = queue.pop_first() {
        ensure_poc_after(&mut last_poc, poc)?;
        emit(packet, frame)?;
    }
    drop(emit);
    let mut mux = mux
        .take()
        .ok_or("Encoder H.264 tidak menghasilkan sampel")?;
    for packet in all_packets.iter().filter(|p| p.track_id != video_track.id) {
        let id = *ids
            .get(&packet.track_id)
            .ok_or("Track output tidak ditemukan")?;
        let bytes = demux.read_packet(packet).map_err(|e| e.to_string())?;
        mux.write_packet(
            id,
            &PacketIn {
                data: &bytes,
                pts: packet.pts,
                dts: packet.dts.unwrap_or(packet.pts),
                duration: packet.duration,
                sync: packet.sync,
            },
        )
        .map_err(|e| e.to_string())?;
        done += 1;
        progress(0.05 + done as f64 / total * 0.9);
    }
    mux.finish().map_err(|e| e.to_string())?;
    cleanup.keep = true;
    Ok(())
}

#[cfg(test)]
fn bounded_poc_order(pocs: &[i32]) -> Result<Vec<usize>, String> {
    let mut queue = BTreeMap::new();
    let mut order = Vec::with_capacity(pocs.len());
    for (index, &poc) in pocs.iter().enumerate() {
        if queue.insert(poc, index).is_some() {
            return Err("POC H.264 duplikat; pairing timestamp tidak aman".into());
        }
        if queue.len() > MAX_B_FRAME_REORDER {
            order.push(queue.pop_first().ok_or("Antrean POC kosong")?.1);
        }
    }
    order.extend(queue.into_values());
    let mut sorted = pocs.to_vec();
    sorted.sort_unstable();
    if order.iter().map(|&index| pocs[index]).collect::<Vec<_>>() != sorted {
        return Err(format!(
            "Urutan B-frame melampaui batas antrean {} frame",
            MAX_B_FRAME_REORDER
        ));
    }
    Ok(order)
}

fn ensure_poc_after(last: &mut Option<i32>, poc: i32) -> Result<(), String> {
    if last.is_some_and(|previous| poc <= previous) {
        return Err("POC H.264 tidak meningkat; pairing timestamp tidak aman".into());
    }
    *last = Some(poc);
    Ok(())
}

fn validate_video_edit_list(edit_list: &EditList) -> Result<(), String> {
    let entries = &edit_list.entries;
    let supported = match entries.as_slice() {
        [] => true,
        [media] => !media.is_empty(),
        [empty, media] => empty.is_empty() && !media.is_empty(),
        _ => false,
    };
    if (!entries.is_empty() && edit_list.movie_timescale == 0)
        || !supported
        || entries.iter().any(|entry| {
            entry.media_rate != EditEntry::NORMAL_RATE
                || (!entry.is_empty() && entry.media_time < 0)
        })
    {
        return Err("Edit list video tidak didukung; hanya satu edit media normal, dengan opsi jeda kosong di awal".into());
    }
    Ok(())
}

fn parse_avcc(data: &[u8]) -> Result<(usize, Vec<u8>, Vec<u8>), String> {
    if data.len() < 7 || data[0] != 1 {
        return Err("avcC H.264 tidak valid".into());
    }
    let nal_length_size = (data[4] as usize & 3) + 1;
    let mut pos = 6;
    let sps_count = (data[5] & 31) as usize;
    let sps = read_nal_config(data, &mut pos, sps_count)?;
    let pps_count = *data.get(pos).ok_or("avcC tanpa PPS")? as usize;
    pos += 1;
    let pps = read_nal_config(data, &mut pos, pps_count)?;
    if sps.is_empty() || pps.is_empty() {
        return Err("avcC tidak memiliki SPS/PPS".into());
    }
    Ok((nal_length_size, sps[0].clone(), pps[0].clone()))
}

fn read_nal_config(data: &[u8], pos: &mut usize, count: usize) -> Result<Vec<Vec<u8>>, String> {
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let end = pos.checked_add(2).ok_or("avcC terlalu besar")?;
        let len = u16::from_be_bytes(
            data.get(*pos..end)
                .ok_or("avcC terpotong")?
                .try_into()
                .unwrap(),
        ) as usize;
        *pos = end;
        let end = pos.checked_add(len).ok_or("avcC terlalu besar")?;
        out.push(data.get(*pos..end).ok_or("avcC terpotong")?.to_vec());
        *pos = end;
    }
    Ok(out)
}

fn avcc_to_annex_b(
    sample: &[u8],
    length_size: usize,
    sps: &[u8],
    pps: &[u8],
    first: bool,
) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(sample.len() + sps.len() + pps.len() + 8);
    if first {
        for nal in [sps, pps] {
            out.extend_from_slice(&[0, 0, 0, 1]);
            out.extend_from_slice(nal);
        }
    }
    let mut pos = 0;
    while pos < sample.len() {
        let end = pos.checked_add(length_size).ok_or("NAL terlalu besar")?;
        let length_bytes = sample.get(pos..end).ok_or("Sample H.264 terpotong")?;
        let len = length_bytes
            .iter()
            .fold(0usize, |n, b| (n << 8) | *b as usize);
        if len == 0 {
            return Err("NAL H.264 kosong".into());
        }
        pos = end;
        let end = pos.checked_add(len).ok_or("NAL terlalu besar")?;
        let nal = sample.get(pos..end).ok_or("Sample H.264 terpotong")?;
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(nal);
        pos = end;
    }
    Ok(out)
}

fn split_annex_b(data: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= data.len() {
        if data[i..].starts_with(&[0, 0, 0, 1]) {
            starts.push((i, 4));
            i += 4;
        } else if data[i..].starts_with(&[0, 0, 1]) {
            starts.push((i, 3));
            i += 3;
        } else {
            i += 1;
        }
    }
    starts
        .iter()
        .enumerate()
        .filter_map(|(index, &(start, prefix))| {
            let end = starts.get(index + 1).map_or(data.len(), |next| next.0);
            (start + prefix < end).then_some(&data[start + prefix..end])
        })
        .collect()
}

fn encoded_sample(data: &[u8]) -> Result<(Vec<u8>, Vec<u8>, bool), String> {
    let nals = split_annex_b(data);
    let sps = nals.iter().find(|nal| !nal.is_empty() && nal[0] & 31 == 7);
    let pps = nals.iter().find(|nal| !nal.is_empty() && nal[0] & 31 == 8);
    let avcc = match (sps, pps) {
        (Some(sps), Some(pps)) if sps.len() >= 4 => {
            if sps.len() > u16::MAX as usize || pps.len() > u16::MAX as usize {
                return Err("Parameter H.264 terlalu besar".into());
            }
            let mut config = vec![1, sps[1], sps[2], sps[3], 0xff, 0xe1];
            config.extend_from_slice(&(sps.len() as u16).to_be_bytes());
            config.extend_from_slice(sps);
            config.push(1);
            config.extend_from_slice(&(pps.len() as u16).to_be_bytes());
            config.extend_from_slice(pps);
            config
        }
        _ => Vec::new(),
    };
    let mut sample = Vec::new();
    let mut idr = false;
    for nal in nals {
        let kind = nal[0] & 31;
        if kind == 7 || kind == 8 {
            continue;
        }
        idr |= kind == 5;
        let len = u32::try_from(nal.len()).map_err(|_| "NAL H.264 terlalu besar")?;
        sample.extend_from_slice(&len.to_be_bytes());
        sample.extend_from_slice(nal);
    }
    if sample.is_empty() {
        return Err("Encoder menghasilkan frame kosong".into());
    }
    Ok((avcc, sample, idr))
}

fn is_idr(sample: &[u8]) -> bool {
    let mut pos = 0;
    while pos + 4 <= sample.len() {
        let len = u32::from_be_bytes(sample[pos..pos + 4].try_into().unwrap()) as usize;
        pos += 4;
        let Some(end) = pos.checked_add(len) else {
            return false;
        };
        let Some(nal) = sample.get(pos..end) else {
            return false;
        };
        if nal.first().is_some_and(|b| b & 31 == 5) {
            return true;
        }
        pos = end;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::{bounded_poc_order, encoded_sample, ensure_poc_after, is_idr, transcode_mp4};
    use containr::{
        edit::{EditEntry, EditList},
        mp4::{MuxOptions, Muxer, PacketIn, SampleEntrySpec, TrackSpec, VisualCodec},
        TrackKind,
    };
    use rusty_h264::{Encoder, EncoderConfig, YuvFrame};
    use std::{
        fs::File,
        path::Path,
        time::{SystemTime, UNIX_EPOCH},
    };

    #[test]
    fn transcodes_mp4_with_empty_and_media_edit() {
        let root = std::env::temp_dir().join(format!(
            "forging-video-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let input = root.join("source.mp4");
        let output = root.join("output.mp4");
        let mut config = EncoderConfig::new(32, 32);
        config.lookahead = 0;
        config.scenecut = 0;
        let mut encoder = Encoder::new(config).unwrap();
        let frame = YuvFrame::black(32, 32);
        let encoded: Vec<_> = (0..4).map(|_| encoder.encode(&frame)).collect();
        let (avcc, first_sample, first_sync) = encoded_sample(&encoded[0]).unwrap();
        let file = File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&input)
            .unwrap();
        let mut mux = Muxer::new(
            file,
            MuxOptions {
                movie_timescale: 30,
                ..MuxOptions::default()
            },
        )
        .unwrap();
        let mut spec = TrackSpec::new(
            TrackKind::Video,
            30,
            SampleEntrySpec::Visual {
                codec: VisualCodec::Avc,
                config: avcc,
                width: 32,
                height: 32,
            },
        );
        spec.default_duration = Some(1);
        spec.edit_list = EditList {
            movie_timescale: 30,
            entries: vec![
                EditEntry {
                    segment_duration: 1,
                    media_time: EditEntry::EMPTY_MEDIA_TIME,
                    media_rate: EditEntry::NORMAL_RATE,
                },
                EditEntry {
                    segment_duration: 3,
                    media_time: 1,
                    media_rate: EditEntry::NORMAL_RATE,
                },
            ],
        };
        let expected_edits = spec.edit_list.clone();
        let id = mux.add_track(spec).unwrap();
        for (index, bits) in encoded.iter().enumerate() {
            let (_, sample, sync) = if index == 0 {
                (Vec::new(), first_sample.clone(), first_sync)
            } else {
                encoded_sample(bits).unwrap()
            };
            mux.write_packet(
                id,
                &PacketIn {
                    data: &sample,
                    pts: index as i64,
                    dts: index as i64,
                    duration: Some(1),
                    sync,
                },
            )
            .unwrap();
        }
        mux.finish().unwrap();
        let avc3_input = root.join("source-avc3.mp4");
        let mut avc3_bytes = std::fs::read(&input).unwrap();
        let entry = avc3_bytes
            .windows(4)
            .position(|bytes| bytes == b"avc1")
            .unwrap();
        avc3_bytes[entry..entry + 4].copy_from_slice(b"avc3");
        std::fs::write(&avc3_input, avc3_bytes).unwrap();
        let avc3_output = root.join("output-avc3.mp4");
        transcode_mp4(
            avc3_input.to_str().unwrap(),
            &avc3_output,
            65,
            false,
            |_| {},
        )
        .unwrap();
        let avc3_result = containr::mp4::Demuxer::open_path(&avc3_output).unwrap();
        assert_eq!(avc3_result.tracks()[0].sample_entries[0].fourcc.0, *b"avc1");
        drop(avc3_result);
        transcode_mp4(input.to_str().unwrap(), &output, 65, false, |_| {}).unwrap();
        let result = containr::mp4::Demuxer::open_path(&output).unwrap();
        assert_eq!(result.tracks().len(), 1);
        assert_eq!(result.tracks()[0].edit_list, expected_edits);
        let packets: Vec<_> = result
            .track_packets(1)
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(packets.len(), 4);
        assert_eq!(
            packets.iter().map(|packet| packet.pts).collect::<Vec<_>>(),
            [0, 1, 2, 3]
        );
        drop(result);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn transcodes_synthetic_b_frames_in_presentation_order() {
        use rusty_h264::Profile;
        let root = std::env::temp_dir().join(format!(
            "forging-bframe-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let input = root.join("bframes.mp4");
        let output = root.join("transcoded.mp4");
        let frames: Vec<_> = (0..9)
            .map(|i| {
                let mut frame = YuvFrame::black(32, 32);
                for (x, pixel) in frame.y.iter_mut().enumerate() {
                    *pixel = (x as u8).wrapping_add((i * 13) as u8);
                }
                frame
            })
            .collect();
        let mut config = EncoderConfig::new(32, 32);
        config.profile = Profile::Main;
        config.bframes = 2;
        config.bframes_adaptive = false;
        let encoded = Encoder::new(config).unwrap().encode_all(&frames).unwrap();
        let (avcc, first_sample, _) = encoded_sample(&encoded[0]).unwrap();
        let mut decoder = rusty_h264::Decoder::new();
        let (length_size, sps, pps) = super::parse_avcc(&avcc).unwrap();
        let mut pocs = Vec::new();
        for (i, bits) in encoded.iter().enumerate() {
            decoder
                .decode(
                    &super::avcc_to_annex_b(
                        &encoded_sample(bits).unwrap().1,
                        length_size,
                        &sps,
                        &pps,
                        i == 0,
                    )
                    .unwrap(),
                )
                .unwrap()
                .unwrap();
            pocs.push(decoder.last_poc());
        }
        assert!(
            pocs.windows(2).any(|pair| pair[0] > pair[1]),
            "fixture must contain decode/display reordering"
        );
        let mut display_pocs = pocs.clone();
        display_pocs.sort_unstable();
        let file = File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&input)
            .unwrap();
        let mut mux = Muxer::new(
            file,
            MuxOptions {
                movie_timescale: 30,
                ..MuxOptions::default()
            },
        )
        .unwrap();
        let mut spec = TrackSpec::new(
            TrackKind::Video,
            30,
            SampleEntrySpec::Visual {
                codec: VisualCodec::Avc,
                config: avcc,
                width: 32,
                height: 32,
            },
        );
        spec.default_duration = Some(1);
        let id = mux.add_track(spec).unwrap();
        let mut next_dts = 0i64;
        let mut display_pts = 0i64;
        let mut presentation_pts = Vec::new();
        let mut presentation_durations = Vec::new();
        for _ in &display_pocs {
            presentation_pts.push(display_pts);
            let duration = (presentation_durations.len() % 3 + 1) as u64;
            presentation_durations.push(duration);
            display_pts += duration as i64;
        }
        for (i, bits) in encoded.iter().enumerate() {
            let sample = if i == 0 {
                first_sample.clone()
            } else {
                encoded_sample(bits).unwrap().1
            };
            let rank = display_pocs.iter().position(|poc| *poc == pocs[i]).unwrap();
            let duration = presentation_durations[rank];
            mux.write_packet(
                id,
                &PacketIn {
                    data: &sample,
                    pts: presentation_pts[rank],
                    dts: next_dts,
                    duration: Some(duration),
                    sync: is_idr(&sample),
                },
            )
            .unwrap();
            next_dts += duration as i64;
        }
        mux.finish().unwrap();
        transcode_mp4(input.to_str().unwrap(), &output, 65, false, |_| {}).unwrap();
        let mut result = containr::mp4::Demuxer::open_path(&output).unwrap();
        let packets: Vec<_> = result
            .track_packets(1)
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(packets.len(), frames.len());
        assert_eq!(
            packets.iter().map(|p| p.pts).collect::<Vec<_>>(),
            presentation_pts
        );
        assert!(packets.iter().all(|p| p.dts == Some(p.pts)));
        assert_eq!(
            packets
                .iter()
                .map(|p| p.duration.unwrap())
                .collect::<Vec<_>>(),
            presentation_durations
        );
        let (_, out_sps, out_pps) = super::parse_avcc(
            match result.tracks()[0].sample_entries[0]
                .codec_config
                .as_ref()
                .unwrap()
            {
                containr::CodecConfig::Avc(avcc) => avcc,
                _ => panic!("output is not AVC"),
            },
        )
        .unwrap();
        let mut output_decoder = rusty_h264::Decoder::new();
        for (index, packet) in packets.iter().enumerate() {
            let data = result.read_packet(packet).unwrap();
            assert!(output_decoder
                .decode(&super::avcc_to_annex_b(&data, 4, &out_sps, &out_pps, index == 0).unwrap())
                .unwrap()
                .is_some());
        }
        drop(result);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn bounds_poc_reorder_and_rejects_excess_depth() {
        assert_eq!(
            bounded_poc_order(&[0, 4, 2, 6, 8]).unwrap(),
            [0, 2, 1, 3, 4]
        );
        let deep = (0..=super::MAX_B_FRAME_REORDER as i32 + 1)
            .map(|i| if i == 0 { 0 } else { i + 1 })
            .chain(std::iter::once(1))
            .collect::<Vec<_>>();
        assert!(bounded_poc_order(&deep).is_err());
        assert!(bounded_poc_order(&[0, 2, 2]).is_err());
    }

    #[test]
    fn rejects_non_monotonic_emitted_poc() {
        let mut last = None;
        ensure_poc_after(&mut last, 3).unwrap();
        assert!(ensure_poc_after(&mut last, 2).is_err());
        assert!(ensure_poc_after(&mut last, 3).is_err());
    }

    #[test]
    fn rejects_quality_outside_range() {
        assert!(
            transcode_mp4("missing.mp4", Path::new("out.mp4"), 101, false, |_| {})
                .unwrap_err()
                .contains("0–100")
        );
    }
}
