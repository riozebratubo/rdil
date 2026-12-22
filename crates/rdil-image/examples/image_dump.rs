//! rdil-image's side of the parity check (tools/image-parity/README.md): the same
//! lines tools/image-parity/dump.cpp prints from DIL's decoders, for every file
//! named on stdin.

use rdil_image::{ImageKind, deflate, encode, gif, heif, image_kind, image_kind_name, jpeg, png, webp};
use std::io::{BufRead, Write};

fn fnv(v: &[u8], mut h: u64) -> u64 {
    for &b in v {
        h ^= b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    h
}

const SEED: u64 = 1469598103934665603;

/// The encoders over a picture, as dump.cpp's `encoded`.
fn encoded(s: &mut String, rgba: &[u8], w: i32, h: i32) {
    if rgba.is_empty() || w as i64 * h as i64 > 1024 * 1024 {
        return;
    }
    for level in [6, 1] {
        let e = encode::encode_png(rgba, w, h, level);
        *s += &format!("\tp{level}:{}:{:016x}", e.len(), fnv(&e, SEED));
    }
    for q in [90, 30, 100] {
        let e = encode::encode_jpeg(rgba, w, h, q);
        *s += &format!("\tj{q}:{}:{:016x}", e.len(), fnv(&e, SEED));
    }
    let d = &rgba[..rgba.len().min(1 << 18)];
    for level in [3, 9] {
        let e = deflate::compress(d, level);
        *s += &format!("\tr{level}:{}:{:016x}", e.len(), fnv(&e, SEED));
    }
}

/// The compressor over a file's own bytes, as dump.cpp's `deflated`.
fn deflated(s: &mut String, data: &[u8]) {
    let d = &data[..data.len().min(1 << 20)];
    for level in [0, 1, 3, 6, 9] {
        let e = deflate::compress(d, level);
        *s += &format!("\tz{level}:{}:{:016x}", e.len(), fnv(&e, SEED));
    }
    let (part, zl) = (deflate::compress_part(d, 6, false), deflate::zlib_compress(d, 2));
    *s += &format!("\tzp:{}:{:016x}\tzl:{}:{:016x}\ta:{:08x}", part.len(), fnv(&part, SEED), zl.len(), fnv(&zl, SEED), deflate::adler32(d, 1));
}

fn main() {
    let stdin = std::io::stdin();
    let mut out = std::io::BufWriter::new(std::io::stdout());
    for line in stdin.lock().lines() {
        let path = line.expect("stdin");
        let path = path.trim_end_matches('\r');
        if path.is_empty() {
            continue;
        }
        let Ok(data) = std::fs::read(path) else {
            writeln!(out, "{path}\tunreadable").unwrap();
            continue;
        };
        let kind = image_kind(&data);
        let mut s = format!("{path}\t{}", image_kind_name(kind));
        match kind {
            ImageKind::Png => match png::decode_png(&data) {
                Ok(d) => {
                    s += &format!("\t{}x{}\t{:016x}", d.width, d.height, fnv(&d.rgba, SEED));
                    encoded(&mut s, &d.rgba, d.width, d.height);
                }
                Err(e) => s += &format!("\terr: {e}"),
            },
            ImageKind::Jpeg => {
                for small in [0, 64] {
                    match jpeg::decode_jpeg(&data, small, small) {
                        Ok(d) => {
                            s += &format!("\t{}x{}\t{:016x}", d.width, d.height, fnv(&d.rgba, SEED));
                            encoded(&mut s, &d.rgba, d.width, d.height);
                        }
                        Err(e) => s += &format!("\terr: {e}"),
                    }
                }
            }
            ImageKind::Gif => match gif::decode_gif(&data, 0) {
                Ok(d) => {
                    let mut h = SEED;
                    for f in &d.frames {
                        h = fnv(&f.rgba, h);
                        h = (h ^ f.delay_ms as u64).wrapping_mul(1099511628211);
                    }
                    s += &format!("\t{}x{}\t{}\t{h:016x}", d.width, d.height, d.frames.len());
                }
                Err(e) => s += &format!("\terr: {e}"),
            },
            ImageKind::Webp => match webp::webp_info(&data) {
                Ok(i) => s += &format!("\t{}x{}\t{}", i.width, i.height, i.frames),
                Err(e) => s += &format!("\terr: {e}"),
            },
            ImageKind::Avif => {
                // the picture, then every frame of it (the first 60) through the reader
                match rdil_image::avif::decode_avif(&data) {
                    Ok(d) => s += &format!("\t{}x{}\t{:016x}", d.width, d.height, fnv(&d.rgba, SEED)),
                    Err(e) => s += &format!("\terr: {e}"),
                }
                match rdil_image::avif::open_avif(&data) {
                    Err(e) => s += &format!("\topen err: {e}"),
                    Ok(mut r) => {
                        let mut h = SEED;
                        let mut n = 0;
                        while n < r.frame_count() && n < 60 {
                            if let Err(e) = r.next() {
                                s += &format!("\tframe {n} err: {e}");
                                break;
                            }
                            h = fnv(r.canvas(), h);
                            h = (h ^ r.delay_ms(n) as u64).wrapping_mul(1099511628211);
                            n += 1;
                        }
                        s += &format!("\t{}x{}\t{n} of {}\t{h:016x}", r.width(), r.height(), r.frame_count());
                    }
                }
                match heif::info(&data) {
                    Ok(i) => s += &format!("\t{}x{}\t{}", i.width, i.height, i.frames),
                    Err(e) => s += &format!("\terr: {e}"),
                }
            }
            ImageKind::Heic => {
                // the platform's decode (WIC), and the colour its HEVC stream declares
                match rdil_image::heic::decode_heic(&data) {
                    Ok(d) => s += &format!("\t{}x{}\t{:016x}", d.width, d.height, fnv(&d.rgba, SEED)),
                    Err(e) => s += &format!("\terr: {e}"),
                }
                let vui = heif::parse(&data).ok().and_then(|f| {
                    let it = f.item(f.primary)?;
                    let it = if &it.ty == b"grid" && !it.tiles.is_empty() { f.item(it.tiles[0])? } else { it };
                    heif::hevc_colour(&it.props, &data)
                });
                match vui {
                    Some((pr, tr, mx, full)) => s += &format!("\tvui {pr} {tr} {mx} {}", full as i32),
                    None => s += "\tno vui",
                }
                match heif::info(&data) {
                    Ok(i) => s += &format!("\t{}x{}\t{}", i.width, i.height, i.frames),
                    Err(e) => s += &format!("\terr: {e}"),
                }
            }
            ImageKind::Unknown => {}
        }
        deflated(&mut s, &data);
        writeln!(out, "{s}").unwrap();
    }
}
