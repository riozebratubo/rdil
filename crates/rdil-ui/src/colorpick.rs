//! The colour arithmetic of ColorDialog and the colour pickers (dil_colorpick.h).
//!
//! Only the controls that pick a colour call it. Hue, saturation and lightness
//! as fractions of one, the 8-bit channels as the top byte of a 16-bit channel, the HSV
//! and HSL forms of one colour, and the text
//! the input fields show and read.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hsl {
    /// 0 to 1
    pub h: f32,
    /// HSL saturation
    pub s: f32,
    pub l: f32,
    pub a: f32,
}

impl Default for Hsl {
    fn default() -> Hsl {
        Hsl { h: 0.0, s: 0.0, l: 0.0, a: 1.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hsv {
    pub h: f32,
    /// HSV saturation
    pub s: f32,
    pub v: f32,
    pub a: f32,
}

impl Default for Hsv {
    fn default() -> Hsv {
        Hsv { h: 0.0, s: 0.0, v: 0.0, a: 1.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgba {
    pub r: i32,
    pub g: i32,
    pub b: i32,
    pub a: i32,
}

impl Default for Rgba {
    fn default() -> Rgba {
        Rgba { r: 0, g: 0, b: 0, a: 255 }
    }
}

pub fn clamp01(v: f32) -> f32 {
    // NaN is 0: what follows casts it to an int
    if v > 0.0 {
        if v > 1.0 { 1.0 } else { v }
    } else {
        0.0
    }
}

/// A colour keeps a channel in 16 bits and hands out the top 8 of them.
pub fn channel8(v: f32) -> i32 {
    ((clamp01(v) * 65535.0 + 0.5).floor() as i32) >> 8
}

pub fn to_rgba(c: Hsl) -> Rgba {
    // The HSL to RGB of the CSS colour module: f(n) = l - a * max(-1, min(k - 3, 9 - k, 1)).
    let a = c.s * c.l.min(1.0 - c.l);
    let mut rgb = [0.0f32; 3];
    let n = [0.0f32, 8.0, 4.0];
    for i in 0..3 {
        let k = (n[i] + c.h * 12.0) % 12.0;
        rgb[i] = c.l - a * (-1.0f32).max((k - 3.0).min(9.0 - k).min(1.0));
    }
    Rgba { r: channel8(rgb[0]), g: channel8(rgb[1]), b: channel8(rgb[2]), a: (clamp01(c.a) * 255.0 + 0.5).floor() as i32 }
}

/// A colour given as channels, as hue and HSL saturation and lightness. What has no hue (a
/// grey) keeps `keep_hue`, which is what a picker wants: a hue slider that stays where it
/// was rather than jumping to red.
pub fn from_rgba(c: Rgba, keep_hue: f32) -> Hsl {
    let (r, g, b) = (c.r as f32 / 255.0, c.g as f32 / 255.0, c.b as f32 / 255.0);
    let hi = r.max(g.max(b));
    let lo = r.min(g.min(b));
    let d = hi - lo;

    let mut out = Hsl { a: c.a as f32 / 255.0, l: (hi + lo) * 0.5, ..Hsl::default() };
    if d <= 0.0 {
        out.h = keep_hue;
        out.s = 0.0;
        return out;
    }
    out.s = d / (1.0 - (2.0 * out.l - 1.0).abs());
    let mut h = if hi == r {
        ((g - b) / d) % 6.0
    } else if hi == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    h /= 6.0;
    if h < 0.0 {
        h += 1.0;
    }
    out.h = h;
    out.s = clamp01(out.s);
    out
}

/// The two forms of one colour, as CSS Color relates them; hue and alpha are the same in
/// both. Where the saturation is undefined (black, or white in HSL) it is 0.
pub fn to_hsv(c: Hsl) -> Hsv {
    let v = c.l + c.s * c.l.min(1.0 - c.l);
    let s = if v > 0.0 { 2.0 * (1.0 - c.l / v) } else { 0.0 };
    Hsv { h: c.h, s: clamp01(s), v: clamp01(v), a: c.a }
}

pub fn to_hsl(c: Hsv) -> Hsl {
    let l = c.v * (1.0 - c.s * 0.5);
    let spread = l.min(1.0 - l);
    let s = if spread > 0.0 { (c.v - l) / spread } else { 0.0 };
    Hsl { h: c.h, s: clamp01(s), l: clamp01(l), a: c.a }
}

pub fn hex_text(c: Rgba) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
}

/// `#aarrggbb`, alpha first: the hex field while the alpha shows.
pub fn hex_argb_text(c: Rgba) -> String {
    format!("#{:02x}{:02x}{:02x}{:02x}", c.a, c.r, c.g, c.b)
}

pub fn int_text(v: i32) -> String {
    v.to_string()
}

/// "210" then the degree sign.
pub fn degrees_text(turns: f32) -> String {
    format!("{}\u{b0}", (turns * 360.0).round() as i32)
}

pub fn percent_text(fraction: f32) -> String {
    format!("{}%", (fraction * 100.0).round() as i32)
}

/// What the hex field reads: `#rrggbb` and `#aarrggbb` (color_from_string's eight digits,
/// alpha first), the short `#rgb` and `#argb`, any of them without the `#`, and the
/// SVG/CSS colour names and "transparent", with white space round it and in any case. The
/// second answer says whether the text gave an alpha (four or eight digits, or
/// "transparent"); without one the alpha is 255. None for anything else: a field that is
/// left as it was.
pub fn parse_hex(text: &str) -> Option<(Rgba, bool)> {
    let s = text.trim_matches(|c| c == ' ' || c == '\t');
    if s.is_empty() {
        return None;
    }
    let digit = |ch: u8| (ch as char).to_digit(16).map(|d| d as i32);
    let hashed = s.starts_with('#');
    let h = if hashed { &s[1..] } else { s };
    let all = !h.is_empty() && h.bytes().all(|ch| digit(ch).is_some());
    let n = h.len();
    if all && matches!(n, 3 | 4 | 6 | 8) {
        // Short forms: each digit twice ("f0a" is "ff00aa").
        let wide: Vec<u8> = if n == 3 || n == 4 { h.bytes().flat_map(|ch| [ch, ch]).collect() } else { h.bytes().collect() };
        let byte = |i: usize| digit(wide[i]).unwrap_or(0) * 16 + digit(wide[i + 1]).unwrap_or(0);
        let has_alpha = wide.len() == 8;
        let o = if has_alpha { 2 } else { 0 };
        return Some((Rgba { a: if has_alpha { byte(0) } else { 255 }, r: byte(o), g: byte(o + 2), b: byte(o + 4) }, has_alpha));
    }
    if hashed {
        return None;
    }
    let low = s.to_ascii_lowercase();
    if low == "transparent" {
        return Some((Rgba { r: 0, g: 0, b: 0, a: 0 }, true));
    }
    let rgb = crate::canvas::color_by_name(&low)?;
    Some((Rgba { r: ((rgb >> 16) & 0xFF) as i32, g: ((rgb >> 8) & 0xFF) as i32, b: (rgb & 0xFF) as i32, a: 255 }, false))
}

/// `^(\d+)%?$` and `(\d+)°?$`: digits, and one optional unit after them. The number is
/// bounded to [0, max] as the fields' handlers do.
pub fn parse_number(s: &str, unit: &str, max: i32) -> Option<i32> {
    let digits = s.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return None;
    }
    let tail = &s[digits..];
    if !tail.is_empty() && tail != unit {
        return None;
    }
    // (more digits than a number holds is more than any bound)
    let v = s[..digits].parse::<i64>().unwrap_or(i64::MAX);
    Some(v.min(i64::from(max)) as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels_round_as_qcolor_does() {
        assert_eq!(to_rgba(Hsl { h: 0.0, s: 1.0, l: 0.5, a: 1.0 }), Rgba { r: 255, g: 0, b: 0, a: 255 });
        assert_eq!(to_rgba(Hsl { h: 1.0 / 3.0, s: 1.0, l: 0.25, a: 0.5 }), Rgba { r: 0, g: 128, b: 0, a: 128 }); // 0.5 is 32768 of 65535: its top 8 bits
        assert_eq!(channel8(f32::NAN), 0);
        // a grey keeps the hue it is given
        let grey = from_rgba(Rgba { r: 128, g: 128, b: 128, a: 255 }, 0.7);
        assert_eq!((grey.h, grey.s), (0.7, 0.0));
        let blue = from_rgba(Rgba { r: 0, g: 0, b: 255, a: 255 }, 0.0);
        assert!((blue.h - 2.0 / 3.0).abs() < 1e-6 && blue.s == 1.0 && blue.l == 0.5);
        // HSV and back
        let c = Hsl { h: 0.3, s: 0.6, l: 0.4, a: 1.0 };
        let back = to_hsl(to_hsv(c));
        assert!((back.s - c.s).abs() < 1e-5 && (back.l - c.l).abs() < 1e-6);
        assert_eq!(to_hsv(Hsl { h: 0.1, s: 1.0, l: 0.0, a: 1.0 }).s, 0.0);
    }

    #[test]
    fn the_fields_texts() {
        let c = Rgba { r: 255, g: 0, b: 170, a: 128 };
        assert_eq!((hex_text(c), hex_argb_text(c)), ("#ff00aa".to_string(), "#80ff00aa".to_string()));
        assert_eq!((degrees_text(0.5), percent_text(0.255)), ("180\u{b0}".to_string(), "26%".to_string()));
        assert_eq!(parse_hex(" #f0a "), Some((Rgba { r: 255, g: 0, b: 170, a: 255 }, false)));
        assert_eq!(parse_hex("80FF00AA"), Some((c, true)));
        assert_eq!(parse_hex("SteelBlue"), Some((Rgba { r: 0x46, g: 0x82, b: 0xB4, a: 255 }, false)));
        assert_eq!(parse_hex("transparent"), Some((Rgba { r: 0, g: 0, b: 0, a: 0 }, true)));
        assert_eq!((parse_hex("#steel"), parse_hex("#12345"), parse_hex("")), (None, None, None));
        assert_eq!((parse_number("75%", "%", 100), parse_number("400", "", 255), parse_number("12px", "%", 100)), (Some(75), Some(255), None));
        assert_eq!((parse_number("%", "%", 100), parse_number("99999999999999999999", "", 360)), (None, Some(360)));
    }
}
