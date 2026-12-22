//! What kind of picture some bytes are, from the way they start (dil_image_kind.h).
//!
//! Every format DIL knows of, whether or not this build can decode it: a WebP in an app
//! without IMAGE_WEBP is still recognised, so it can be refused by name rather than as "not
//! a picture". rdilc asks the same question of a packed asset.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageKind {
    Unknown,
    Png,
    Jpeg,
    Gif,
    Webp,
    Avif,
    Heic,
}

pub fn image_kind_name(k: ImageKind) -> &'static str {
    match k {
        ImageKind::Png => "PNG",
        ImageKind::Jpeg => "JPEG",
        ImageKind::Gif => "GIF",
        ImageKind::Webp => "WebP",
        ImageKind::Avif => "AVIF",
        ImageKind::Heic => "HEIC",
        ImageKind::Unknown => "unknown",
    }
}

/// AVIF and HEIC are both HEIF: an ISO base media file whose `ftyp` box names brands. One
/// that names an AV1 brand is AVIF; one that names an HEVC brand, or only the generic HEIF
/// ones, is HEIC.
pub fn heif_kind(d: &[u8]) -> ImageKind {
    let n = d.len();
    if n < 16 || &d[4..8] != b"ftyp" {
        return ImageKind::Unknown;
    }
    let mut bx = u32::from_be_bytes([d[0], d[1], d[2], d[3]]) as usize;
    if bx < 16 || bx > n {
        bx = n;
    }
    let mut heif = false;
    let mut at = 8;
    while at + 4 <= bx {
        if at != 12 {
            // (12: the minor version, not a brand)
            let b = &d[at..at + 4];
            if b == b"avif" || b == b"avis" {
                return ImageKind::Avif;
            }
            if matches!(b, b"heic" | b"heix" | b"heim" | b"heis" | b"hevc" | b"hevx" | b"mif1" | b"msf1") {
                heif = true;
            }
        }
        at += 4;
    }
    if heif { ImageKind::Heic } else { ImageKind::Unknown }
}

pub fn image_kind(d: &[u8]) -> ImageKind {
    let n = d.len();
    if n >= 8 && &d[..8] == b"\x89PNG\r\n\x1a\n" {
        return ImageKind::Png;
    }
    if n >= 3 && d[0] == 0xFF && d[1] == 0xD8 && d[2] == 0xFF {
        return ImageKind::Jpeg;
    }
    if n >= 6 && &d[..4] == b"GIF8" && (d[4] == b'7' || d[4] == b'9') && d[5] == b'a' {
        return ImageKind::Gif;
    }
    if n >= 12 && &d[..4] == b"RIFF" && &d[8..12] == b"WEBP" {
        return ImageKind::Webp;
    }
    heif_kind(d)
}
