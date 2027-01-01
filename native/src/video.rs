use std::{collections::HashMap, fs::File, path::Path};

use containr::{
    edit::{EditEntry, EditList},
    mp4::{Demuxer, MuxOptions, Muxer, PacketIn, SampleEntrySpec, TrackSpec, VisualCodec},
    CodecConfig, Packet, Track, TrackKind,
};
use rusty_h264::{Decoder, Encoder, EncoderConfig, Preset};

const MAX_VIDEO_BYTES: u64 = 512 * 1024 * 1024;

/// Re-encodes ordinary MP4/MOV H.264 without FFmpeg, preserving compatible tracks.
/// Inputs with B-frame timing or unsupported edit lists are refused.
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
        return Err(format!(
            "Ditemukan {} track video dengan sample entry [{}]; didukung satu track video dengan satu sample entry avc1/avc3 ber-avcC valid",
            video_tracks.len(),
            entries.join(", ")
        ));
    }
    let video_track = video_tracks[0].clone();
    validate_video_edit_list(&video_track.edit_list)?;
    let entries = &video_track.sample_entries;
    if entries.len() != 1 || !matches!(&entries[0].fourcc.0, b"avc1" | b"avc3") {
        let fourccs = entries
            .iter()
            .map(|entry| String::from_utf8_lossy(&entry.fourcc.0).into_owned())
            .collect::<Vec<_>>();
        return Err(format!(
            "Track video memiliki {} sample entry [{}]; didukung satu avc1 atau avc3 dengan avcC valid",
            entries.len(),
            fourccs.join(", ")
        ));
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
        return Err(
            "Track video memakai sample description selain 1; hanya satu konfigurasi avc1/avc3 yang didukung"
                .into(),
        );
    }
    if video_packets.is_empty() || !video_packets[0].sync {
        return Err("Track video kosong atau tidak diawali frame keyframe".into());
    }
    if video_packets.iter().any(|p| p.dts != Some(p.pts)) {
        return Err("Video memakai B-frame; pemetaan timestamp aman belum tersedia".into());
    }
    let width = entry.video.ok_or("Ukuran video tidak tersedia")?.width as usize;
    let height = entry.video.ok_or("Ukuran video tidak tersedia")?.height as usize;
    if width == 0 || height == 0 || (width as u64) * (height as u64) * 3 / 2 > MAX_VIDEO_BYTES {
        return Err("Resolusi video tidak didukung".into());
    }

    let mut decoder = Decoder::new();
    let mut config = EncoderConfig::new(width, height);
    config.qp = (51 - (quality as u16 * 51 / 100)) as u8;
    config.lookahead = 0;
    config.scenecut = 0;
    config.preset = if small { Preset::Quality } else { Preset::Fast };
    let mut encoder = Encoder::new(config).map_err(|e| e.to_string())?;

    let all_packets: Vec<Packet> = demux
        .packets()
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())?;
    let first = *video_packets.first().ok_or("Track video kosong")?;
    let first_data = demux.read_packet(&first).map_err(|e| e.to_string())?;
    let first_frame = decoder
        .decode(&avcc_to_annex_b(
            &first_data,
            nal_length_size,
            &sps,
            &pps,
            true,
        )?)
        .map_err(|e| e.to_string())?
        .ok_or("Frame H.264 pertama tidak dapat didekode")?;
    let first_encoded = encoder.encode(&first_frame);
    if first_encoded.is_empty() {
        return Err("Encoder H.264 menahan frame pertama".into());
    }
    let (config_bytes, first_sample, _) = encoded_sample(&first_encoded)?;
    if config_bytes.is_empty() {
        return Err("Encoder H.264 tidak menghasilkan konfigurasi SPS/PPS".into());
    }

    let target = File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .open(out)
        .map_err(|e| e.to_string())?;
    let mut mux = Muxer::new(
        target,
        MuxOptions {
            faststart: true,
            movie_timescale: if video_track.edit_list.is_empty() {
                MuxOptions::default().movie_timescale
            } else {
                video_track.edit_list.movie_timescale
            },
            ..MuxOptions::default()
        },
    )
    .map_err(|e| e.to_string())?;
    mux.set_metadata(demux.metadata().to_vec())
        .map_err(|e| e.to_string())?;
    mux.set_chapters(demux.chapters().to_vec())
        .map_err(|e| e.to_string())?;
    let mut ids = HashMap::new();
    for track in demux.tracks() {
        let mut spec = TrackSpec::copy_from(track).map_err(|e| e.to_string())?;
        if track.id == video_track.id {
            spec.sample_entry = SampleEntrySpec::Visual {
                codec: VisualCodec::Avc,
                config: config_bytes.clone(),
                width: width as u16,
                height: height as u16,
            };
        }
        ids.insert(track.id, mux.add_track(spec).map_err(|e| e.to_string())?);
    }

    let total = all_packets.len().max(1) as f64;
    let mut done = 0usize;
    for packet in all_packets {
        let id = *ids
            .get(&packet.track_id)
            .ok_or("Track output tidak ditemukan")?;
        if packet.track_id == video_track.id {
            let sample = if packet.index == first.index {
                first_sample.clone()
            } else {
                let data = demux.read_packet(&packet).map_err(|e| e.to_string())?;
                let frame = decoder
                    .decode(&avcc_to_annex_b(&data, nal_length_size, &sps, &pps, false)?)
                    .map_err(|e| e.to_string())?
                    .ok_or("Frame H.264 tidak menghasilkan gambar")?;
                let encoded = encoder.encode(&frame);
                if encoded.is_empty() {
                    return Err("Encoder H.264 menahan frame".into());
                }
                encoded_sample(&encoded)?.1
            };
            mux.write_packet(
                id,
                &PacketIn {
                    data: &sample,
                    pts: packet.pts,
                    dts: packet.dts.unwrap_or(packet.pts),
                    duration: packet.duration,
                    sync: is_idr(&sample),
                },
            )
            .map_err(|e| e.to_string())?;
        } else {
            let bytes = demux.read_packet(&packet).map_err(|e| e.to_string())?;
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
        }
        done += 1;
        progress(done as f64 / total);
    }
    mux.finish().map_err(|e| e.to_string())?;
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
        let nal = sample.get(pos..end).ok_or("NAL H.264 terpotong")?;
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
    use super::{encoded_sample, transcode_mp4};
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
                .as_nanos(),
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
    fn rejects_quality_outside_range() {
        assert!(
            transcode_mp4("missing.mp4", Path::new("out.mp4"), 101, false, |_| {})
                .unwrap_err()
                .contains("0–100")
        );
    }
}
