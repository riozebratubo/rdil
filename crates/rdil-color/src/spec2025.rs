//! ColorSpec2025's overrides (DIL's ColorSpec2025 : ColorSpec2021): each role 2025
//! changes is its 2021 body before Spec2025 and the new one from it on
//! (extendSpecVersion); the dims are 2025's own; the tone and hct rules and the palettes
//! are 2025's.

use crate::mcu::{self, Hct};
use crate::spec::{ColorSpec, error_p, neutral, primary_p, secondary_p, tertiary_p};
use crate::{Builder, ColorPtr, ContrastCurve, DeltaConstraint, DynamicColor, DynamicScheme, PalettePtr, Platform, Spec, ToneDeltaPair, TonePolarity, TonalPalette, Variant, clamp_double, is_blue, is_cyan, is_yellow, to_builder};

fn find_best_tone_for_chroma(hue: f64, chroma: f64, tone: f64, by_decreasing_tone: bool) -> f64 {
    let (mut tone, mut answer) = (tone, tone);
    let mut best_candidate = Hct::new(hue, chroma, answer);
    while best_candidate.chroma() < chroma {
        if !(0.0..=100.0).contains(&tone) {
            break;
        }
        tone += if by_decreasing_tone { -1.0 } else { 1.0 };
        let new_candidate = Hct::new(hue, chroma, tone);
        if best_candidate.chroma() < new_candidate.chroma() {
            best_candidate = new_candidate;
            answer = tone;
        }
    }
    answer
}

fn t_max_c(p: &TonalPalette, lower: f64, upper: f64, chroma_multiplier: f64) -> f64 {
    clamp_double(lower, upper, find_best_tone_for_chroma(p.hue(), p.chroma() * chroma_multiplier, 100.0, true))
}

fn t_max(p: &TonalPalette) -> f64 {
    t_max_c(p, 0.0, 100.0, 1.0)
}

fn t_max_in(p: &TonalPalette, lower: f64, upper: f64) -> f64 {
    t_max_c(p, lower, upper, 1.0)
}

fn t_min_c(p: &TonalPalette, lower: f64, upper: f64) -> f64 {
    clamp_double(lower, upper, find_best_tone_for_chroma(p.hue(), p.chroma(), 0.0, false))
}

fn get_contrast_curve(d: f64) -> ContrastCurve {
    match d {
        1.5 => ContrastCurve::new(1.5, 1.5, 3.0, 5.5),
        3.0 => ContrastCurve::new(3.0, 3.0, 4.5, 7.0),
        4.5 => ContrastCurve::new(4.5, 4.5, 7.0, 11.0),
        6.0 => ContrastCurve::new(6.0, 6.0, 7.0, 11.0),
        7.0 => ContrastCurve::new(7.0, 7.0, 11.0, 21.0),
        9.0 => ContrastCurve::new(9.0, 9.0, 11.0, 21.0),
        11.0 => ContrastCurve::new(11.0, 11.0, 21.0, 21.0),
        21.0 => ContrastCurve::new(21.0, 21.0, 21.0, 21.0),
        _ => ContrastCurve::new(d, d, 7.0, 21.0),
    }
}

fn phone(s: &DynamicScheme) -> bool {
    s.platform == Platform::Phone
}

/// PHONE ? getContrastCurve(a) : getContrastCurve(b)
fn phone_curve(a: f64, b: f64) -> impl Fn(&DynamicScheme) -> Option<ContrastCurve> + 'static {
    move |s| Some(get_contrast_curve(if phone(s) { a } else { b }))
}

fn fixed_curve(a: f64) -> impl Fn(&DynamicScheme) -> Option<ContrastCurve> + 'static {
    move |_| Some(get_contrast_curve(a))
}

/// (s) -> PHONE && contrastLevel > 0 ? getContrastCurve(1.5) : null
fn container_curve() -> impl Fn(&DynamicScheme) -> Option<ContrastCurve> + 'static {
    |s| if phone(s) && s.contrast_level > 0.0 { Some(get_contrast_curve(1.5)) } else { None }
}

/// The chroma multiplier of on_surface, on_surface_variant, outline and outline_variant.
fn neutral_text_chroma(s: &DynamicScheme) -> f64 {
    if phone(s) {
        match s.variant {
            Variant::Neutral => return 2.2,
            Variant::TonalSpot => return 1.7,
            Variant::Expressive => return if is_yellow(s.neutral_palette.hue()) { if s.is_dark { 3.0 } else { 2.3 } } else { 1.6 },
            _ => {}
        }
    }
    1.0
}

fn ends_with(s: &str, tail: &str) -> bool {
    s.ends_with(tail)
}

fn get_expressive_neutral_hue(src: &Hct) -> f64 {
    DynamicScheme::get_rotated_hue(src, &[0.0, 71.0, 124.0, 253.0, 278.0, 300.0, 360.0], &[10.0, 0.0, 10.0, 0.0, 10.0, 0.0])
}

fn get_expressive_neutral_chroma(src: &Hct, dark: bool, p: Platform) -> f64 {
    let neutral_hue = get_expressive_neutral_hue(src);
    if p == Platform::Phone {
        if dark { if is_yellow(neutral_hue) { 6.0 } else { 14.0 } } else { 18.0 }
    } else {
        12.0
    }
}

fn get_vibrant_neutral_hue(src: &Hct) -> f64 {
    DynamicScheme::get_rotated_hue(src, &[0.0, 38.0, 105.0, 140.0, 333.0, 360.0], &[-14.0, 10.0, -14.0, 10.0, -14.0])
}

fn get_vibrant_neutral_chroma(src: &Hct, p: Platform) -> f64 {
    let neutral_hue = get_vibrant_neutral_hue(src);
    if p == Platform::Phone {
        28.0
    } else if is_blue(neutral_hue) {
        28.0
    } else {
        20.0
    }
}

/// The surfaces' chroma multipliers: (neutral, tonal spot, expressive yellow / other,
/// vibrant), applied when `when` says.
fn surface_chroma(when: impl Fn(&DynamicScheme) -> bool + 'static, n: f64, ts: f64, ey: f64, eo: f64, v: f64) -> impl Fn(&DynamicScheme) -> f64 + 'static {
    move |s| {
        if when(s) {
            match s.variant {
                Variant::Neutral => return n,
                Variant::TonalSpot => return ts,
                Variant::Expressive => return if is_yellow(s.neutral_palette.hue()) { ey } else { eo },
                Variant::Vibrant => return v,
                _ => {}
            }
        }
        1.0
    }
}

impl ColorSpec {
    /// (s) -> PHONE ? (isDark ? surfaceBright() : surfaceDim()) : surfaceContainerHigh()
    fn phone_surface_or_high(&self) -> impl Fn(&DynamicScheme) -> Option<ColorPtr> + 'static {
        let sp = *self;
        move |s| Some(if phone(s) { if s.is_dark { sp.surface_bright() } else { sp.surface_dim() } } else { sp.surface_container_high() })
    }

    /// (s) -> PHONE ? (isDark ? surfaceBright() : surfaceDim()) : null
    fn phone_surface_or_null(&self) -> impl Fn(&DynamicScheme) -> Option<ColorPtr> + 'static {
        let sp = *self;
        move |s| if phone(s) { Some(if s.is_dark { sp.surface_bright() } else { sp.surface_dim() }) } else { None }
    }

    /// 2025 does not change highestSurface.
    pub(crate) fn highest_surface_25(&self, s: &DynamicScheme) -> ColorPtr {
        if s.is_dark { self.surface_bright() } else { self.surface_dim() }
    }

    /// 2025's body of a role it changes, or None.
    pub(crate) fn role_25(&self, name: &str) -> Option<ColorPtr> {
        let sp = *self;
        let nb = || Builder::new().name(name);
        let c2025: ColorPtr = match name {
            // ---- surfaces ----
            // remapped to surface
            "background" => to_builder(&sp.surface()).name("background").build(),
            "on_background" => {
                // remapped to onSurface
                to_builder(&sp.on_surface()).name("on_background").tone(move |s| if s.platform == Platform::Watch { 100.0 } else { sp.on_surface().get_tone(s) }).build()
            }
            "surface" => nb()
                .palette(neutral())
                .tone(|s| {
                    if phone(s) {
                        if s.is_dark {
                            return 4.0;
                        }
                        if is_yellow(s.neutral_palette.hue()) {
                            return 99.0;
                        }
                        if s.variant == Variant::Vibrant {
                            return 97.0;
                        }
                        return 98.0;
                    }
                    0.0
                })
                .is_background(true)
                .build(),
            "surface_dim" => nb()
                .palette(neutral())
                .tone(|s| if s.is_dark { 4.0 } else if is_yellow(s.neutral_palette.hue()) { 90.0 } else if s.variant == Variant::Vibrant { 85.0 } else { 87.0 })
                .is_background(true)
                .chroma_multiplier(surface_chroma(|s| !s.is_dark, 2.5, 1.7, 2.7, 1.75, 1.36))
                .build(),
            "surface_bright" => nb()
                .palette(neutral())
                .tone(|s| if s.is_dark { 18.0 } else if is_yellow(s.neutral_palette.hue()) { 99.0 } else if s.variant == Variant::Vibrant { 97.0 } else { 98.0 })
                .is_background(true)
                .chroma_multiplier(surface_chroma(|s| s.is_dark, 2.5, 1.7, 2.7, 1.75, 1.36))
                .build(),
            "surface_container_lowest" => nb().palette(neutral()).tone(|s| if s.is_dark { 0.0 } else { 100.0 }).is_background(true).build(),
            "surface_container_low" => nb()
                .palette(neutral())
                .tone(|s| if phone(s) { if s.is_dark { 6.0 } else if is_yellow(s.neutral_palette.hue()) { 98.0 } else if s.variant == Variant::Vibrant { 95.0 } else { 96.0 } } else { 15.0 })
                .is_background(true)
                .chroma_multiplier(surface_chroma(phone, 1.3, 1.25, 1.3, 1.15, 1.08))
                .build(),
            "surface_container" => nb()
                .palette(neutral())
                .tone(|s| if phone(s) { if s.is_dark { 9.0 } else if is_yellow(s.neutral_palette.hue()) { 96.0 } else if s.variant == Variant::Vibrant { 92.0 } else { 94.0 } } else { 20.0 })
                .is_background(true)
                .chroma_multiplier(surface_chroma(phone, 1.6, 1.4, 1.6, 1.3, 1.15))
                .build(),
            "surface_container_high" => nb()
                .palette(neutral())
                .tone(|s| if phone(s) { if s.is_dark { 12.0 } else if is_yellow(s.neutral_palette.hue()) { 94.0 } else if s.variant == Variant::Vibrant { 90.0 } else { 92.0 } } else { 25.0 })
                .is_background(true)
                .chroma_multiplier(surface_chroma(phone, 1.9, 1.5, 1.95, 1.45, 1.22))
                .build(),
            "surface_container_highest" => nb()
                .palette(neutral())
                .tone(|s| if s.is_dark { 15.0 } else if is_yellow(s.neutral_palette.hue()) { 92.0 } else if s.variant == Variant::Vibrant { 88.0 } else { 90.0 })
                .is_background(true)
                .chroma_multiplier(surface_chroma(|_| true, 2.2, 1.7, 2.3, 1.6, 1.29))
                .build(),
            "on_surface" => {
                let bg = std::rc::Rc::new(sp.phone_surface_or_high());
                let bg2 = bg.clone();
                nb().palette(neutral())
                    .tone(move |s| {
                        if s.variant == Variant::Vibrant {
                            return t_max_c(&s.neutral_palette, 0.0, 100.0, 1.1);
                        }
                        // For all other variants, the initial tone should be the default
                        // tone, which is the same as the background color.
                        bg2(s).map_or(50.0, |c| c.get_tone(s))
                    })
                    .chroma_multiplier(neutral_text_chroma)
                    .background(move |s| bg(s))
                    .contrast_curve(|s| Some(if s.is_dark && phone(s) { get_contrast_curve(11.0) } else { get_contrast_curve(9.0) }))
                    .build()
            }
            // remapped to surfaceContainerHighest
            "surface_variant" => to_builder(&sp.surface_container_highest()).name("surface_variant").build(),
            "on_surface_variant" => nb()
                .palette(neutral())
                .chroma_multiplier(neutral_text_chroma)
                .background(sp.phone_surface_or_high())
                .contrast_curve(|s| Some(if phone(s) { if s.is_dark { get_contrast_curve(6.0) } else { get_contrast_curve(4.5) } } else { get_contrast_curve(7.0) }))
                .build(),
            "inverse_surface" => nb().palette(neutral()).tone(|s| if s.is_dark { 98.0 } else { 4.0 }).is_background(true).build(),
            "inverse_on_surface" => nb().palette(neutral()).background(move |_| Some(sp.inverse_surface())).contrast_curve(fixed_curve(7.0)).build(),
            "outline" => nb().palette(neutral()).chroma_multiplier(neutral_text_chroma).background(sp.phone_surface_or_high()).contrast_curve(phone_curve(3.0, 4.5)).build(),
            "outline_variant" => nb().palette(neutral()).chroma_multiplier(neutral_text_chroma).background(sp.phone_surface_or_high()).contrast_curve(phone_curve(1.5, 3.0)).build(),
            // remapped to primary
            "surface_tint" => to_builder(&sp.primary()).name("surface_tint").build(),
            // ---- primary ----
            "primary" => nb()
                .palette(primary_p())
                .tone(|s| {
                    let p = &s.primary_palette;
                    match s.variant {
                        Variant::Neutral => {
                            if phone(s) {
                                return if s.is_dark { 80.0 } else { 40.0 };
                            }
                            90.0
                        }
                        Variant::TonalSpot => {
                            if phone(s) {
                                if s.is_dark {
                                    return 80.0;
                                }
                                return t_max(p);
                            }
                            t_max_in(p, 0.0, 90.0)
                        }
                        Variant::Expressive => {
                            if phone(s) {
                                return t_max_in(p, 0.0, if s.is_dark { if is_cyan(p.hue()) { 88.0 } else { 98.0 } } else if is_yellow(p.hue()) { 25.0 } else { 98.0 });
                            }
                            t_max(p) // WATCH
                        }
                        // VIBRANT
                        _ => {
                            if phone(s) {
                                return t_max_in(p, 0.0, if is_cyan(p.hue()) { 88.0 } else { 98.0 });
                            }
                            t_max(p) // WATCH
                        }
                    }
                })
                .is_background(true)
                .background(sp.phone_surface_or_high())
                .contrast_curve(phone_curve(4.5, 7.0))
                .tone_delta_pair(move |s| if phone(s) { Some(ToneDeltaPair::with_constraint(sp.primary_container(), sp.primary(), 5.0, TonePolarity::RelativeLighter, DeltaConstraint::Farther)) } else { None })
                .build(),
            "on_primary" => nb().palette(primary_p()).background(move |s| Some(if phone(s) { sp.primary() } else { sp.primary_dim_25() })).contrast_curve(phone_curve(6.0, 7.0)).build(),
            "primary_container" => nb()
                .palette(primary_p())
                .tone(|s| {
                    let p = &s.primary_palette;
                    if s.platform == Platform::Watch {
                        return 30.0;
                    }
                    match s.variant {
                        Variant::Neutral => if s.is_dark { 30.0 } else { 90.0 },
                        Variant::TonalSpot => if s.is_dark { t_min_c(p, 35.0, 93.0) } else { t_max_in(p, 0.0, 90.0) },
                        Variant::Expressive => if s.is_dark { t_min_c(p, 30.0, 93.0) } else { t_max_in(p, 78.0, if is_cyan(p.hue()) { 88.0 } else { 90.0 }) },
                        // VIBRANT
                        _ => if s.is_dark { t_min_c(p, 66.0, 93.0) } else { t_max_in(p, 66.0, if is_cyan(p.hue()) { 88.0 } else { 93.0 }) },
                    }
                })
                .is_background(true)
                .background(sp.phone_surface_or_null())
                .tone_delta_pair(move |s| if s.platform == Platform::Watch { Some(ToneDeltaPair::with_constraint(sp.primary_container(), sp.primary_dim_25(), 10.0, TonePolarity::Darker, DeltaConstraint::Farther)) } else { None })
                .contrast_curve(container_curve())
                .build(),
            "on_primary_container" => nb().palette(primary_p()).background(move |_| Some(sp.primary_container())).contrast_curve(phone_curve(6.0, 7.0)).build(),
            "inverse_primary" => nb().palette(primary_p()).tone(|s| t_max(&s.primary_palette)).background(move |_| Some(sp.inverse_surface())).contrast_curve(phone_curve(6.0, 7.0)).build(),
            // ---- secondary ----
            "secondary" => nb()
                .palette(secondary_p())
                .tone(|s| {
                    let p = &s.secondary_palette;
                    if s.platform == Platform::Watch {
                        return if s.variant == Variant::Neutral { 90.0 } else { t_max_in(p, 0.0, 90.0) };
                    }
                    match s.variant {
                        Variant::Neutral => if s.is_dark { t_min_c(p, 0.0, 98.0) } else { t_max(p) },
                        Variant::Vibrant => t_max_in(p, 0.0, if s.is_dark { 90.0 } else { 98.0 }),
                        // EXPRESSIVE and TONAL_SPOT
                        _ => if s.is_dark { 80.0 } else { t_max(p) },
                    }
                })
                .is_background(true)
                .background(sp.phone_surface_or_high())
                .contrast_curve(phone_curve(4.5, 7.0))
                .tone_delta_pair(move |s| if phone(s) { Some(ToneDeltaPair::with_constraint(sp.secondary_container(), sp.secondary(), 5.0, TonePolarity::RelativeLighter, DeltaConstraint::Farther)) } else { None })
                .build(),
            "on_secondary" => nb().palette(secondary_p()).background(move |s| Some(if phone(s) { sp.secondary() } else { sp.secondary_dim_25() })).contrast_curve(phone_curve(6.0, 7.0)).build(),
            "secondary_container" => nb()
                .palette(secondary_p())
                .tone(|s| {
                    let p = &s.secondary_palette;
                    if s.platform == Platform::Watch {
                        return 30.0;
                    }
                    match s.variant {
                        Variant::Vibrant => if s.is_dark { t_min_c(p, 30.0, 40.0) } else { t_max_in(p, 84.0, 90.0) },
                        Variant::Expressive => if s.is_dark { 15.0 } else { t_max_in(p, 90.0, 95.0) },
                        _ => if s.is_dark { 25.0 } else { 90.0 },
                    }
                })
                .is_background(true)
                .background(sp.phone_surface_or_null())
                .tone_delta_pair(move |s| if s.platform == Platform::Watch { Some(ToneDeltaPair::with_constraint(sp.secondary_container(), sp.secondary_dim_25(), 10.0, TonePolarity::Darker, DeltaConstraint::Farther)) } else { None })
                .contrast_curve(container_curve())
                .build(),
            "on_secondary_container" => nb().palette(secondary_p()).background(move |_| Some(sp.secondary_container())).contrast_curve(phone_curve(6.0, 7.0)).build(),
            // ---- tertiary ----
            "tertiary" => nb()
                .palette(tertiary_p())
                .tone(|s| {
                    let p = &s.tertiary_palette;
                    if s.platform == Platform::Watch {
                        return if s.variant == Variant::TonalSpot { t_max_in(p, 0.0, 90.0) } else { t_max(p) };
                    }
                    if matches!(s.variant, Variant::Expressive | Variant::Vibrant) {
                        return t_max_in(p, 0.0, if is_cyan(p.hue()) { 88.0 } else if s.is_dark { 98.0 } else { 100.0 });
                    }
                    // NEUTRAL and TONAL_SPOT
                    if s.is_dark { t_max_in(p, 0.0, 98.0) } else { t_max(p) }
                })
                .is_background(true)
                .background(sp.phone_surface_or_high())
                .contrast_curve(phone_curve(4.5, 7.0))
                .tone_delta_pair(move |s| if phone(s) { Some(ToneDeltaPair::with_constraint(sp.tertiary_container(), sp.tertiary(), 5.0, TonePolarity::RelativeLighter, DeltaConstraint::Farther)) } else { None })
                .build(),
            "on_tertiary" => nb().palette(tertiary_p()).background(move |s| Some(if phone(s) { sp.tertiary() } else { sp.tertiary_dim_25() })).contrast_curve(phone_curve(6.0, 7.0)).build(),
            "tertiary_container" => nb()
                .palette(tertiary_p())
                .tone(|s| {
                    let p = &s.tertiary_palette;
                    if s.platform == Platform::Watch {
                        return if s.variant == Variant::TonalSpot { t_max_in(p, 0.0, 90.0) } else { t_max(p) };
                    }
                    match s.variant {
                        Variant::Neutral => if s.is_dark { t_max_in(p, 0.0, 93.0) } else { t_max_in(p, 0.0, 96.0) },
                        Variant::TonalSpot => t_max_in(p, 0.0, if s.is_dark { 93.0 } else { 100.0 }),
                        Variant::Expressive => t_max_in(p, 75.0, if is_cyan(p.hue()) { 88.0 } else if s.is_dark { 93.0 } else { 100.0 }),
                        // VIBRANT
                        _ => if s.is_dark { t_max_in(p, 0.0, 93.0) } else { t_max_in(p, 72.0, 100.0) },
                    }
                })
                .is_background(true)
                .background(sp.phone_surface_or_null())
                .tone_delta_pair(move |s| if s.platform == Platform::Watch { Some(ToneDeltaPair::with_constraint(sp.tertiary_container(), sp.tertiary_dim_25(), 10.0, TonePolarity::Darker, DeltaConstraint::Farther)) } else { None })
                .contrast_curve(container_curve())
                .build(),
            "on_tertiary_container" => nb().palette(tertiary_p()).background(move |_| Some(sp.tertiary_container())).contrast_curve(phone_curve(6.0, 7.0)).build(),
            // ---- error ----
            "error" => nb()
                .palette(error_p())
                .tone(|s| if phone(s) { if s.is_dark { t_min_c(&s.error_palette, 0.0, 98.0) } else { t_max(&s.error_palette) } } else { t_min_c(&s.error_palette, 0.0, 100.0) })
                .is_background(true)
                .background(sp.phone_surface_or_high())
                .contrast_curve(phone_curve(4.5, 7.0))
                .tone_delta_pair(move |s| if phone(s) { Some(ToneDeltaPair::with_constraint(sp.error_container(), sp.error(), 5.0, TonePolarity::RelativeLighter, DeltaConstraint::Farther)) } else { None })
                .build(),
            "on_error" => nb().palette(error_p()).background(move |s| Some(if phone(s) { sp.error() } else { sp.error_dim_25() })).contrast_curve(phone_curve(6.0, 7.0)).build(),
            "error_container" => nb()
                .palette(error_p())
                .tone(|s| if s.platform == Platform::Watch { 30.0 } else if s.is_dark { t_min_c(&s.error_palette, 30.0, 93.0) } else { t_max_in(&s.error_palette, 0.0, 90.0) })
                .is_background(true)
                .background(sp.phone_surface_or_null())
                .tone_delta_pair(move |s| if s.platform == Platform::Watch { Some(ToneDeltaPair::with_constraint(sp.error_container(), sp.error_dim_25(), 10.0, TonePolarity::Darker, DeltaConstraint::Farther)) } else { None })
                .contrast_curve(container_curve())
                .build(),
            "on_error_container" => nb().palette(error_p()).background(move |_| Some(sp.error_container())).contrast_curve(phone_curve(4.5, 7.0)).build(),
            // ---- fixed ----
            "primary_fixed" => sp.fixed_25(name, primary_p(), |sp| sp.primary_container()),
            "primary_fixed_dim" => sp.fixed_dim_25(name, primary_p(), |sp| sp.primary_fixed(), |sp| sp.primary_fixed_dim()),
            "on_primary_fixed" => nb().palette(primary_p()).background(move |_| Some(sp.primary_fixed_dim())).contrast_curve(fixed_curve(7.0)).build(),
            "on_primary_fixed_variant" => nb().palette(primary_p()).background(move |_| Some(sp.primary_fixed_dim())).contrast_curve(fixed_curve(4.5)).build(),
            "secondary_fixed" => sp.fixed_25(name, secondary_p(), |sp| sp.secondary_container()),
            "secondary_fixed_dim" => sp.fixed_dim_25(name, secondary_p(), |sp| sp.secondary_fixed(), |sp| sp.secondary_fixed_dim()),
            "on_secondary_fixed" => nb().palette(secondary_p()).background(move |_| Some(sp.secondary_fixed_dim())).contrast_curve(fixed_curve(7.0)).build(),
            "on_secondary_fixed_variant" => nb().palette(secondary_p()).background(move |_| Some(sp.secondary_fixed_dim())).contrast_curve(fixed_curve(4.5)).build(),
            "tertiary_fixed" => sp.fixed_25(name, tertiary_p(), |sp| sp.tertiary_container()),
            "tertiary_fixed_dim" => sp.fixed_dim_25(name, tertiary_p(), |sp| sp.tertiary_fixed(), |sp| sp.tertiary_fixed_dim()),
            "on_tertiary_fixed" => nb().palette(tertiary_p()).background(move |_| Some(sp.tertiary_fixed_dim())).contrast_curve(fixed_curve(7.0)).build(),
            "on_tertiary_fixed_variant" => nb().palette(tertiary_p()).background(move |_| Some(sp.tertiary_fixed_dim())).contrast_curve(fixed_curve(4.5)).build(),
            // ---- Android-only roles, remapped ----
            "control_activated" => to_builder(&sp.primary_container()).name("control_activated").build(),
            "control_normal" => to_builder(&sp.on_surface_variant()).name("control_normal").build(),
            "text_primary_inverse" => to_builder(&sp.pick("inverse_on_surface")).name("text_primary_inverse").build(),
            _ => return None,
        };
        Some(to_builder(&sp.role_21(name)).extend_spec_version(Spec::Spec2025, &c2025).build())
    }

    /// primaryFixed and its kin: the container's tone in a light scheme at standard contrast.
    fn fixed_25(&self, name: &str, pal: crate::Func<PalettePtr>, container: fn(&ColorSpec) -> ColorPtr) -> ColorPtr {
        let sp = *self;
        Builder::new()
            .name(name)
            .palette(pal)
            .tone(move |s| {
                let temp_s = DynamicScheme::from(s, false, 0.0);
                container(&sp).get_tone(&temp_s)
            })
            .is_background(true)
            .background(sp.phone_surface_or_null())
            .contrast_curve(container_curve())
            .build()
    }

    /// primaryFixedDim and its kin: 5 darker than the fixed one, exactly.
    fn fixed_dim_25(&self, name: &str, pal: crate::Func<PalettePtr>, fixed: fn(&ColorSpec) -> ColorPtr, dim: fn(&ColorSpec) -> ColorPtr) -> ColorPtr {
        let sp = *self;
        Builder::new()
            .name(name)
            .palette(pal)
            .tone(move |s| fixed(&sp).get_tone(s))
            .is_background(true)
            .tone_delta_pair(move |_| Some(ToneDeltaPair::with_constraint(dim(&sp), fixed(&sp), 5.0, TonePolarity::Darker, DeltaConstraint::Exact)))
            .build()
    }

    pub(crate) fn primary_dim_25(&self) -> ColorPtr {
        let sp = *self;
        Builder::new()
            .name("primary_dim")
            .palette(primary_p())
            .tone(|s| match s.variant {
                Variant::Neutral => 85.0,
                Variant::TonalSpot => t_max_in(&s.primary_palette, 0.0, 90.0),
                _ => t_max(&s.primary_palette),
            })
            .is_background(true)
            .background(move |_| Some(sp.surface_container_high()))
            .contrast_curve(fixed_curve(4.5))
            .tone_delta_pair(move |_| Some(ToneDeltaPair::with_constraint(sp.primary_dim_25(), sp.primary(), 5.0, TonePolarity::Darker, DeltaConstraint::Farther)))
            .build()
    }

    pub(crate) fn secondary_dim_25(&self) -> ColorPtr {
        let sp = *self;
        Builder::new()
            .name("secondary_dim")
            .palette(secondary_p())
            .tone(|s| if s.variant == Variant::Neutral { 85.0 } else { t_max_in(&s.secondary_palette, 0.0, 90.0) })
            .is_background(true)
            .background(move |_| Some(sp.surface_container_high()))
            .contrast_curve(fixed_curve(4.5))
            .tone_delta_pair(move |_| Some(ToneDeltaPair::with_constraint(sp.secondary_dim_25(), sp.secondary(), 5.0, TonePolarity::Darker, DeltaConstraint::Farther)))
            .build()
    }

    pub(crate) fn tertiary_dim_25(&self) -> ColorPtr {
        let sp = *self;
        Builder::new()
            .name("tertiary_dim")
            .palette(tertiary_p())
            .tone(|s| if s.variant == Variant::TonalSpot { t_max_in(&s.tertiary_palette, 0.0, 90.0) } else { t_max(&s.tertiary_palette) })
            .is_background(true)
            .background(move |_| Some(sp.surface_container_high()))
            .contrast_curve(fixed_curve(4.5))
            .tone_delta_pair(move |_| Some(ToneDeltaPair::with_constraint(sp.tertiary_dim_25(), sp.tertiary(), 5.0, TonePolarity::Darker, DeltaConstraint::Farther)))
            .build()
    }

    pub(crate) fn error_dim_25(&self) -> ColorPtr {
        let sp = *self;
        Builder::new()
            .name("error_dim")
            .palette(error_p())
            .tone(|s| t_min_c(&s.error_palette, 0.0, 100.0))
            .is_background(true)
            .background(move |_| Some(sp.surface_container_high()))
            .contrast_curve(fixed_curve(4.5))
            .tone_delta_pair(move |_| Some(ToneDeltaPair::with_constraint(sp.error_dim_25(), sp.error(), 5.0, TonePolarity::Darker, DeltaConstraint::Farther)))
            .build()
    }

    pub(crate) fn get_hct_25(&self, scheme: &DynamicScheme, color: &DynamicColor) -> Hct {
        // This is crucial for aesthetics: we aren't simply the taking the standard color
        // from the palette, we're taking the color at the tone that was computed for it.
        let palette = color.palette_of(scheme);
        let tone = self.get_tone(scheme, color);
        let chroma_multiplier = color.chroma_multiplier.as_ref().map_or(1.0, |f| f(scheme));
        if chroma_multiplier == 1.0 {
            return palette.get_hct(tone);
        }
        let chroma = palette.chroma() * chroma_multiplier;
        if tone == 99.0 && is_yellow(palette.hue()) {
            return TonalPalette::from_hue_and_chroma(palette.hue(), chroma).get_hct(tone);
        }
        Hct::new(palette.hue(), chroma, tone)
    }

    pub(crate) fn get_tone_25(&self, scheme: &DynamicScheme, color: &DynamicColor) -> f64 {
        let tone_delta_pair = color.tone_delta_pair.as_ref().and_then(|f| f(scheme));

        // Case 0: tone delta constraint.
        if let Some(tdp) = tone_delta_pair {
            let (role_a, role_b, polarity, constraint) = (&tdp.role_a, &tdp.role_b, tdp.polarity, tdp.constraint);
            let absolute_delta = if polarity == TonePolarity::Darker || (polarity == TonePolarity::RelativeLighter && scheme.is_dark) || (polarity == TonePolarity::RelativeDarker && !scheme.is_dark) { -tdp.delta } else { tdp.delta };
            let am_role_a = color.name == role_a.name;
            let (self_role, reference_role) = if am_role_a { (role_a, role_b) } else { (role_b, role_a) };
            let mut self_tone = self_role.tone_fn(scheme);
            let reference_tone = reference_role.get_tone(scheme);
            let relative_delta = absolute_delta * if am_role_a { 1.0 } else { -1.0 };
            match constraint {
                DeltaConstraint::Exact => self_tone = clamp_double(0.0, 100.0, reference_tone + relative_delta),
                DeltaConstraint::Nearer => {
                    self_tone = if relative_delta > 0.0 {
                        clamp_double(0.0, 100.0, clamp_double(reference_tone, reference_tone + relative_delta, self_tone))
                    } else {
                        clamp_double(0.0, 100.0, clamp_double(reference_tone + relative_delta, reference_tone, self_tone))
                    };
                }
                DeltaConstraint::Farther => {
                    self_tone = if relative_delta > 0.0 { clamp_double(reference_tone + relative_delta, 100.0, self_tone) } else { clamp_double(0.0, reference_tone + relative_delta, self_tone) };
                }
            }
            if let (Some(bgf), Some(ccf)) = (&color.background, &color.contrast_curve)
                && let (Some(background), Some(contrast_curve)) = (bgf(scheme), ccf(scheme))
            {
                let bg_tone = background.get_tone(scheme);
                let self_contrast = contrast_curve.get(scheme.contrast_level);
                self_tone = if mcu::ratio_of_tones(bg_tone, self_tone) >= self_contrast && scheme.contrast_level >= 0.0 { self_tone } else { DynamicColor::foreground_tone(bg_tone, self_contrast) };
            }
            // This can avoid the awkward tones for background colors including the access
            // fixed colors. Accent fixed dim colors should not be adjusted.
            if color.is_background && !ends_with(&color.name, "_fixed_dim") {
                self_tone = if self_tone >= 57.0 { clamp_double(65.0, 100.0, self_tone) } else { clamp_double(0.0, 49.0, self_tone) };
            }
            return self_tone;
        }

        // Case 1: No tone delta pair; just solve for itself.
        let mut answer = color.tone_fn(scheme);
        let bg_color = color.background.as_ref().and_then(|f| f(scheme));
        let curve_now = color.contrast_curve.as_ref().and_then(|f| f(scheme));
        let (Some(bg_color), Some(curve_now)) = (bg_color, curve_now) else {
            return answer; // No adjustment for colors with no background.
        };
        let bg_tone = bg_color.get_tone(scheme);
        let desired_ratio = curve_now.get(scheme.contrast_level);
        // Recalculate the tone from desired contrast ratio if the current contrast ratio is
        // not enough or desired contrast level is decreasing (<0).
        answer = if mcu::ratio_of_tones(bg_tone, answer) >= desired_ratio && scheme.contrast_level >= 0.0 { answer } else { DynamicColor::foreground_tone(bg_tone, desired_ratio) };
        if color.is_background && !ends_with(&color.name, "_fixed_dim") {
            answer = if answer >= 57.0 { clamp_double(65.0, 100.0, answer) } else { clamp_double(0.0, 49.0, answer) };
        }
        let Some(second) = color.second_background.as_ref().and_then(|f| f(scheme)) else { return answer };

        // Case 2: Adjust for dual backgrounds.
        let (bg_tone1, bg_tone2) = (bg_color.get_tone(scheme), second.get_tone(scheme));
        let (upper, lower) = (bg_tone1.max(bg_tone2), bg_tone1.min(bg_tone2));
        if mcu::ratio_of_tones(upper, answer) >= desired_ratio && mcu::ratio_of_tones(lower, answer) >= desired_ratio {
            return answer;
        }
        let light_option = mcu::lighter(upper, desired_ratio);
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
            return if light_option < 0.0 { 100.0 } else { light_option };
        }
        if availables.len() == 1 {
            return availables[0];
        }
        if dark_option < 0.0 { 0.0 } else { dark_option }
    }

    // ---- scheme palettes (None: 2021's) ----

    pub(crate) fn get_primary_palette_25(&self, variant: Variant, src: &Hct, dark: bool, p: Platform, _contrast: f64) -> Option<PalettePtr> {
        let phone = p == Platform::Phone;
        let f = TonalPalette::from_hue_and_chroma;
        Some(match variant {
            Variant::Neutral => f(src.hue(), if phone { if is_blue(src.hue()) { 12.0 } else { 8.0 } } else if is_blue(src.hue()) { 16.0 } else { 12.0 }),
            Variant::TonalSpot => f(src.hue(), if phone && dark { 26.0 } else { 32.0 }),
            Variant::Expressive => f(src.hue(), if phone { if dark { 36.0 } else { 48.0 } } else { 40.0 }),
            Variant::Vibrant => f(src.hue(), if phone { 74.0 } else { 56.0 }),
            _ => return None,
        })
    }

    pub(crate) fn get_secondary_palette_25(&self, variant: Variant, src: &Hct, dark: bool, p: Platform, _contrast: f64) -> Option<PalettePtr> {
        let phone = p == Platform::Phone;
        let f = TonalPalette::from_hue_and_chroma;
        Some(match variant {
            Variant::Neutral => f(src.hue(), if phone { if is_blue(src.hue()) { 6.0 } else { 4.0 } } else if is_blue(src.hue()) { 10.0 } else { 6.0 }),
            Variant::TonalSpot => f(src.hue(), 16.0),
            Variant::Expressive => f(DynamicScheme::get_rotated_hue(src, &[0.0, 105.0, 140.0, 204.0, 253.0, 278.0, 300.0, 333.0, 360.0], &[-160.0, 155.0, -100.0, 96.0, -96.0, -156.0, -165.0, -160.0]), if phone { if dark { 16.0 } else { 24.0 } } else { 24.0 }),
            Variant::Vibrant => f(DynamicScheme::get_rotated_hue(src, &[0.0, 38.0, 105.0, 140.0, 333.0, 360.0], &[-14.0, 10.0, -14.0, 10.0, -14.0]), if phone { 56.0 } else { 36.0 }),
            _ => return None,
        })
    }

    pub(crate) fn get_tertiary_palette_25(&self, variant: Variant, src: &Hct, _dark: bool, p: Platform, _contrast: f64) -> Option<PalettePtr> {
        let phone = p == Platform::Phone;
        let f = TonalPalette::from_hue_and_chroma;
        Some(match variant {
            Variant::Neutral => f(DynamicScheme::get_rotated_hue(src, &[0.0, 38.0, 105.0, 161.0, 204.0, 278.0, 333.0, 360.0], &[-32.0, 26.0, 10.0, -39.0, 24.0, -15.0, -32.0]), if phone { 20.0 } else { 36.0 }),
            Variant::TonalSpot => f(DynamicScheme::get_rotated_hue(src, &[0.0, 20.0, 71.0, 161.0, 333.0, 360.0], &[-40.0, 48.0, -32.0, 40.0, -32.0]), if phone { 28.0 } else { 32.0 }),
            Variant::Expressive => f(DynamicScheme::get_rotated_hue(src, &[0.0, 105.0, 140.0, 204.0, 253.0, 278.0, 300.0, 333.0, 360.0], &[-165.0, 160.0, -105.0, 101.0, -101.0, -160.0, -170.0, -165.0]), 48.0),
            Variant::Vibrant => f(DynamicScheme::get_rotated_hue(src, &[0.0, 38.0, 71.0, 105.0, 140.0, 161.0, 253.0, 333.0, 360.0], &[-72.0, 35.0, 24.0, -24.0, 62.0, 50.0, 62.0, -72.0]), 56.0),
            _ => return None,
        })
    }

    pub(crate) fn get_neutral_palette_25(&self, variant: Variant, src: &Hct, dark: bool, p: Platform, _contrast: f64) -> Option<PalettePtr> {
        let phone = p == Platform::Phone;
        let f = TonalPalette::from_hue_and_chroma;
        Some(match variant {
            Variant::Neutral => f(src.hue(), if phone { 1.4 } else { 6.0 }),
            Variant::TonalSpot => f(src.hue(), if phone { 5.0 } else { 10.0 }),
            Variant::Expressive => f(get_expressive_neutral_hue(src), get_expressive_neutral_chroma(src, dark, p)),
            Variant::Vibrant => f(get_vibrant_neutral_hue(src), get_vibrant_neutral_chroma(src, p)),
            _ => return None,
        })
    }

    pub(crate) fn get_neutral_variant_palette_25(&self, variant: Variant, src: &Hct, dark: bool, p: Platform, _contrast: f64) -> Option<PalettePtr> {
        let phone = p == Platform::Phone;
        let f = TonalPalette::from_hue_and_chroma;
        Some(match variant {
            Variant::Neutral => f(src.hue(), (if phone { 1.4 } else { 6.0 }) * 2.2),
            Variant::TonalSpot => f(src.hue(), (if phone { 5.0 } else { 10.0 }) * 1.7),
            Variant::Expressive => {
                let hue = get_expressive_neutral_hue(src);
                let chroma = get_expressive_neutral_chroma(src, dark, p);
                f(hue, chroma * if (105.0..125.0).contains(&hue) { 1.6 } else { 2.3 })
            }
            Variant::Vibrant => f(get_vibrant_neutral_hue(src), get_vibrant_neutral_chroma(src, p) * 1.29),
            _ => return None,
        })
    }

    pub(crate) fn get_error_palette_25(&self, variant: Variant, src: &Hct, _dark: bool, p: Platform, _contrast: f64) -> Option<PalettePtr> {
        let phone = p == Platform::Phone;
        let error_hue = DynamicScheme::get_piecewise_value(src, &[0.0, 3.0, 13.0, 23.0, 33.0, 43.0, 153.0, 273.0, 360.0], &[12.0, 22.0, 32.0, 12.0, 22.0, 32.0, 22.0, 12.0]);
        let f = TonalPalette::from_hue_and_chroma;
        Some(match variant {
            Variant::Neutral => f(error_hue, if phone { 50.0 } else { 40.0 }),
            Variant::TonalSpot => f(error_hue, if phone { 60.0 } else { 48.0 }),
            Variant::Expressive => f(error_hue, if phone { 64.0 } else { 48.0 }),
            Variant::Vibrant => f(error_hue, if phone { 80.0 } else { 60.0 }),
            _ => return None,
        })
    }
}
