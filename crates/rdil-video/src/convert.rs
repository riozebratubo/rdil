//! Turning a decoded picture into what the element uploads (DIL's to_rgba): scaled by
//! swscale (the shim), packed tight, HDR tone-mapped, turned upright.

use crate::ff::File;
use std::sync::OnceLock;

/// The largest size with w x h's shape inside the box; never larger than w x h.
pub fn fit_into(w: i32, h: i32, box_w: i32, box_h: i32) -> (i32, i32) {
    if box_w <= 0 || box_h <= 0 || w <= 0 || h <= 0 {
        return (w, h);
    }
    let s = (f64::from(box_w) / f64::from(w)).min(f64::from(box_h) / f64::from(h)).min(1.0);
    (((f64::from(w) * s).round() as i32).max(1), ((f64::from(h) * s).round() as i32).max(1))
}

/// Linear light (1.0 = SDR white, 203 nits) for each 16-bit code value: PQ, then HLG on a
/// 1000-nit display.
fn transfer_table(pq: bool) -> &'static [f32] {
    static T: OnceLock<(Vec<f32>, Vec<f32>)> = OnceLock::new();
    let t = T.get_or_init(|| {
        let (mut pqt, mut hlg) = (vec![0f32; 65536], vec![0f32; 65536]);
        for i in 0..65536 {
            let e = f64::from(i) / 65535.0;
            let (m1, m2, c1, c2, c3) = (2610.0 / 16384.0, 2523.0 / 4096.0 * 128.0, 3424.0 / 4096.0, 2413.0 / 4096.0 * 32.0, 2392.0 / 4096.0 * 32.0);
            let p = e.powf(1.0 / m2);
            let l = ((p - c1).max(0.0) / (c2 - c3 * p)).powf(1.0 / m1);
            pqt[i as usize] = (l * 10000.0 / 203.0) as f32;
            let (a, b, c) = (0.178_832_77, 0.284_668_92, 0.559_910_73);
            let s = if e <= 0.5 { e * e / 3.0 } else { (((e - c) / a).exp() + b) / 12.0 };
            hlg[i as usize] = (s.powf(1.2) * 1000.0 / 203.0) as f32;
        }
        (pqt, hlg)
    });
    if pq { &t.0 } else { &t.1 }
}

fn srgb_table() -> &'static [u8] {
    static T: OnceLock<Vec<u8>> = OnceLock::new();
    T.get_or_init(|| {
        (0..=4096)
            .map(|i| {
                let l = f64::from(i) / 4096.0;
                let v = if l <= 0.003_130_8 { 12.92 * l } else { 1.055 * l.powf(1.0 / 2.4) - 0.055 };
                (v * 255.0).round() as u8
            })
            .collect()
    })
}

/// RGB48 (little-endian) in BT.2020 PQ or HLG, w x h packed, to RGBA8 in BT.709.
pub fn tone_map(src: &[u8], w: usize, h: usize, pq: bool) -> Vec<u8> {
    let lin = transfer_table(pq);
    let srgb = srgb_table();
    let peak = 1000.0f32 / 203.0;
    let inv = 1.0 / (peak * peak);
    let map = |c: f32| -> u8 {
        let c = c.max(0.0);
        // extended Reinhard
        let c = c * (1.0 + c * inv) / (1.0 + c);
        srgb[if c >= 1.0 { 4096 } else { (c * 4096.0) as usize }]
    };
    let mut out = vec![0u8; w * h * 4];
    for (s, d) in src.as_chunks::<6>().0.iter().zip(out.as_chunks_mut::<4>().0.iter_mut()).take(w * h) {
        let r = lin[usize::from(u16::from_le_bytes([s[0], s[1]]))];
        let g = lin[usize::from(u16::from_le_bytes([s[2], s[3]]))];
        let b = lin[usize::from(u16::from_le_bytes([s[4], s[5]]))];
        d[0] = map(1.6605 * r - 0.5876 * g - 0.0728 * b);
        d[1] = map(-0.1246 * r + 1.1329 * g - 0.0083 * b);
        d[2] = map(-0.0182 * r - 0.1006 * g + 1.1187 * b);
        d[3] = 255;
    }
    out
}

/// sw x sh RGBA turned `rotation` degrees clockwise into w x h.
pub fn rotate(rgba: &[u8], sw: usize, sh: usize, rotation: i32) -> Vec<u8> {
    if rotation == 0 {
        return rgba.to_vec();
    }
    let (w, h) = if rotation % 180 != 0 { (sh, sw) } else { (sw, sh) };
    let mut out = vec![0u8; w * h * 4];
    for y in 0..sh {
        for x in 0..sw {
            let s = (y * sw + x) * 4;
            let d = match rotation {
                90 => x * w + (w - 1 - y),
                180 => (h - 1 - y) * w + (w - 1 - x),
                _ => (h - 1 - x) * w + y,
            } * 4;
            out[d..d + 4].copy_from_slice(&rgba[s..s + 4]);
        }
    }
    out
}

/// The picture `file` last received, as w x h straight RGBA after turning by `rotation`
/// (DIL's to_rgba). `transfer`: 0 SDR, 1 PQ, 2 HLG.
pub fn to_rgba(file: &mut File, w: i32, h: i32, rotation: i32, transfer: i32) -> Option<Vec<u8>> {
    let (sw, sh) = if rotation % 180 != 0 { (h, w) } else { (w, h) };
    if sw <= 0 || sh <= 0 {
        return None;
    }
    let hdr = transfer != 0;
    let bpp = if hdr { 6 } else { 4 };
    // Rows 64 pixels apart (rounded up), packed tight afterwards: swscale's SIMD writes
    // whole blocks of pixels, past a tight row's end (DIL's sws_probe).
    let row = sw as usize * bpp;
    let stride = ((sw as usize + 63) & !63) * bpp;
    let mut scaled = vec![0u8; stride * sh as usize];
    if !file.scale(sw, sh, hdr, &mut scaled, stride as i32) {
        return None;
    }
    if stride != row {
        for y in 1..sh as usize {
            scaled.copy_within(y * stride..y * stride + row, y * row);
        }
        scaled.truncate(row * sh as usize);
    }
    let rgba = if hdr { tone_map(&scaled, sw as usize, sh as usize, transfer == 1) } else { scaled };
    Some(rotate(&rgba, sw as usize, sh as usize, rotation))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fitting_never_enlarges() {
        assert_eq!(fit_into(1920, 1080, 960, 960), (960, 540));
        assert_eq!(fit_into(640, 480, 1920, 1080), (640, 480));
        assert_eq!(fit_into(640, 480, 0, 0), (640, 480));
        assert_eq!(fit_into(1000, 1, 10, 10), (10, 1));
    }

    #[test]
    fn turning() {
        // 2x1: red, green
        let px = [255, 0, 0, 255, 0, 255, 0, 255];
        let r90 = rotate(&px, 2, 1, 90);
        // 1x2: red on top
        assert_eq!(&r90[..4], &[255, 0, 0, 255]);
        assert_eq!(&r90[4..], &[0, 255, 0, 255]);
        let r180 = rotate(&px, 2, 1, 180);
        assert_eq!(&r180[..4], &[0, 255, 0, 255]);
        let r270 = rotate(&px, 2, 1, 270);
        assert_eq!(&r270[..4], &[0, 255, 0, 255]);
    }

    #[test]
    fn tone_mapping_keeps_order_and_black() {
        let px = |v: u16| [v.to_le_bytes(), v.to_le_bytes(), v.to_le_bytes()].concat();
        let src: Vec<u8> = [0u16, 20000, 40000, 65535].iter().flat_map(|&v| px(v)).collect();
        for pq in [true, false] {
            let out = tone_map(&src, 4, 1, pq);
            assert_eq!(&out[..4], &[0, 0, 0, 255]);
            assert!(out[4] < out[8] && out[8] < out[12], "{out:?}");
            assert!(out[12] > 200);
        }
    }
}
