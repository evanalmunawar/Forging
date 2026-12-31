mod meta;
mod pdf;

use image::{codecs::{jpeg::JpegEncoder, png::{CompressionType, FilterType, PngEncoder}}, DynamicImage, ImageDecoder, ImageReader, Rgb, RgbImage};
use serde::Deserialize;
use std::ffi::{c_char, CStr, CString};
use std::{fs, path::Path};

/// Batas memori hasil decode supaya HP tidak kehabisan RAM.
const MAX_DECODED: u64 = 384 * 1024 * 1024;

#[derive(Deserialize)]
struct Job { input: String, out_dir: String, format: String, quality: u8 }

fn process(json: &str) -> Result<String, String> {
    let job: Job = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let q = job.quality.clamp(1, 100);
    let out = if job.format == "pdf" { pdf::compress(&job.input, q)? } else { encode(&job, q)? };
    let before = fs::metadata(&job.input).map_err(|e| e.to_string())?.len();
    let same = Path::new(&job.input).extension().is_some_and(|x| x.eq_ignore_ascii_case(&job.format));
    if same && out.len() as u64 >= before { return Err("File sudah optimal, tidak disimpan ulang".into()); }

    let out = if job.format == "pdf" { out } else { meta::finish(&job.input, out) };

    // File asli tidak pernah ditimpa.
    let stem = Path::new(&job.input).file_stem().and_then(|s| s.to_str()).unwrap_or("gambar");
    let dir = Path::new(&job.out_dir);
    let mut path = dir.join(format!("{stem}_forging.{}", job.format));
    let mut n = 2;
    while path.exists() { path = dir.join(format!("{stem}_forging{n}.{}", job.format)); n += 1; }
    fs::write(&path, &out).map_err(|e| e.to_string())?;
    Ok(serde_json::json!({"path": path, "before": before, "after": out.len()}).to_string())
}

fn encode(job: &Job, q: u8) -> Result<Vec<u8>, String> {
    let e = |e: image::ImageError| e.to_string();
    let mut dec = ImageReader::open(&job.input).and_then(|r| r.with_guessed_format())
        .map_err(|e| e.to_string())?.into_decoder().map_err(e)?;
    if dec.total_bytes() > MAX_DECODED { return Err("Gambar terlalu besar untuk diproses".into()); }
    let orientation = dec.orientation().map_err(e)?;
    let mut img = DynamicImage::from_decoder(dec).map_err(e)?;
    img.apply_orientation(orientation);

    let mut out = Vec::new();
    match job.format.as_str() {
        "jpg" => JpegEncoder::new_with_quality(&mut out, q).encode_image(&flatten(&img)).map_err(e)?,
        "png" => img.write_with_encoder(PngEncoder::new_with_quality(&mut out, CompressionType::Best, FilterType::Adaptive)).map_err(e)?,
        "webp" => {
            let rgba = img.to_rgba8();
            out.extend_from_slice(&webp::Encoder::from_rgba(&rgba, rgba.width(), rgba.height()).encode(q as f32));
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
pub unsafe extern "C" fn forging_free(p: *mut c_char) { drop(CString::from_raw(p)) }
