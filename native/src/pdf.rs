use image::{
    codecs::jpeg::{JpegDecoder, JpegEncoder},
    DynamicImage, ExtendedColorType, ImageDecoder,
};
use lopdf::{Document, Object};
use std::io::Cursor;

/// Kompres ulang gambar JPEG di dalam PDF dan padatkan stream lain.
pub fn compress(input: &str, quality: u8) -> Result<Vec<u8>, String> {
    let mut doc = Document::load(input).map_err(|e| e.to_string())?;
    if doc.is_encrypted() {
        return Err("PDF terkunci password".into());
    }
    for obj in doc.objects.values_mut() {
        let Object::Stream(stream) = obj else {
            continue;
        };
        if !stream
            .dict
            .get(b"Filter")
            .and_then(Object::as_name)
            .is_ok_and(|n| n == b"DCTDecode")
        {
            continue;
        }
        let Ok(dec) = JpegDecoder::new(Cursor::new(&stream.content)) else {
            continue;
        };
        // CMYK dilewati supaya warna tidak rusak.
        if !matches!(
            dec.original_color_type(),
            ExtendedColorType::Rgb8 | ExtendedColorType::L8
        ) {
            continue;
        }
        if dec.total_bytes() > crate::MAX_DECODED {
            continue;
        }
        let Ok(img) = DynamicImage::from_decoder(dec) else {
            continue;
        };
        let mut out = Vec::new();
        if JpegEncoder::new_with_quality(&mut out, quality)
            .encode_image(&img)
            .is_ok()
            && out.len() < stream.content.len()
        {
            stream.set_content(out);
        }
    }
    let info = match doc.trailer.get(b"Info").and_then(Object::as_reference) {
        Ok(id) => id,
        Err(_) => {
            let id = doc.add_object(lopdf::Dictionary::new());
            doc.trailer.set("Info", id);
            id
        }
    };
    if let Ok(dict) = doc.get_object_mut(info).and_then(Object::as_dict_mut) {
        dict.set("Forging", Object::string_literal("Forging"));
    }
    doc.prune_objects();
    doc.compress();
    let mut out = Vec::new();
    doc.save_to(&mut out).map_err(|e| e.to_string())?;
    Ok(out)
}
