//! The simulated devices (dil_preview.cpp's kPresets).
//!
//! Insets are what the platform covers in device pixels: a status bar or a camera cutout
//! at the top, a navigation bar at the bottom. Only the moto g86 numbers are measured; the
//! rest are round figures for checking that a layout survives another size.

pub struct Preset {
    pub name: &'static str,
    /// portrait device pixels
    pub w: i32,
    pub h: i32,
    /// as AConfiguration_getDensity() reports it
    pub dpi: i32,
    /// left, top, right, bottom, portrait
    pub insets: [i32; 4],
    /// the face this device draws with, under the font folder
    pub font: &'static str,
    /// the adb serial to fetch it from; "" whichever is attached
    pub serial: &'static str,
}

const fn p(name: &'static str, w: i32, h: i32, dpi: i32, insets: [i32; 4]) -> Preset {
    Preset { name, w, h, dpi, insets, font: "Roboto-Regular.ttf", serial: "" }
}

pub const PRESETS: &[Preset] = &[
    p("moto g86 5G", 1220, 2712, 450, [0, 125, 0, 135]),
    p("generic phone", 1080, 2400, 420, [0, 100, 0, 120]),
    p("generic phone (small)", 720, 1600, 320, [0, 72, 0, 96]),
    p("generic tablet", 1600, 2560, 320, [0, 0, 0, 0]),
    // the iPhone and the iPad: the screen in pixels at its scale (dpi = 160 x scale), the
    // safe area as UIKit reports it in portrait; `--os ios` goes with them
    p("iPhone 17 Pro", 1206, 2622, 480, [0, 186, 0, 102]),
    p("iPhone Air", 1260, 2736, 480, [0, 186, 0, 102]),
    p("iPhone 17e", 1170, 2532, 480, [0, 141, 0, 102]),
    p("iPad Pro 11-inch", 1668, 2420, 320, [0, 48, 0, 40]),
    p("iPad mini", 1488, 2266, 320, [0, 48, 0, 40]),
];

/// A preset by its name (any case) or its index.
pub fn find(want: &str) -> Option<usize> {
    PRESETS.iter().position(|p| p.name.eq_ignore_ascii_case(want)).or_else(|| want.parse::<usize>().ok().filter(|&n| n < PRESETS.len()))
}

/// Rotating moves the cutout and the navigation bar to the short edges: the top inset on
/// the left and the bottom one on the right (the common case).
pub fn rotated_insets(ins: [i32; 4], landscape: bool) -> [i32; 4] {
    if landscape { [ins[1], ins[0], ins[3], ins[2]] } else { ins }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_by_name_or_index() {
        assert_eq!(find("Generic Phone"), Some(1));
        assert_eq!(find("3"), Some(3));
        assert_eq!(find("99"), None);
        assert_eq!(rotated_insets([1, 2, 3, 4], true), [2, 1, 4, 3]);
    }
}
