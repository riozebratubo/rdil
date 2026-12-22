//! The colour matrix (DIL's dil_color_matrix.h): what Layer.Brightness,
//! Contrast, Colorize, Saturation, Desaturate, ColorOverlay and Gamma and MultiEffect's
//! colour come down to -- three rows of four out of straight r, g, b and 1, and an exponent.

use crate::draw::VariantParams;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorMatrix {
    pub m: [f32; 12],
    pub inv_gamma: f32,
}

impl Default for ColorMatrix {
    fn default() -> ColorMatrix {
        ColorMatrix { m: [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0], inv_gamma: 1.0 }
    }
}

impl ColorMatrix {
    /// `next` applied after this one; the exponents multiply (a gamma is only ever last).
    pub fn then(&self, next: &ColorMatrix) -> ColorMatrix {
        let mut r = ColorMatrix::default();
        for i in 0..3 {
            for j in 0..4 {
                let mut v = if j == 3 { next.m[i * 4 + 3] } else { 0.0 };
                for k in 0..3 {
                    v += next.m[i * 4 + k] * self.m[k * 4 + j];
                }
                r.m[i * 4 + j] = v;
            }
        }
        r.inv_gamma = self.inv_gamma * next.inv_gamma;
        r
    }

    /// The variant's 64 bytes.
    pub fn params(&self) -> VariantParams {
        let mut vp = VariantParams::default();
        vp.p[..12].copy_from_slice(&self.m);
        vp.p[12] = self.inv_gamma;
        vp
    }
}

/// c * k + o on every channel.
pub fn scale_offset(k: f32, o: f32) -> ColorMatrix {
    let mut r = ColorMatrix::default();
    for i in 0..3 {
        r.m[i * 4 + i] = k;
        r.m[i * 4 + 3] = o;
    }
    r
}

/// Every channel mixed towards w . c by t.
pub fn towards_grey(w: &[f32; 3], t: f32) -> ColorMatrix {
    let mut r = ColorMatrix::default();
    for i in 0..3 {
        for j in 0..3 {
            r.m[i * 4 + j] = (if i == j { 1.0 - t } else { 0.0 }) + t * w[j];
        }
    }
    r
}

pub const REC709: [f32; 3] = [0.2126, 0.7152, 0.0722];
pub const REC601: [f32; 3] = [0.299, 0.587, 0.114];

/// Straight RGBA 0..1 out of 0xAABBGGRR.
pub fn unpack(c: u32) -> [f32; 4] {
    [(c & 0xFF) as f32 / 255.0, ((c >> 8) & 0xFF) as f32 / 255.0, ((c >> 16) & 0xFF) as f32 / 255.0, ((c >> 24) & 0xFF) as f32 / 255.0]
}

fn clamp1(a: f32) -> f32 {
    if a < -1.0 {
        -1.0
    } else if a > 1.0 {
        1.0
    } else {
        a
    }
}

/// Layer.Brightness: -1 black, 0 unchanged, 1 white.
pub fn brightness(a: f32) -> ColorMatrix {
    let a = clamp1(a);
    if a >= 0.0 { scale_offset(1.0 - a, a) } else { scale_offset(1.0 + a, 0.0) }
}

/// Layer.Contrast: CSS Filter Effects' contrast() of 1 + a, a gain about mid grey. -1 is
/// flat grey, 0 unchanged, 1 twice as steep.
pub fn contrast(a: f32) -> ColorMatrix {
    let gain = 1.0 + a.clamp(-1.0, 1.0);
    scale_offset(gain, 0.5 - 0.5 * gain)
}

/// Layer.Colorize: the hue `col`, keeping each pixel's lightness, by `a`.
pub fn colorize(col: u32, a: f32) -> ColorMatrix {
    let c = unpack(col);
    let w = &REC709;
    let mut r = ColorMatrix::default();
    for i in 0..3 {
        for j in 0..3 {
            r.m[i * 4 + j] = (if i == j { 1.0 - a } else { 0.0 }) + a * 2.0 * c[i] * w[j];
        }
    }
    r
}

/// Layer.Saturation and MultiEffect.saturation: -1 grey, 0 unchanged, 1 twice as saturated.
pub fn saturation(s: f32) -> ColorMatrix {
    towards_grey(&REC601, -s)
}

/// Layer.Desaturate: the plain average of the three.
pub fn desaturate(d: f32) -> ColorMatrix {
    towards_grey(&[1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0], d)
}

/// Layer.ColorOverlay: every pixel `col`, by its own alpha.
pub fn overlay(col: u32) -> ColorMatrix {
    let c = unpack(col);
    let mut r = scale_offset(1.0 - c[3], 0.0);
    for i in 0..3 {
        r.m[i * 4 + 3] = c[i] * c[3];
    }
    r
}

/// Layer.Gamma: raised to 1/gamma.
pub fn gamma(g: f32) -> ColorMatrix {
    ColorMatrix { inv_gamma: if g > 0.0001 { 1.0 / g } else { 10000.0 }, ..ColorMatrix::default() }
}

/// MultiEffect's colour as one matrix: contrast, as above; `brightness` added; colorization
/// towards the grey level tinted by the colour, by `colorization` times the colour's own
/// alpha; then CSS Filter Effects' saturate() of 1 + saturation.
pub fn multi(brightness_: f32, contrast_: f32, saturation_: f32, colorization: f32, colorization_color: u32) -> ColorMatrix {
    const LUMA: [f32; 3] = [0.213, 0.715, 0.072]; // saturate()'s
    let tint = unpack(colorization_color);
    let k = (colorization * tint[3]).clamp(0.0, 1.0);

    let mut tinted = ColorMatrix::default();
    for row in 0..3 {
        for col in 0..3 {
            tinted.m[row * 4 + col] = (if row == col { 1.0 - k } else { 0.0 }) + k * tint[row] * LUMA[col];
        }
    }

    contrast(contrast_).then(&scale_offset(1.0, brightness_)).then(&tinted).then(&towards_grey(&LUMA, -saturation_.max(-1.0)))
}
