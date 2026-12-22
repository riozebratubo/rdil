//! ColorSpec2021 and ColorSpec2025 (DIL's dil_dynamic_color.cpp, the Java library's
//! dynamiccolor package). DIL has two classes, 2025's deriving from 2021's and overriding
//! what changed; here one [`ColorSpec`] with a flag, each role a method that picks 2025's
//! body when it has one (`*_25`, in spec2025.rs) and 2021's (`*_21`) otherwise -- so a
//! call made inside a 2021 body still reaches 2025's override, as DIL's virtual calls do.

use crate::mcu::{self, Hct};
use crate::{Builder, ColorPtr, ContrastCurve, DynamicColor, DynamicScheme, Func, PalettePtr, Platform, Spec, ToneDeltaPair, TonePolarity, TonalPalette, Variant, clamp_double, curve};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ColorSpec {
    pub(crate) v2025: bool,
}

/// ColorSpecs.get(specVersion).
pub(crate) fn color_spec(v: Spec) -> ColorSpec {
    ColorSpec { v2025: v == Spec::Spec2025 }
}

// (s) -> s.primaryPalette and friends.
pub(crate) fn primary_p() -> Func<PalettePtr> {
    Rc::new(|s| s.primary_palette.clone())
}
pub(crate) fn secondary_p() -> Func<PalettePtr> {
    Rc::new(|s| s.secondary_palette.clone())
}
pub(crate) fn tertiary_p() -> Func<PalettePtr> {
    Rc::new(|s| s.tertiary_palette.clone())
}
pub(crate) fn neutral() -> Func<PalettePtr> {
    Rc::new(|s| s.neutral_palette.clone())
}
pub(crate) fn neutral_variant() -> Func<PalettePtr> {
    Rc::new(|s| s.neutral_variant_palette.clone())
}
pub(crate) fn error_p() -> Func<PalettePtr> {
    Rc::new(|s| s.error_palette.clone())
}

pub(crate) fn is_fidelity(s: &DynamicScheme) -> bool {
    matches!(s.variant, Variant::Fidelity | Variant::Content)
}

pub(crate) fn is_monochrome(s: &DynamicScheme) -> bool {
    s.variant == Variant::Monochrome
}

pub(crate) fn find_desired_chroma_by_tone(hue: f64, chroma: f64, tone: f64, by_decreasing_tone: bool) -> f64 {
    let mut answer = tone;
    let mut closest_to_chroma = Hct::new(hue, chroma, tone);
    if closest_to_chroma.chroma() < chroma {
        let mut chroma_peak = closest_to_chroma.chroma();
        while closest_to_chroma.chroma() < chroma {
            answer += if by_decreasing_tone { -1.0 } else { 1.0 };
            let potential_solution = Hct::new(hue, chroma, answer);
            if chroma_peak > potential_solution.chroma() {
                break;
            }
            if (potential_solution.chroma() - chroma).abs() < 0.4 {
                break;
            }
            let potential_delta = (potential_solution.chroma() - chroma).abs();
            let current_delta = (closest_to_chroma.chroma() - chroma).abs();
            if potential_delta < current_delta {
                closest_to_chroma = potential_solution;
            }
            chroma_peak = chroma_peak.max(potential_solution.chroma());
        }
    }
    answer
}

fn pair(a: ColorPtr, b: ColorPtr, delta: f64, p: TonePolarity, stay: bool) -> Option<ToneDeltaPair> {
    Some(ToneDeltaPair::new(a, b, delta, p, stay))
}

macro_rules! dispatch {
    ($($name:ident),* $(,)?) => {
        #[allow(dead_code)]
        impl ColorSpec {
            $(
                pub(crate) fn $name(&self) -> ColorPtr {
                    paste_25!($name, self)
                }
            )*
        }
    };
}

/// 2025's body when that spec has one, 2021's otherwise (spec2025.rs's `has_25` list).
macro_rules! paste_25 {
    ($name:ident, $self:ident) => {
        $self.pick(stringify!($name))
    };
}

impl ColorSpec {
    /// The role at `i` of DIL_COLOR_ROLES (kRoleFns), or None for a `*Dim` 2021 lacks.
    pub(crate) fn role(&self, i: usize) -> Option<ColorPtr> {
        let name = crate::role_name(i as i32);
        match name {
            "primary_dim" => self.primary_dim(),
            "secondary_dim" => self.secondary_dim(),
            "tertiary_dim" => self.tertiary_dim(),
            "error_dim" => self.error_dim(),
            "" => None,
            n => Some(self.pick(n)),
        }
    }

    /// One role by its name: 2025's body when that spec overrides it.
    pub(crate) fn pick(&self, name: &str) -> ColorPtr {
        if self.v2025
            && let Some(c) = self.role_25(name)
        {
            return c;
        }
        self.role_21(name)
    }

    pub(crate) fn primary_dim(&self) -> Option<ColorPtr> {
        if self.v2025 { Some(self.primary_dim_25()) } else { None }
    }
    pub(crate) fn secondary_dim(&self) -> Option<ColorPtr> {
        if self.v2025 { Some(self.secondary_dim_25()) } else { None }
    }
    pub(crate) fn tertiary_dim(&self) -> Option<ColorPtr> {
        if self.v2025 { Some(self.tertiary_dim_25()) } else { None }
    }
    pub(crate) fn error_dim(&self) -> Option<ColorPtr> {
        if self.v2025 { Some(self.error_dim_25()) } else { None }
    }

    /// this::highestSurface
    pub(crate) fn highest_surface(&self, s: &DynamicScheme) -> ColorPtr {
        if self.v2025 {
            return self.highest_surface_25(s);
        }
        if s.is_dark { self.surface_bright() } else { self.surface_dim() }
    }

    pub(crate) fn highest_surface_fn(&self) -> impl Fn(&DynamicScheme) -> Option<ColorPtr> + 'static {
        let sp = *self;
        move |s| Some(sp.highest_surface(s))
    }

    pub(crate) fn get_hct(&self, scheme: &DynamicScheme, color: &DynamicColor) -> Hct {
        if self.v2025 {
            return self.get_hct_25(scheme, color);
        }
        let tone = self.get_tone(scheme, color);
        color.palette_of(scheme).get_hct(tone)
    }

    pub(crate) fn get_tone(&self, scheme: &DynamicScheme, color: &DynamicColor) -> f64 {
        if self.v2025 {
            return self.get_tone_25(scheme, color);
        }
        self.get_tone_21(scheme, color)
    }

    pub(crate) fn get_tone_21(&self, scheme: &DynamicScheme, color: &DynamicColor) -> f64 {
        let decreasing_contrast = scheme.contrast_level < 0.0;
        let tone_delta_pair = color.tone_delta_pair.as_ref().and_then(|f| f(scheme));

        // Case 1: dual foreground, pair of colors with delta constraint.
        if let Some(tdp) = tone_delta_pair {
            let (role_a, role_b, delta, polarity, stay_together) = (&tdp.role_a, &tdp.role_b, tdp.delta, tdp.polarity, tdp.stay_together);
            let a_is_nearer = polarity == TonePolarity::Nearer || (polarity == TonePolarity::Lighter && !scheme.is_dark) || (polarity == TonePolarity::Darker && !scheme.is_dark);
            let (nearer, farther) = if a_is_nearer { (role_a, role_b) } else { (role_b, role_a) };
            let am_nearer = color.name == nearer.name;
            let expansion_dir = if scheme.is_dark { 1.0 } else { -1.0 };
            let mut n_tone = nearer.tone_fn(scheme);
            let mut f_tone = farther.tone_fn(scheme);

            // 1st round: solve to min for each, if background and contrast curve are
            // defined.
            if let (Some(bgf), Some(ncf), Some(fcf)) = (&color.background, &nearer.contrast_curve, &farther.contrast_curve)
                && let (Some(bg), Some(n_curve), Some(f_curve)) = (bgf(scheme), ncf(scheme), fcf(scheme))
            {
                let n_contrast = n_curve.get(scheme.contrast_level);
                let f_contrast = f_curve.get(scheme.contrast_level);
                let bg_tone = bg.get_tone(scheme);
                // If a color is good enough, it is not adjusted.
                if mcu::ratio_of_tones(bg_tone, n_tone) < n_contrast {
                    n_tone = DynamicColor::foreground_tone(bg_tone, n_contrast);
                }
                if mcu::ratio_of_tones(bg_tone, f_tone) < f_contrast {
                    f_tone = DynamicColor::foreground_tone(bg_tone, f_contrast);
                }
                if decreasing_contrast {
                    // If decreasing contrast, adjust color to the "bare minimum" that
                    // satisfies contrast.
                    n_tone = DynamicColor::foreground_tone(bg_tone, n_contrast);
                    f_tone = DynamicColor::foreground_tone(bg_tone, f_contrast);
                }
            }

            // If constraint is not satisfied, try another round.
            if (f_tone - n_tone) * expansion_dir < delta {
                // 2nd round: expand farther to match delta.
                f_tone = clamp_double(0.0, 100.0, n_tone + delta * expansion_dir);
                if (f_tone - n_tone) * expansion_dir < delta {
                    // 3rd round: contract nearer to match delta.
                    n_tone = clamp_double(0.0, 100.0, f_tone - delta * expansion_dir);
                }
            }

            // Avoids the 50-59 awkward zone.
            if (50.0..60.0).contains(&n_tone) {
                // If `nearer` is in the awkward zone, move it away, together with `farther`.
                if expansion_dir > 0.0 {
                    n_tone = 60.0;
                    f_tone = f_tone.max(n_tone + delta * expansion_dir);
                } else {
                    n_tone = 49.0;
                    f_tone = f_tone.min(n_tone + delta * expansion_dir);
                }
            } else if (50.0..60.0).contains(&f_tone) {
                if stay_together {
                    // Fixes both, to avoid two colors on opposite sides of the "awkward
                    // zone".
                    if expansion_dir > 0.0 {
                        n_tone = 60.0;
                        f_tone = f_tone.max(n_tone + delta * expansion_dir);
                    } else {
                        n_tone = 49.0;
                        f_tone = f_tone.min(n_tone + delta * expansion_dir);
                    }
                } else if expansion_dir > 0.0 {
                    // Not required to stay together; fixes just one.
                    f_tone = 60.0;
                } else {
                    f_tone = 49.0;
                }
            }
            return if am_nearer { n_tone } else { f_tone };
        }

        // Case 2: No contrast pair; just solve for itself.
        let mut answer = color.tone_fn(scheme);
        let bg_color = color.background.as_ref().and_then(|f| f(scheme));
        let curve_now = color.contrast_curve.as_ref().and_then(|f| f(scheme));
        let (Some(bg_color), Some(curve_now)) = (bg_color, curve_now) else {
            return answer; // No adjustment for colors with no background.
        };
        let bg_tone = bg_color.get_tone(scheme);
        let desired_ratio = curve_now.get(scheme.contrast_level);
        if mcu::ratio_of_tones(bg_tone, answer) < desired_ratio {
            // Rough improvement.
            answer = DynamicColor::foreground_tone(bg_tone, desired_ratio);
        }
        if decreasing_contrast {
            answer = DynamicColor::foreground_tone(bg_tone, desired_ratio);
        }
        if color.is_background && (50.0..60.0).contains(&answer) {
            // Must adjust
            answer = if mcu::ratio_of_tones(49.0, bg_tone) >= desired_ratio { 49.0 } else { 60.0 };
        }
        let Some(second) = color.second_background.as_ref().and_then(|f| f(scheme)) else { return answer };

        // Case 3: Adjust for dual backgrounds.
        let (bg_tone1, bg_tone2) = (bg_color.get_tone(scheme), second.get_tone(scheme));
        let (upper, lower) = (bg_tone1.max(bg_tone2), bg_tone1.min(bg_tone2));
        if mcu::ratio_of_tones(upper, answer) >= desired_ratio && mcu::ratio_of_tones(lower, answer) >= desired_ratio {
            return answer;
        }
        // The darkest light tone that satisfies the desired ratio, or -1 if such ratio
        // cannot be reached.
        let light_option = mcu::lighter(upper, desired_ratio);
        // The lightest dark tone that satisfies the desired ratio, or -1.
        let dark_option = mcu::darker(lower, desired_ratio);
        let mut availables = Vec::new();
        if light_option != -1.0 {
            availables.push(light_option);
        }
        if dark_option != -1.0 {
            availables.push(dark_option);
        }
        let prefers_light = DynamicColor::tone_prefers_light_foreground(bg_tone1) || DynamicColor::tone_prefers_light_foreground(bg_tone2);
        if prefers_light {
            return if light_option == -1.0 { 100.0 } else { light_option };
        }
        if availables.len() == 1 {
            return availables[0];
        }
        if dark_option == -1.0 { 0.0 } else { dark_option }
    }

    // ---- scheme palettes ------------------------------------------------------------------

    pub(crate) fn get_primary_palette(&self, variant: Variant, src: &Hct, dark: bool, p: Platform, contrast: f64) -> PalettePtr {
        if self.v2025
            && let Some(x) = self.get_primary_palette_25(variant, src, dark, p, contrast)
        {
            return x;
        }
        let f = TonalPalette::from_hue_and_chroma;
        match variant {
            Variant::Content | Variant::Fidelity => f(src.hue(), src.chroma()),
            Variant::FruitSalad => f(mcu::sanitize_degrees_double(src.hue() - 50.0), 48.0),
            Variant::Monochrome => f(src.hue(), 0.0),
            Variant::Neutral => f(src.hue(), 12.0),
            Variant::Rainbow => f(src.hue(), 48.0),
            Variant::TonalSpot => f(src.hue(), 36.0),
            Variant::Expressive => f(mcu::sanitize_degrees_double(src.hue() + 240.0), 40.0),
            Variant::Vibrant => f(src.hue(), 200.0),
        }
    }

    pub(crate) fn get_secondary_palette(&self, variant: Variant, src: &Hct, dark: bool, p: Platform, contrast: f64) -> PalettePtr {
        if self.v2025
            && let Some(x) = self.get_secondary_palette_25(variant, src, dark, p, contrast)
        {
            return x;
        }
        let f = TonalPalette::from_hue_and_chroma;
        match variant {
            Variant::Content | Variant::Fidelity => f(src.hue(), (src.chroma() - 32.0).max(src.chroma() * 0.5)),
            Variant::FruitSalad => f(mcu::sanitize_degrees_double(src.hue() - 50.0), 36.0),
            Variant::Monochrome => f(src.hue(), 0.0),
            Variant::Neutral => f(src.hue(), 8.0),
            Variant::Rainbow | Variant::TonalSpot => f(src.hue(), 16.0),
            Variant::Expressive => f(DynamicScheme::get_rotated_hue(src, &[0.0, 21.0, 51.0, 121.0, 151.0, 191.0, 271.0, 321.0, 360.0], &[45.0, 95.0, 45.0, 20.0, 45.0, 90.0, 45.0, 45.0, 45.0]), 24.0),
            Variant::Vibrant => f(DynamicScheme::get_rotated_hue(src, &[0.0, 41.0, 61.0, 101.0, 131.0, 181.0, 251.0, 301.0, 360.0], &[18.0, 15.0, 10.0, 12.0, 15.0, 18.0, 15.0, 12.0, 12.0]), 24.0),
        }
    }

    pub(crate) fn get_tertiary_palette(&self, variant: Variant, src: &Hct, dark: bool, p: Platform, contrast: f64) -> PalettePtr {
        if self.v2025
            && let Some(x) = self.get_tertiary_palette_25(variant, src, dark, p, contrast)
        {
            return x;
        }
        let f = TonalPalette::from_hue_and_chroma;
        match variant {
            Variant::Content => TonalPalette::from_hct(&mcu::fix_if_disliked(mcu::TemperatureCache::new(*src).analogous_colors(3, 6)[2])),
            Variant::Fidelity => TonalPalette::from_hct(&mcu::fix_if_disliked(mcu::TemperatureCache::new(*src).complement())),
            Variant::FruitSalad => f(src.hue(), 36.0),
            Variant::Monochrome => f(src.hue(), 0.0),
            Variant::Neutral => f(src.hue(), 16.0),
            Variant::Rainbow | Variant::TonalSpot => f(mcu::sanitize_degrees_double(src.hue() + 60.0), 24.0),
            Variant::Expressive => f(DynamicScheme::get_rotated_hue(src, &[0.0, 21.0, 51.0, 121.0, 151.0, 191.0, 271.0, 321.0, 360.0], &[120.0, 120.0, 20.0, 45.0, 20.0, 15.0, 20.0, 120.0, 120.0]), 32.0),
            Variant::Vibrant => f(DynamicScheme::get_rotated_hue(src, &[0.0, 41.0, 61.0, 101.0, 131.0, 181.0, 251.0, 301.0, 360.0], &[35.0, 30.0, 20.0, 25.0, 30.0, 35.0, 30.0, 25.0, 25.0]), 32.0),
        }
    }

    pub(crate) fn get_neutral_palette(&self, variant: Variant, src: &Hct, dark: bool, p: Platform, contrast: f64) -> PalettePtr {
        if self.v2025
            && let Some(x) = self.get_neutral_palette_25(variant, src, dark, p, contrast)
        {
            return x;
        }
        let f = TonalPalette::from_hue_and_chroma;
        match variant {
            Variant::Content | Variant::Fidelity => f(src.hue(), src.chroma() / 8.0),
            Variant::FruitSalad => f(src.hue(), 10.0),
            Variant::Monochrome | Variant::Rainbow => f(src.hue(), 0.0),
            Variant::Neutral => f(src.hue(), 2.0),
            Variant::TonalSpot => f(src.hue(), 6.0),
            Variant::Expressive => f(mcu::sanitize_degrees_double(src.hue() + 15.0), 8.0),
            Variant::Vibrant => f(src.hue(), 10.0),
        }
    }

    pub(crate) fn get_neutral_variant_palette(&self, variant: Variant, src: &Hct, dark: bool, p: Platform, contrast: f64) -> PalettePtr {
        if self.v2025
            && let Some(x) = self.get_neutral_variant_palette_25(variant, src, dark, p, contrast)
        {
            return x;
        }
        let f = TonalPalette::from_hue_and_chroma;
        match variant {
            Variant::Content | Variant::Fidelity => f(src.hue(), (src.chroma() / 8.0) + 4.0),
            Variant::FruitSalad => f(src.hue(), 16.0),
            Variant::Monochrome | Variant::Rainbow => f(src.hue(), 0.0),
            Variant::Neutral => f(src.hue(), 2.0),
            Variant::TonalSpot => f(src.hue(), 8.0),
            Variant::Expressive => f(mcu::sanitize_degrees_double(src.hue() + 15.0), 12.0),
            Variant::Vibrant => f(src.hue(), 12.0),
        }
    }

    /// The default error palette (hue 25, chroma 84) unless 2025's says otherwise.
    pub(crate) fn get_error_palette(&self, variant: Variant, src: &Hct, dark: bool, p: Platform, contrast: f64) -> PalettePtr {
        if self.v2025
            && let Some(x) = self.get_error_palette_25(variant, src, dark, p, contrast)
        {
            return x;
        }
        TonalPalette::from_hue_and_chroma(25.0, 84.0)
    }

    // ---- the 2021 roles --------------------------------------------------------------------

    /// 2021's body of a role, by its name.
    pub(crate) fn role_21(&self, name: &str) -> ColorPtr {
        let sp = *self;
        let nb = || Builder::new().name(name);
        // the shapes most roles share
        let simple = |pal: Func<PalettePtr>, dark: f64, light: f64| nb().palette(pal).tone(move |s| if s.is_dark { dark } else { light });
        let bg_surface = |pal: Func<PalettePtr>, dark: f64, light: f64| simple(pal, dark, light).is_background(true);
        let curved = |c: ContrastCurve, s: &DynamicScheme| c.get(s.contrast_level);
        match name {
            // ---- main palettes' key colours ----
            "primary_palette_key_color" => nb().palette(primary_p()).tone(|s| s.primary_palette.key_color().tone()).build(),
            "secondary_palette_key_color" => nb().palette(secondary_p()).tone(|s| s.secondary_palette.key_color().tone()).build(),
            "tertiary_palette_key_color" => nb().palette(tertiary_p()).tone(|s| s.tertiary_palette.key_color().tone()).build(),
            "neutral_palette_key_color" => nb().palette(neutral()).tone(|s| s.neutral_palette.key_color().tone()).build(),
            "neutral_variant_palette_key_color" => nb().palette(neutral_variant()).tone(|s| s.neutral_variant_palette.key_color().tone()).build(),
            "error_palette_key_color" => nb().palette(error_p()).tone(|s| s.error_palette.key_color().tone()).build(),
            // ---- surfaces ----
            "background" | "surface" => bg_surface(neutral(), 6.0, 98.0).build(),
            "on_background" => simple(neutral(), 90.0, 10.0).background(move |_| Some(sp.background())).contrast_curve(curve(3.0, 3.0, 4.5, 7.0)).build(),
            "surface_dim" => nb().palette(neutral()).tone(move |s| if s.is_dark { 6.0 } else { curved(ContrastCurve::new(87.0, 87.0, 80.0, 75.0), s) }).is_background(true).build(),
            "surface_bright" => nb().palette(neutral()).tone(move |s| if s.is_dark { curved(ContrastCurve::new(24.0, 24.0, 29.0, 34.0), s) } else { 98.0 }).is_background(true).build(),
            "surface_container_lowest" => nb().palette(neutral()).tone(move |s| if s.is_dark { curved(ContrastCurve::new(4.0, 4.0, 2.0, 0.0), s) } else { 100.0 }).is_background(true).build(),
            "surface_container_low" => nb().palette(neutral()).tone(move |s| if s.is_dark { curved(ContrastCurve::new(10.0, 10.0, 11.0, 12.0), s) } else { curved(ContrastCurve::new(96.0, 96.0, 96.0, 95.0), s) }).is_background(true).build(),
            "surface_container" => nb().palette(neutral()).tone(move |s| if s.is_dark { curved(ContrastCurve::new(12.0, 12.0, 16.0, 20.0), s) } else { curved(ContrastCurve::new(94.0, 94.0, 92.0, 90.0), s) }).is_background(true).build(),
            "surface_container_high" => nb().palette(neutral()).tone(move |s| if s.is_dark { curved(ContrastCurve::new(17.0, 17.0, 21.0, 25.0), s) } else { curved(ContrastCurve::new(92.0, 92.0, 88.0, 85.0), s) }).is_background(true).build(),
            "surface_container_highest" => nb().palette(neutral()).tone(move |s| if s.is_dark { curved(ContrastCurve::new(22.0, 22.0, 26.0, 30.0), s) } else { curved(ContrastCurve::new(90.0, 90.0, 84.0, 80.0), s) }).is_background(true).build(),
            "on_surface" => simple(neutral(), 90.0, 10.0).background(sp.highest_surface_fn()).contrast_curve(curve(4.5, 7.0, 11.0, 21.0)).build(),
            "surface_variant" => bg_surface(neutral_variant(), 30.0, 90.0).build(),
            "on_surface_variant" => simple(neutral_variant(), 80.0, 30.0).background(sp.highest_surface_fn()).contrast_curve(curve(3.0, 4.5, 7.0, 11.0)).build(),
            "inverse_surface" => bg_surface(neutral(), 90.0, 20.0).build(),
            "inverse_on_surface" => simple(neutral(), 20.0, 95.0).background(move |_| Some(sp.inverse_surface())).contrast_curve(curve(4.5, 7.0, 11.0, 21.0)).build(),
            "outline" => simple(neutral_variant(), 60.0, 50.0).background(sp.highest_surface_fn()).contrast_curve(curve(1.5, 3.0, 4.5, 7.0)).build(),
            "outline_variant" => simple(neutral_variant(), 30.0, 80.0).background(sp.highest_surface_fn()).contrast_curve(curve(1.0, 1.0, 3.0, 4.5)).build(),
            "shadow" | "scrim" => nb().palette(neutral()).tone(|_| 0.0).build(),
            "surface_tint" => bg_surface(primary_p(), 80.0, 40.0).build(),
            // ---- primary ----
            "primary" => nb()
                .palette(primary_p())
                .tone(|s| if is_monochrome(s) { if s.is_dark { 100.0 } else { 0.0 } } else if s.is_dark { 80.0 } else { 40.0 })
                .is_background(true)
                .background(sp.highest_surface_fn())
                .contrast_curve(curve(3.0, 4.5, 7.0, 7.0))
                .tone_delta_pair(move |_| pair(sp.primary_container(), sp.primary(), 10.0, TonePolarity::Nearer, false))
                .build(),
            "on_primary" => nb().palette(primary_p()).tone(|s| if is_monochrome(s) { if s.is_dark { 10.0 } else { 90.0 } } else if s.is_dark { 20.0 } else { 100.0 }).background(move |_| Some(sp.primary())).contrast_curve(curve(4.5, 7.0, 11.0, 21.0)).build(),
            "primary_container" => nb()
                .palette(primary_p())
                .tone(|s| {
                    if is_fidelity(s) {
                        return s.source_color_hct.tone();
                    }
                    if is_monochrome(s) {
                        return if s.is_dark { 85.0 } else { 25.0 };
                    }
                    if s.is_dark { 30.0 } else { 90.0 }
                })
                .is_background(true)
                .background(sp.highest_surface_fn())
                .contrast_curve(curve(1.0, 1.0, 3.0, 4.5))
                .tone_delta_pair(move |_| pair(sp.primary_container(), sp.primary(), 10.0, TonePolarity::Nearer, false))
                .build(),
            "on_primary_container" => nb()
                .palette(primary_p())
                .tone(move |s| {
                    if is_fidelity(s) {
                        return DynamicColor::foreground_tone(sp.primary_container().tone_fn(s), 4.5);
                    }
                    if is_monochrome(s) {
                        return if s.is_dark { 0.0 } else { 100.0 };
                    }
                    if s.is_dark { 90.0 } else { 30.0 }
                })
                .background(move |_| Some(sp.primary_container()))
                .contrast_curve(curve(3.0, 4.5, 7.0, 11.0))
                .build(),
            "inverse_primary" => simple(primary_p(), 40.0, 80.0).background(move |_| Some(sp.inverse_surface())).contrast_curve(curve(3.0, 4.5, 7.0, 7.0)).build(),
            // ---- secondary ----
            "secondary" => bg_surface(secondary_p(), 80.0, 40.0).background(sp.highest_surface_fn()).contrast_curve(curve(3.0, 4.5, 7.0, 7.0)).tone_delta_pair(move |_| pair(sp.secondary_container(), sp.secondary(), 10.0, TonePolarity::Nearer, false)).build(),
            "on_secondary" => nb().palette(secondary_p()).tone(|s| if is_monochrome(s) { if s.is_dark { 10.0 } else { 100.0 } } else if s.is_dark { 20.0 } else { 100.0 }).background(move |_| Some(sp.secondary())).contrast_curve(curve(4.5, 7.0, 11.0, 21.0)).build(),
            "secondary_container" => nb()
                .palette(secondary_p())
                .tone(|s| {
                    let initial_tone = if s.is_dark { 30.0 } else { 90.0 };
                    if is_monochrome(s) {
                        return if s.is_dark { 30.0 } else { 85.0 };
                    }
                    if !is_fidelity(s) {
                        return initial_tone;
                    }
                    find_desired_chroma_by_tone(s.secondary_palette.hue(), s.secondary_palette.chroma(), initial_tone, !s.is_dark)
                })
                .is_background(true)
                .background(sp.highest_surface_fn())
                .contrast_curve(curve(1.0, 1.0, 3.0, 4.5))
                .tone_delta_pair(move |_| pair(sp.secondary_container(), sp.secondary(), 10.0, TonePolarity::Nearer, false))
                .build(),
            "on_secondary_container" => nb()
                .palette(secondary_p())
                .tone(move |s| {
                    if is_monochrome(s) {
                        return if s.is_dark { 90.0 } else { 10.0 };
                    }
                    if !is_fidelity(s) {
                        return if s.is_dark { 90.0 } else { 30.0 };
                    }
                    DynamicColor::foreground_tone(sp.secondary_container().tone_fn(s), 4.5)
                })
                .background(move |_| Some(sp.secondary_container()))
                .contrast_curve(curve(3.0, 4.5, 7.0, 11.0))
                .build(),
            // ---- tertiary ----
            "tertiary" => nb()
                .palette(tertiary_p())
                .tone(|s| if is_monochrome(s) { if s.is_dark { 90.0 } else { 25.0 } } else if s.is_dark { 80.0 } else { 40.0 })
                .is_background(true)
                .background(sp.highest_surface_fn())
                .contrast_curve(curve(3.0, 4.5, 7.0, 7.0))
                .tone_delta_pair(move |_| pair(sp.tertiary_container(), sp.tertiary(), 10.0, TonePolarity::Nearer, false))
                .build(),
            "on_tertiary" => nb().palette(tertiary_p()).tone(|s| if is_monochrome(s) { if s.is_dark { 10.0 } else { 90.0 } } else if s.is_dark { 20.0 } else { 100.0 }).background(move |_| Some(sp.tertiary())).contrast_curve(curve(4.5, 7.0, 11.0, 21.0)).build(),
            "tertiary_container" => nb()
                .palette(tertiary_p())
                .tone(|s| {
                    if is_monochrome(s) {
                        return if s.is_dark { 60.0 } else { 49.0 };
                    }
                    if !is_fidelity(s) {
                        return if s.is_dark { 30.0 } else { 90.0 };
                    }
                    let proposed_hct = s.tertiary_palette.get_hct(s.source_color_hct.tone());
                    mcu::fix_if_disliked(proposed_hct).tone()
                })
                .is_background(true)
                .background(sp.highest_surface_fn())
                .contrast_curve(curve(1.0, 1.0, 3.0, 4.5))
                .tone_delta_pair(move |_| pair(sp.tertiary_container(), sp.tertiary(), 10.0, TonePolarity::Nearer, false))
                .build(),
            "on_tertiary_container" => nb()
                .palette(tertiary_p())
                .tone(move |s| {
                    if is_monochrome(s) {
                        return if s.is_dark { 0.0 } else { 100.0 };
                    }
                    if !is_fidelity(s) {
                        return if s.is_dark { 90.0 } else { 30.0 };
                    }
                    DynamicColor::foreground_tone(sp.tertiary_container().tone_fn(s), 4.5)
                })
                .background(move |_| Some(sp.tertiary_container()))
                .contrast_curve(curve(3.0, 4.5, 7.0, 11.0))
                .build(),
            // ---- error ----
            "error" => bg_surface(error_p(), 80.0, 40.0).background(sp.highest_surface_fn()).contrast_curve(curve(3.0, 4.5, 7.0, 7.0)).tone_delta_pair(move |_| pair(sp.error_container(), sp.error(), 10.0, TonePolarity::Nearer, false)).build(),
            "on_error" => simple(error_p(), 20.0, 100.0).background(move |_| Some(sp.error())).contrast_curve(curve(4.5, 7.0, 11.0, 21.0)).build(),
            "error_container" => bg_surface(error_p(), 30.0, 90.0).background(sp.highest_surface_fn()).contrast_curve(curve(1.0, 1.0, 3.0, 4.5)).tone_delta_pair(move |_| pair(sp.error_container(), sp.error(), 10.0, TonePolarity::Nearer, false)).build(),
            "on_error_container" => nb().palette(error_p()).tone(|s| if is_monochrome(s) { if s.is_dark { 90.0 } else { 10.0 } } else if s.is_dark { 90.0 } else { 30.0 }).background(move |_| Some(sp.error_container())).contrast_curve(curve(3.0, 4.5, 7.0, 11.0)).build(),
            // ---- fixed ----
            "primary_fixed" => fixed(nb(), primary_p(), 40.0, 90.0, move || pair(sp.primary_fixed(), sp.primary_fixed_dim(), 10.0, TonePolarity::Lighter, true), sp),
            "primary_fixed_dim" => fixed(nb(), primary_p(), 30.0, 80.0, move || pair(sp.primary_fixed(), sp.primary_fixed_dim(), 10.0, TonePolarity::Lighter, true), sp),
            "on_primary_fixed" => on_fixed(nb(), primary_p(), 100.0, 10.0, move || (sp.primary_fixed_dim(), sp.primary_fixed()), curve(4.5, 7.0, 11.0, 21.0)),
            "on_primary_fixed_variant" => on_fixed(nb(), primary_p(), 90.0, 30.0, move || (sp.primary_fixed_dim(), sp.primary_fixed()), curve(3.0, 4.5, 7.0, 11.0)),
            "secondary_fixed" => fixed(nb(), secondary_p(), 80.0, 90.0, move || pair(sp.secondary_fixed(), sp.secondary_fixed_dim(), 10.0, TonePolarity::Lighter, true), sp),
            "secondary_fixed_dim" => fixed(nb(), secondary_p(), 70.0, 80.0, move || pair(sp.secondary_fixed(), sp.secondary_fixed_dim(), 10.0, TonePolarity::Lighter, true), sp),
            "on_secondary_fixed" => on_fixed(nb(), secondary_p(), 10.0, 10.0, move || (sp.secondary_fixed_dim(), sp.secondary_fixed()), curve(4.5, 7.0, 11.0, 21.0)),
            "on_secondary_fixed_variant" => on_fixed(nb(), secondary_p(), 25.0, 30.0, move || (sp.secondary_fixed_dim(), sp.secondary_fixed()), curve(3.0, 4.5, 7.0, 11.0)),
            "tertiary_fixed" => fixed(nb(), tertiary_p(), 40.0, 90.0, move || pair(sp.tertiary_fixed(), sp.tertiary_fixed_dim(), 10.0, TonePolarity::Lighter, true), sp),
            "tertiary_fixed_dim" => fixed(nb(), tertiary_p(), 30.0, 80.0, move || pair(sp.tertiary_fixed(), sp.tertiary_fixed_dim(), 10.0, TonePolarity::Lighter, true), sp),
            "on_tertiary_fixed" => on_fixed(nb(), tertiary_p(), 100.0, 10.0, move || (sp.tertiary_fixed_dim(), sp.tertiary_fixed()), curve(4.5, 7.0, 11.0, 21.0)),
            "on_tertiary_fixed_variant" => on_fixed(nb(), tertiary_p(), 90.0, 30.0, move || (sp.tertiary_fixed_dim(), sp.tertiary_fixed()), curve(3.0, 4.5, 7.0, 11.0)),
            // ---- Android-only roles ----
            "control_activated" => bg_surface(primary_p(), 30.0, 90.0).build(),
            "control_normal" => simple(neutral_variant(), 80.0, 30.0).build(),
            "control_highlight" => simple(neutral(), 100.0, 0.0).opacity(|s| Some(if s.is_dark { 0.20 } else { 0.12 })).build(),
            "text_primary_inverse" | "text_primary_inverse_disable_only" | "text_secondary_and_tertiary_inverse_disabled" | "text_hint_inverse" => simple(neutral(), 10.0, 90.0).build(),
            "text_secondary_and_tertiary_inverse" => simple(neutral_variant(), 30.0, 80.0).build(),
            other => panic!("no colour role {other}"),
        }
    }
}

/// The fixed colours: a monochrome tone or the usual one, both modes alike.
fn fixed(b: Builder, pal: Func<PalettePtr>, mono: f64, tone: f64, pair_of: impl Fn() -> Option<ToneDeltaPair> + 'static, sp: ColorSpec) -> ColorPtr {
    b.palette(pal)
        .tone(move |s| if is_monochrome(s) { mono } else { tone })
        .is_background(true)
        .background(sp.highest_surface_fn())
        .contrast_curve(curve(1.0, 1.0, 3.0, 4.5))
        .tone_delta_pair(move |_| pair_of())
        .build()
}

/// The text on a fixed colour: its dim one behind it, the fixed one as a second background.
fn on_fixed(b: Builder, pal: Func<PalettePtr>, mono: f64, tone: f64, bgs: impl Fn() -> (ColorPtr, ColorPtr) + 'static, cc: impl Fn(&DynamicScheme) -> Option<ContrastCurve> + 'static) -> ColorPtr {
    let bgs = Rc::new(bgs);
    let bgs2 = bgs.clone();
    b.palette(pal)
        .tone(move |s| if is_monochrome(s) { mono } else { tone })
        .background(move |_| Some(bgs().0))
        .second_background(move |_| Some(bgs2().1))
        .contrast_curve(cc)
        .build()
}

dispatch!(
    background,
    surface_dim,
    surface_bright,
    inverse_surface,
    primary,
    primary_container,
    secondary,
    secondary_container,
    tertiary,
    tertiary_container,
    error,
    error_container,
    primary_fixed,
    primary_fixed_dim,
    secondary_fixed,
    secondary_fixed_dim,
    tertiary_fixed,
    tertiary_fixed_dim,
    surface_container_high,
    surface_container_highest,
    surface_container_low,
    surface_container_lowest,
    surface_container,
    surface,
    on_surface,
    on_surface_variant,
    outline,
    outline_variant,
    on_primary,
    on_primary_container,
    on_secondary,
    on_secondary_container,
    on_tertiary,
    on_tertiary_container,
    on_error,
    on_error_container,
    surface_variant,
);
