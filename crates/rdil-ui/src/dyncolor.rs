//! What the Material You Theme reads (DIL's dil::color::theme_role): one role of the scheme
//! its inputs make, through rdil-color (D63).
//!
//! `use_system`: an Android 12+ phone's own colours, when it handed some over
//! ([`crate::screen::dynamic_colors`]) -- the roles themselves from Android 14 on, else a
//! scheme laid on its palettes -- and otherwise the seed's. The last few schemes made are
//! kept, so the fifty-odd roles of one Theme cost one scheme, and so do those of a few
//! Themes read in turn (a light page, a dark sheet). The cache is the context's (D31).

use crate::cx::Cx;
pub use rdil_color::{ROLE_COUNT, role_index, role_name, variant_index};

#[derive(Clone, Copy, Debug, PartialEq)]
struct Key {
    theme: rdil_color::ThemeKey,
    /// 0: the seed's
    system_serial: u32,
}

#[derive(Debug, Default)]
pub(crate) struct Schemes {
    /// four schemes, the least lately used making room
    entries: [Option<(Key, rdil_color::Scheme, u64)>; 4],
    clock: u64,
}

/// One role of the scheme: `seed` and the answer in rdil's packing (0xAABBGGRR).
#[allow(clippy::too_many_arguments)]
pub fn theme_role(cx: &Cx, role: i32, seed: u32, variant: i32, contrast: f64, dark: bool, spec: i32, use_system: bool) -> u32 {
    if role < 0 || role as usize >= ROLE_COUNT {
        return 0;
    }
    let sys = crate::screen::dynamic_colors(cx);
    let system = use_system && sys.serial != 0;
    // the contrast keyed clamped, so a NaN is one key
    let key = Key { theme: rdil_color::ThemeKey { seed, variant, contrast: rdil_color::clamped_contrast(contrast), dark, spec }, system_serial: if system { sys.serial } else { 0 } };
    let mut cache = cx.schemes.borrow_mut();
    cache.clock += 1;
    let clock = cache.clock;
    if let Some(e) = cache.entries.iter_mut().flatten().find(|e| e.0 == key) {
        e.2 = clock;
        return rdil_color::to_dil(e.1.argb[role as usize]);
    }
    let made = if system {
        // What the phone laid on its palettes, then whatever roles it named itself on top
        // (Android 14 on: every role it has a resource for).
        rdil_color::system_scheme(&sys.palettes, if dark { &sys.dark } else { &sys.light }, dark, contrast, spec)
    } else {
        rdil_color::theme_scheme(&rdil_color::ThemeKey { seed, variant, contrast, dark, spec })
    };
    let answer = rdil_color::to_dil(made.argb[role as usize]);
    // the least lately used (an empty one first) makes room
    let at = (0..cache.entries.len()).min_by_key(|&i| cache.entries[i].as_ref().map_or(0, |e| e.2)).unwrap_or(0);
    cache.entries[at] = Some((key, made, clock));
    answer
}
