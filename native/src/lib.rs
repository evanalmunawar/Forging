mod meta;
mod pdf;
mod video;

use image::{
    codecs::{
        jpeg::JpegEncoder,
        png::{CompressionType, FilterType, PngEncoder},
    },
    DynamicImage, ImageDecoder, ImageReader, Rgb, RgbImage,
};
use serde::Deserialize;
use std::ffi::{c_char, CStr, CString};
use std::{fs, path::Path};

/// Batas memori hasil decode supaya HP tidak kehabisan RAM.
const MAX_DECODED: u64 = 384 * 1024 * 1024;

#[derive(Deserialize)]
struct Job {
    #[serde(default)]
    kind: Option<String>,
    input: String,
    out_dir: String,
    format: String,
    quality: u8,
    #[serde(default)]
    small: bool,
}

fn process(json: &str) -> Result<String, String> {
    let job: Job = serde_json::from_str(json).map_err(|e| e.to_string())?;
    if let Some(kind) = job.kind.as_deref() {
        if kind != "video" || job.format != "mp4" {
            return Err("Jenis proses atau format video belum didukung".into());
        }
        let before = fs::metadata(&job.input).map_err(|e| e.to_string())?.len();
        let path = output_path(&job.input, &job.out_dir, &job.format);
        if let Err(error) = video::transcode_mp4(&job.input, &path, job.quality, job.small, |_| {}) {
            let _ = fs::remove_file(&path);
            return Err(error);
        }
        let after = fs::metadata(&path).map_err(|e| e.to_string())?.len();
        if after >= before {
            let _ = fs::remove_file(&path);
            return Err("Video sudah optimal, hasil kompresi tidak lebih kecil".into());
        }
        return Ok(serde_json::json!({"path": path, "before": before, "after": after}).to_string());
    }
    let q = job.quality.clamp(1, 100);
    let out = if job.format == "pdf" {
        pdf::compress(&job.input, q)?
    } else {
        encode(&job, q)?
    };
    let before = fs::metadata(&job.input).map_err(|e| e.to_string())?.len();
    let same = Path::new(&job.input)
        .extension()
        .is_some_and(|x| x.eq_ignore_ascii_case(&job.format));
    if same && out.len() as u64 >= before {
        return Err("File sudah optimal, tidak disimpan ulang".into());
    }

    let out = if job.format == "pdf" {
        out
    } else {
        meta::finish(&job.input, out)
    };

    // File asli tidak pernah ditimpa.
    let path = output_path(&job.input, &job.out_dir, &job.format);
    fs::write(&path, &out).map_err(|e| e.to_string())?;
    Ok(serde_json::json!({"path": path, "before": before, "after": out.len()}).to_string())
}

fn output_path(input: &str, out_dir: &str, format: &str) -> std::path::PathBuf {
    let stem = Path::new(input)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("forging");
    let mut path = Path::new(out_dir).join(format!("{stem}_forging.{format}"));
    let mut n = 2;
    while path.exists() {
        path = Path::new(out_dir).join(format!("{stem}_forging{n}.{format}"));
        n += 1;
    }
    path
}

fn encode(job: &Job, q: u8) -> Result<Vec<u8>, String> {
    let e = |e: image::ImageError| e.to_string();
    let mut dec = ImageReader::open(&job.input)
        .and_then(|r| r.with_guessed_format())
        .map_err(|e| e.to_string())?
        .into_decoder()
        .map_err(e)?;
    if dec.total_bytes() > MAX_DECODED {
        return Err("Gambar terlalu besar untuk diproses".into());
    }
    let orientation = dec.orientation().map_err(e)?;
    let mut img = DynamicImage::from_decoder(dec).map_err(e)?;
    img.apply_orientation(orientation);

    let mut out = Vec::new();
    match job.format.as_str() {
        "jpg" => JpegEncoder::new_with_quality(&mut out, q)
            .encode_image(&flatten(&img))
            .map_err(e)?,
        "png" => img
            .write_with_encoder(PngEncoder::new_with_quality(
                &mut out,
                CompressionType::Best,
                FilterType::Adaptive,
            ))
            .map_err(e)?,
        "webp" => {
            let rgba = img.to_rgba8();
            out.extend_from_slice(
                &webp::Encoder::from_rgba(&rgba, rgba.width(), rgba.height()).encode(q as f32),
            );
        }
        other => return Err(format!("Format {other} belum didukung")),
    }

    Ok(out)
}

/// JPEG tidak punya transparansi: tempel ke latar putih.
fn flatten(img: &DynamicImage) -> RgbImage {
    let src = img.to_rgba8();
    RgbImage::from_fn(src.width(), src.height(), |x, y| {
        let [r, g, b, a] = src.get_pixel(x, y).0;
        let mix = |c: u8| ((c as u32 * a as u32 + 255 * (255 - a as u32)) / 255) as u8;
        Rgb([mix(r), mix(g), mix(b)])
    })
}

/// # Safety
/// `input` harus string C yang valid. Hasilnya dibebaskan dengan `forging_free`.
#[no_mangle]
pub unsafe extern "C" fn forging_run(input: *const c_char) -> *mut c_char {
    let json = CStr::from_ptr(input).to_string_lossy();
    let out = std::panic::catch_unwind(|| process(&json))
        .unwrap_or_else(|_| Err("Mesin gambar gagal memproses file".into()))
        .unwrap_or_else(|err| serde_json::json!({ "error": err }).to_string());
    CString::new(out).unwrap_or_default().into_raw()
}

/// # Safety
/// `p` harus berasal dari `forging_run`.
#[no_mangle]
pub unsafe extern "C" fn forging_free(p: *mut c_char) {
    drop(CString::from_raw(p))
}

#[cfg(test)]
mod tests {
    use super::process;
    use image::{ImageFormat, RgbImage};
    use rusty_h264::{Decoder, Encoder, EncoderConfig, YuvFrame};
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };

    #[test]
    fn converts_png_to_jpeg_without_overwriting_source() {
        let root = std::env::temp_dir().join(format!(
            "forging-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
        ));
        fs::create_dir_all(&root).unwrap();
        let input = root.join("source.png");
        let output = root.join("output");
        fs::create_dir_all(&output).unwrap();
        RgbImage::from_pixel(8, 8, image::Rgb([120, 40, 20]))
            .save_with_format(&input, ImageFormat::Png)
            .unwrap();

        let result = process(
            &serde_json::json!({
                "input": input,
                "out_dir": output,
                "format": "jpg",
                "quality": 75
            })
            .to_string(),
        )
        .unwrap();
        let result: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(
            result["before"].as_u64().unwrap(),
            fs::metadata(&input).unwrap().len()
        );
        assert!(result["after"].as_u64().unwrap() > 0);
        assert!(input.exists());
        assert!(std::path::Path::new(result["path"].as_str().unwrap()).exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn pure_rust_h264_round_trip() {
        let frame = YuvFrame::black(32, 32);
        let mut config = EncoderConfig::new(32, 32);
        config.lookahead = 0;
        config.scenecut = 0;
        let mut encoder = Encoder::new(config).unwrap();
        let mut stream = Vec::new();
        for _ in 0..3 {
            let packet = encoder.encode(&frame);
            assert!(!packet.is_empty());
            stream.extend_from_slice(&packet);
        }
        stream.extend_from_slice(&encoder.flush());
        let decoded = Decoder::new().decode_stream(&stream).unwrap();
        assert_eq!(decoded.len(), 3);
        assert_eq!(decoded[0], frame);
    }
}
