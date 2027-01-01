use img_parts::{
    jpeg::{markers, JpegSegment},
    png::PngChunk,
    riff::{RiffChunk, RiffContent},
    Bytes, DynImage, ImageEXIF, ImageICC,
};

const SIGN: &[u8] = b"Forging";

/// Salin EXIF dan profil warna dari file asli, lalu beri tanda Forging.
pub fn finish(input: &str, out: Vec<u8>) -> Vec<u8> {
    let parse = |b: Vec<u8>| DynImage::from_bytes(b.into()).ok().flatten();
    let Some(mut img) = parse(out.clone()) else {
        return out;
    };
    if let Some(src) = std::fs::read(input).ok().and_then(parse) {
        if let Some(exif) = src.exif() {
            let mut data = exif.to_vec();
            reset_orientation(&mut data);
            img.set_exif(Some(data.into()));
        }
        img.set_icc_profile(src.icc_profile());
    }
    let sign = Bytes::from_static(SIGN);
    match &mut img {
        DynImage::Jpeg(j) => j
            .segments_mut()
            .insert(1, JpegSegment::new_with_contents(markers::COM, sign)),
        DynImage::Png(p) => p.chunks_mut().insert(
            1,
            PngChunk::new(*b"tEXt", Bytes::from_static(b"Software\0Forging")),
        ),
        DynImage::WebP(w) => w
            .chunks_mut()
            .push(RiffChunk::new(*b"FRGE", RiffContent::Data(sign))),
    }
    img.encoder().bytes().to_vec()
}

/// Piksel sudah diputar, jadi tag Orientation harus kembali ke 1.
fn reset_orientation(e: &mut [u8]) {
    if e.len() < 8 {
        return;
    }
    let le = e[0] == b'I';
    let word = |a: u8, b: u8| if le { u16::from_le_bytes([a, b]) } else { u16::from_be_bytes([a, b]) } as usize;
    let (lo, hi) = (word(e[4], e[5]), word(e[6], e[7]));
    let ifd = if le { lo + (hi << 16) } else { (lo << 16) + hi };
    if ifd + 2 > e.len() {
        return;
    }
    for i in 0..word(e[ifd], e[ifd + 1]) {
        let p = ifd + 2 + i * 12;
        if p + 12 > e.len() {
            break;
        }
        if word(e[p], e[p + 1]) == 0x0112 {
            e[p + 8..p + 10].copy_from_slice(&if le {
                1u16.to_le_bytes()
            } else {
                1u16.to_be_bytes()
            });
        }
    }
}
