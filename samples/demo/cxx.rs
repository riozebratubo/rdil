//! The demo's image provider (DIL's demo.cpp, its anonymous namespace), finished by hand.
//!
//! `source: "image://swatch/6fbf5f"` asks the app for a picture rather than naming a file.
//! What comes back here is a flat colour with a lighter band across it, which is enough to
//! show that the pixels came from code; a real one would be a chart, a QR code, or a
//! thumbnail out of a database.

pub fn swatch_provider(id: &str) -> Option<(Vec<u8>, i32, i32)> {
    let hex = |c: u8| (c as char).to_digit(16).map(|v| v as i32);
    let mut rgb = [128u8; 3];
    let b = id.as_bytes();
    if b.len() >= 6 {
        for (i, v) in rgb.iter_mut().enumerate() {
            let (Some(a), Some(c)) = (hex(b[i * 2]), hex(b[i * 2 + 1])) else { return None };
            *v = (a * 16 + c) as u8;
        }
    }
    let (width, height) = (32, 32);
    let mut rgba = vec![255u8; (width * height * 4) as usize];
    for y in 0..height {
        for x in 0..width {
            let p = &mut rgba[((y * width + x) * 4) as usize..][..4];
            let lift = if y > 10 && y < 16 { 60 } else { 0 };
            for k in 0..3 {
                p[k] = (rgb[k] as i32 + lift).min(255) as u8;
            }
            p[3] = 255;
        }
    }
    Some((rgba, width, height))
}
