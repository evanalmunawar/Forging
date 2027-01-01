#[cfg(feature = "image")]
mod meta;
#[cfg(feature = "pdf")]
mod pdf;
#[cfg(feature = "video")]
mod video;

#[cfg(feature = "image")]
use image::{
    codecs::{
        jpeg::JpegEncoder,
        png::{CompressionType, FilterType, PngEncoder},
    },
    DynamicImage, Rgb, RgbImage,
};
#[cfg(feature = "image")]
use image::{ImageDecoder, ImageReader};
use serde::Deserialize;
use std::ffi::{c_char, CStr, CString};
use std::{fs, path::Path};

/// Batas memori hasil decode supaya HP tidak kehabisan RAM.
#[cfg(any(feature = "image", feature = "pdf"))]
const MAX_DECODED: u64 = 384 * 1024 * 1024;

#[derive(Deserialize)]
struct Job {
    #[serde(default)]
    kind: Option<String>,
    input: String,
    out_dir: String,
    format: String,
    quality: u8,
    #[cfg(feature = "video")]
    #[serde(default)]
    small: bool,
}

fn process(json: &str) -> Result<String, String> {
    process_with_progress(json, |_| {})
}

fn process_with_progress(json: &str, mut progress: impl FnMut(f64)) -> Result<String, String> {
    let job: Job = serde_json::from_str(json).map_err(|e| e.to_string())?;
    if job.kind.is_some() {
        if job.kind.as_deref() != Some("video") || job.format != "mp4" {
            return Err("Jenis proses atau format video belum didukung".into());
        }
        #[cfg(feature = "video")]
        {
            let before = fs::metadata(&job.input).map_err(|e| e.to_string())?.len();
            let path = output_path(&job.input, &job.out_dir, &job.format);
            if let Err(error) =
                video::transcode_mp4(&job.input, &path, job.quality, job.small, &mut progress)
            {
                let _ = fs::remove_file(&path);
                return Err(error);
            }
            let after = fs::metadata(&path).map_err(|e| e.to_string())?.len();
            if after >= before {
                let _ = fs::remove_file(&path);
                return Err("Video sudah optimal, hasil kompresi tidak lebih kecil".into());
            }
            return Ok(
                serde_json::json!({"path": path, "before": before, "after": after}).to_string(),
            );
        }
        #[cfg(not(feature = "video"))]
        return Err("Modul video tidak tersedia pada build ini".into());
    }

    if job.format == "pdf" {
        #[cfg(feature = "pdf")]
        return save_output(
            &job,
            pdf::compress(&job.input, job.quality.clamp(1, 100))?,
            true,
        );
        #[cfg(not(feature = "pdf"))]
        return Err("Modul PDF tidak tersedia pada build ini".into());
    }
    #[cfg(feature = "image")]
    return save_output(&job, encode(&job, job.quality.clamp(1, 100))?, false);
    #[cfg(not(feature = "image"))]
    Err("Modul gambar tidak tersedia pada build ini".into())
}

#[cfg(any(feature = "image", feature = "pdf"))]
fn save_output(job: &Job, out: Vec<u8>, _is_pdf: bool) -> Result<String, String> {
    let before = fs::metadata(&job.input).map_err(|e| e.to_string())?.len();
    let same = Path::new(&job.input)
        .extension()
        .is_some_and(|x| x.eq_ignore_ascii_case(&job.format));
    if same && out.len() as u64 >= before {
        return Err("File sudah optimal, tidak disimpan ulang".into());
    }
    #[cfg(feature = "image")]
    let out = if _is_pdf {
        out
    } else {
        meta::finish(&job.input, out)
    };
    #[cfg(not(feature = "image"))]
    let out = out;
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

#[cfg(feature = "image")]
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
#[cfg(feature = "image")]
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

/// Progress callback used only for the duration of this synchronous call.
pub type ForgingProgress = Option<extern "C" fn(f64)>;

/// # Safety
/// `input` must be a valid C string; `progress` must remain callable until return.
#[no_mangle]
pub unsafe extern "C" fn forging_run_with_progress(
    input: *const c_char,
    progress: ForgingProgress,
) -> *mut c_char {
    let json = CStr::from_ptr(input).to_string_lossy();
    let out = std::panic::catch_unwind(|| {
        process_with_progress(&json, |value| {
            if let Some(callback) = progress {
                callback(value);
            }
        })
    })
    .unwrap_or_else(|_| Err("Mesin gambar gagal memproses file".into()))
    .unwrap_or_else(|err| serde_json::json!({ "error": err }).to_string());
    CString::new(out).unwrap_or_default().into_raw()
}

#[cfg(all(test, any(feature = "image", feature = "video")))]
mod tests {
    #[cfg(feature = "image")]
    use super::process;
    #[cfg(feature = "image")]
    use image::{ImageFormat, RgbImage};
    #[cfg(feature = "video")]
    use rusty_h264::{Decoder, Encoder, EncoderConfig, YuvFrame};
    #[cfg(feature = "image")]
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };

    #[cfg(feature = "image")]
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

    #[cfg(feature = "video")]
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
