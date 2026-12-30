// (a target with no operating system: the standard library is there, with a platform that
// does nothing behind it, and has to be asked for by name)
#![cfg_attr(target_os = "none", feature(restricted_std))]
//! rdil's dynamic colour (D63): DIL's dil/color -- Material 3's colour schemes made from
//! one seed colour, as Android makes one from the wallpaper. A Rust port of DIL's C++
//! translation of Google's Material Color Utilities (the Java library's dynamiccolor and
//! palettes packages, on the HCT core in [`mcu`]): the same variants, the same contrast
//! levels and both colour specs -- 2021's (Android 12's Material You) and 2025's
//! (Material 3 Expressive's).
//!
//! The Material You style (controls/materialyou) is the one user: its Theme reads
//! each role through rdil-ui's `theme_role`, which also knows the colours an Android 12+
//! phone hands over and prefers them.
//!
//! Colours are 0xAARRGGBB here, the library's (and Android's) packing -- not rdil's
//! Color's 0xAABBGGRR. [`to_dil`] and [`from_dil`] convert.

pub mod mcu;
mod spec;
mod spec2025;
mod tables;

use mcu::Hct;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

// ---- roles ------------------------------------------------------------------------------------

macro_rules! roles {
    ($($name:ident),* $(,)?) => {
        /// The colour roles of Material 3's dynamic colour, in MaterialDynamicColors' order
        /// (DIL's DIL_COLOR_ROLES): appending is safe, reordering changes the numbers.
        #[allow(non_camel_case_types)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(i32)]
        pub enum Role { $($name),* }
        const ROLE_NAMES: &[&str] = &[$(stringify!($name)),*];
    };
}

roles!(
    primary_palette_key_color,
    secondary_palette_key_color,
    tertiary_palette_key_color,
    neutral_palette_key_color,
    neutral_variant_palette_key_color,
    error_palette_key_color,
    background,
    on_background,
    surface,
    surface_dim,
    surface_bright,
    surface_container_lowest,
    surface_container_low,
    surface_container,
    surface_container_high,
    surface_container_highest,
    on_surface,
    surface_variant,
    on_surface_variant,
    inverse_surface,
    inverse_on_surface,
    outline,
    outline_variant,
    shadow,
    scrim,
    surface_tint,
    primary,
    primary_dim,
    on_primary,
    primary_container,
    on_primary_container,
    inverse_primary,
    secondary,
    secondary_dim,
    on_secondary,
    secondary_container,
    on_secondary_container,
    tertiary,
    tertiary_dim,
    on_tertiary,
    tertiary_container,
    on_tertiary_container,
    error,
    error_dim,
    on_error,
    error_container,
    on_error_container,
    primary_fixed,
    primary_fixed_dim,
    on_primary_fixed,
    on_primary_fixed_variant,
    secondary_fixed,
    secondary_fixed_dim,
    on_secondary_fixed,
    on_secondary_fixed_variant,
    tertiary_fixed,
    tertiary_fixed_dim,
    on_tertiary_fixed,
    on_tertiary_fixed_variant,
    control_activated,
    control_normal,
    control_highlight,
    text_primary_inverse,
    text_secondary_and_tertiary_inverse,
    text_primary_inverse_disable_only,
    text_secondary_and_tertiary_inverse_disabled,
    text_hint_inverse,
);

pub const ROLE_COUNT: usize = ROLE_NAMES.len();

/// The snake_case name of a role, "primary_container".
pub fn role_name(r: i32) -> &'static str {
    usize::try_from(r).ok().and_then(|i| ROLE_NAMES.get(i)).copied().unwrap_or("")
}

/// ...and back: -1 for a name that is none.
pub fn role_index(name: &str) -> i32 {
    ROLE_NAMES.iter().position(|n| *n == name).map_or(-1, |i| i as i32)
}

/// How far from the seed a scheme wanders: Android's "Wallpaper & style" choices and the
/// library's. The numbers are the Theme's `variant` values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    /// Android's default: calm, the seed's hue at low chroma
    TonalSpot = 0,
    /// almost grey
    Neutral = 1,
    /// the seed's hue at high chroma
    Vibrant = 2,
    /// hues rotated away from the seed
    Expressive = 3,
    /// the seed itself as primary container
    Fidelity = 4,
    /// like Fidelity, for colours taken from a picture
    Content = 5,
    /// greys only
    Monochrome = 6,
    /// neutral surfaces, playful accents
    Rainbow = 7,
    /// hues rotated a long way
    FruitSalad = 8,
}

/// Which rules turn palettes into roles. Spec2025 is Material 3 Expressive's (Android 16);
/// it covers TonalSpot, Neutral, Vibrant and Expressive, and any other variant falls back
/// to 2021's, as the library does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spec {
    Spec2021 = 2021,
    Spec2025 = 2025,
}

/// Every role of one scheme, 0xAARRGGBB, indexed by Role.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scheme {
    pub argb: [u32; ROLE_COUNT],
}

impl Default for Scheme {
    fn default() -> Scheme {
        Scheme { argb: [0; ROLE_COUNT] }
    }
}

pub fn to_dil(argb: u32) -> u32 {
    (argb & 0xFF00_FF00) | ((argb >> 16) & 0xFF) | ((argb & 0xFF) << 16)
}

/// The swap is its own inverse.
pub fn from_dil(abgr: u32) -> u32 {
    to_dil(abgr)
}

// ---- small helpers: MathUtils and Hct's hue tests ----------------------------------------------

/// MathUtils.clampDouble(min, max, input), argument order and all.
pub(crate) fn clamp_double(min: f64, max: f64, input: f64) -> f64 {
    if input < min {
        min
    } else if input > max {
        max
    } else {
        input
    }
}

pub(crate) fn lerp(start: f64, stop: f64, amount: f64) -> f64 {
    (1.0 - amount) * start + amount * stop
}

/// Java's Math.round(double) for the non-negative numbers it is used on here.
pub(crate) fn java_round(x: f64) -> i64 {
    (x + 0.5).floor() as i64
}

pub(crate) fn is_blue(hue: f64) -> bool {
    (250.0..270.0).contains(&hue)
}
pub(crate) fn is_yellow(hue: f64) -> bool {
    (105.0..125.0).contains(&hue)
}
pub(crate) fn is_cyan(hue: f64) -> bool {
    (170.0..207.0).contains(&hue)
}

// ---- TonalPalette -----------------------------------------------------------------------------

/// One hue and chroma at every tone.
#[derive(Debug)]
pub(crate) struct TonalPalette {
    hue: f64,
    chroma: f64,
    key_color: Hct,
    cache: RefCell<BTreeMap<i32, u32>>,
}

pub(crate) type PalettePtr = Rc<TonalPalette>;

impl TonalPalette {
    pub(crate) fn from_hct(hct: &Hct) -> PalettePtr {
        Rc::new(TonalPalette { hue: hct.hue(), chroma: hct.chroma(), key_color: *hct, cache: RefCell::default() })
    }

    pub(crate) fn from_hue_and_chroma(hue: f64, chroma: f64) -> PalettePtr {
        let key_color = KeyColor::new(hue, chroma).create();
        Rc::new(TonalPalette { hue, chroma, key_color, cache: RefCell::default() })
    }

    pub(crate) fn tone(&self, t: i32) -> u32 {
        if let Some(&c) = self.cache.borrow().get(&t) {
            return c;
        }
        let color = if t == 99 && is_yellow(self.hue) { average_argb(self.tone(98), self.tone(100)) } else { Hct::new(self.hue, self.chroma, f64::from(t)).to_int() };
        self.cache.borrow_mut().insert(t, color);
        color
    }

    pub(crate) fn get_hct(&self, t: f64) -> Hct {
        if t == 99.0 && is_yellow(self.hue) {
            return Hct::from_argb(self.tone(99));
        }
        Hct::new(self.hue, self.chroma, t)
    }

    pub(crate) fn chroma(&self) -> f64 {
        self.chroma
    }
    pub(crate) fn hue(&self) -> f64 {
        self.hue
    }
    pub(crate) fn key_color(&self) -> &Hct {
        &self.key_color
    }
}

fn average_argb(argb1: u32, argb2: u32) -> u32 {
    let ch = |a: u32, s: u32| ((a >> s) & 0xff) as i32;
    // Math.round(float): floor(x + 0.5f).
    let avg = |s: u32| ((ch(argb1, s) + ch(argb2, s)) as f32 / 2.0 + 0.5).floor() as i32;
    let (red, green, blue) = (avg(16), avg(8), avg(0));
    0xFF00_0000 | ((red & 255) as u32) << 16 | ((green & 255) as u32) << 8 | (blue & 255) as u32
}

/// The key colour: the tone nearest 50 at which the hue can carry the requested chroma,
/// found by a binary search on tone.
struct KeyColor {
    hue: f64,
    requested_chroma: f64,
    chroma_cache: BTreeMap<i32, f64>,
}

impl KeyColor {
    const MAX_CHROMA_VALUE: f64 = 200.0;

    fn new(hue: f64, requested_chroma: f64) -> KeyColor {
        KeyColor { hue, requested_chroma, chroma_cache: BTreeMap::new() }
    }

    fn create(mut self) -> Hct {
        let (pivot_tone, tone_step_size, epsilon) = (50, 1, 0.01);
        let (mut lower_tone, mut upper_tone) = (0, 100);
        while lower_tone < upper_tone {
            let mid_tone = (lower_tone + upper_tone) / 2;
            let is_ascending = self.max_chroma(mid_tone) < self.max_chroma(mid_tone + tone_step_size);
            let sufficient_chroma = self.max_chroma(mid_tone) >= self.requested_chroma - epsilon;
            if sufficient_chroma {
                if (lower_tone - pivot_tone).abs() < (upper_tone - pivot_tone).abs() {
                    upper_tone = mid_tone;
                } else {
                    if lower_tone == mid_tone {
                        return Hct::new(self.hue, self.requested_chroma, f64::from(lower_tone));
                    }
                    lower_tone = mid_tone;
                }
            } else if is_ascending {
                lower_tone = mid_tone + tone_step_size;
            } else {
                upper_tone = mid_tone;
            }
        }
        Hct::new(self.hue, self.requested_chroma, f64::from(lower_tone))
    }

    fn max_chroma(&mut self, tone: i32) -> f64 {
        if let Some(&c) = self.chroma_cache.get(&tone) {
            return c;
        }
        let c = Hct::new(self.hue, Self::MAX_CHROMA_VALUE, f64::from(tone)).chroma();
        self.chroma_cache.insert(tone, c);
        c
    }
}

// ---- DynamicScheme ----------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Platform {
    Phone,
    Watch,
}

/// Java's SpecVersion, by ordinal; only compareTo is used on it.
pub(crate) fn ordinal(s: Spec) -> i32 {
    if s == Spec::Spec2025 { 1 } else { 0 }
}

pub(crate) struct DynamicScheme {
    pub(crate) source_color_hct: Hct,
    pub(crate) variant: Variant,
    pub(crate) is_dark: bool,
    pub(crate) platform: Platform,
    pub(crate) contrast_level: f64,
    pub(crate) spec_version: Spec,
    pub(crate) primary_palette: PalettePtr,
    pub(crate) secondary_palette: PalettePtr,
    pub(crate) tertiary_palette: PalettePtr,
    pub(crate) neutral_palette: PalettePtr,
    pub(crate) neutral_variant_palette: PalettePtr,
    pub(crate) error_palette: PalettePtr,
}

impl DynamicScheme {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(source: Hct, v: Variant, dark: bool, contrast: f64, p: Platform, spec: Spec, primary: PalettePtr, secondary: PalettePtr, tertiary: PalettePtr, neutral: PalettePtr, neutral_variant: PalettePtr, error: Option<PalettePtr>) -> DynamicScheme {
        DynamicScheme {
            source_color_hct: source,
            variant: v,
            is_dark: dark,
            platform: p,
            contrast_level: contrast,
            spec_version: Self::maybe_fallback_spec_version(spec, v),
            primary_palette: primary,
            secondary_palette: secondary,
            tertiary_palette: tertiary,
            neutral_palette: neutral,
            neutral_variant_palette: neutral_variant,
            error_palette: error.unwrap_or_else(|| TonalPalette::from_hue_and_chroma(25.0, 84.0)),
        }
    }

    /// DynamicScheme.from(other, isDark, contrastLevel): the same palettes and rules in
    /// another mode.
    pub(crate) fn from(o: &DynamicScheme, dark: bool, contrast: f64) -> DynamicScheme {
        DynamicScheme::new(o.source_color_hct, o.variant, dark, contrast, o.platform, o.spec_version, o.primary_palette.clone(), o.secondary_palette.clone(), o.tertiary_palette.clone(), o.neutral_palette.clone(), o.neutral_variant_palette.clone(), Some(o.error_palette.clone()))
    }

    pub(crate) fn maybe_fallback_spec_version(spec_version: Spec, variant: Variant) -> Spec {
        if matches!(variant, Variant::Expressive | Variant::Vibrant | Variant::TonalSpot | Variant::Neutral) { spec_version } else { Spec::Spec2021 }
    }

    pub(crate) fn get_piecewise_value(source: &Hct, hue_breakpoints: &[f64], hues: &[f64]) -> f64 {
        let size = (hue_breakpoints.len().saturating_sub(1)).min(hues.len());
        let source_hue = source.hue();
        for i in 0..size {
            if source_hue >= hue_breakpoints[i] && source_hue < hue_breakpoints[i + 1] {
                return mcu::sanitize_degrees_double(hues[i]);
            }
        }
        source_hue
    }

    pub(crate) fn get_rotated_hue(source: &Hct, hue_breakpoints: &[f64], rotations: &[f64]) -> f64 {
        let mut rotation = Self::get_piecewise_value(source, hue_breakpoints, rotations);
        if hue_breakpoints.len().saturating_sub(1).min(rotations.len()) == 0 {
            rotation = 0.0;
        }
        mcu::sanitize_degrees_double(source.hue() + rotation)
    }
}

// ---- ContrastCurve, TonePolarity, ToneDeltaPair -------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ContrastCurve {
    pub(crate) low: f64,
    pub(crate) normal: f64,
    pub(crate) medium: f64,
    pub(crate) high: f64,
}

impl ContrastCurve {
    pub(crate) const fn new(low: f64, normal: f64, medium: f64, high: f64) -> ContrastCurve {
        ContrastCurve { low, normal, medium, high }
    }

    pub(crate) fn get(&self, contrast_level: f64) -> f64 {
        if contrast_level <= -1.0 {
            self.low
        } else if contrast_level < 0.0 {
            lerp(self.low, self.normal, (contrast_level - -1.0) / 1.0)
        } else if contrast_level < 0.5 {
            lerp(self.normal, self.medium, (contrast_level - 0.0) / 0.5)
        } else if contrast_level < 1.0 {
            lerp(self.medium, self.high, (contrast_level - 0.5) / 0.5)
        } else {
            self.high
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)] // the library's whole set; these specs use some
pub(crate) enum TonePolarity {
    Darker,
    Lighter,
    RelativeDarker,
    RelativeLighter,
    Nearer,
    Farther,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)] // the library's whole set; these specs use some
pub(crate) enum DeltaConstraint {
    Exact,
    Nearer,
    Farther,
}

#[derive(Clone)]
pub(crate) struct ToneDeltaPair {
    pub(crate) role_a: ColorPtr,
    pub(crate) role_b: ColorPtr,
    pub(crate) delta: f64,
    pub(crate) polarity: TonePolarity,
    pub(crate) stay_together: bool,
    pub(crate) constraint: DeltaConstraint,
}

impl ToneDeltaPair {
    /// ToneDeltaPair(a, b, delta, polarity, stayTogether)
    pub(crate) fn new(a: ColorPtr, b: ColorPtr, delta: f64, polarity: TonePolarity, stay_together: bool) -> ToneDeltaPair {
        ToneDeltaPair { role_a: a, role_b: b, delta, polarity, stay_together, constraint: DeltaConstraint::Exact }
    }

    /// ToneDeltaPair(a, b, delta, polarity, constraint)
    pub(crate) fn with_constraint(a: ColorPtr, b: ColorPtr, delta: f64, polarity: TonePolarity, constraint: DeltaConstraint) -> ToneDeltaPair {
        ToneDeltaPair { role_a: a, role_b: b, delta, polarity, stay_together: true, constraint }
    }
}

// ---- DynamicColor -----------------------------------------------------------------------------

pub(crate) type Func<T> = Rc<dyn Fn(&DynamicScheme) -> T>;
pub(crate) type ColorPtr = Rc<DynamicColor>;

pub(crate) struct DynamicColor {
    pub(crate) name: String,
    pub(crate) palette: Option<Func<PalettePtr>>,
    pub(crate) tone: Option<Func<f64>>,
    pub(crate) is_background: bool,
    /// None: null, as the library's are
    pub(crate) chroma_multiplier: Option<Func<f64>>,
    pub(crate) background: Option<Func<Option<ColorPtr>>>,
    pub(crate) second_background: Option<Func<Option<ColorPtr>>>,
    pub(crate) contrast_curve: Option<Func<Option<ContrastCurve>>>,
    pub(crate) tone_delta_pair: Option<Func<Option<ToneDeltaPair>>>,
    pub(crate) opacity: Option<Func<Option<f64>>>,
}

impl Clone for DynamicColor {
    fn clone(&self) -> DynamicColor {
        DynamicColor {
            name: self.name.clone(),
            palette: self.palette.clone(),
            tone: self.tone.clone(),
            is_background: self.is_background,
            chroma_multiplier: self.chroma_multiplier.clone(),
            background: self.background.clone(),
            second_background: self.second_background.clone(),
            contrast_curve: self.contrast_curve.clone(),
            tone_delta_pair: self.tone_delta_pair.clone(),
            opacity: self.opacity.clone(),
        }
    }
}

impl DynamicColor {
    /// Its palette, for this scheme.
    pub(crate) fn palette_of(&self, s: &DynamicScheme) -> PalettePtr {
        (self.palette.as_ref().expect("a palette"))(s)
    }

    /// Its own tone function's answer (the library's `tone.apply(s)`), not the one
    /// contrast and delta pairs settle on ([`DynamicColor::get_tone`]).
    pub(crate) fn tone_fn(&self, s: &DynamicScheme) -> f64 {
        self.tone.as_ref().map_or(0.0, |f| f(s))
    }

    pub(crate) fn get_argb(&self, scheme: &DynamicScheme) -> u32 {
        let argb = self.get_hct(scheme).to_int();
        let Some(o) = self.opacity.as_ref().and_then(|f| f(scheme)) else { return argb };
        let alpha = java_round(o * 255.0).clamp(0, 255) as u32;
        (argb & 0x00ff_ffff) | (alpha << 24)
    }

    pub(crate) fn get_hct(&self, scheme: &DynamicScheme) -> Hct {
        spec::color_spec(scheme.spec_version).get_hct(scheme, self)
    }

    pub(crate) fn get_tone(&self, scheme: &DynamicScheme) -> f64 {
        spec::color_spec(scheme.spec_version).get_tone(scheme, self)
    }

    pub(crate) fn foreground_tone(bg_tone: f64, ratio: f64) -> f64 {
        let lighter_tone = mcu::lighter_unsafe(bg_tone, ratio);
        let darker_tone = mcu::darker_unsafe(bg_tone, ratio);
        let lighter_ratio = mcu::ratio_of_tones(lighter_tone, bg_tone);
        let darker_ratio = mcu::ratio_of_tones(darker_tone, bg_tone);
        if Self::tone_prefers_light_foreground(bg_tone) {
            let negligible_difference = (lighter_ratio - darker_ratio).abs() < 0.1 && lighter_ratio < ratio && darker_ratio < ratio;
            if lighter_ratio >= ratio || lighter_ratio >= darker_ratio || negligible_difference {
                return lighter_tone;
            }
            return darker_tone;
        }
        if darker_ratio >= ratio || darker_ratio >= lighter_ratio { darker_tone } else { lighter_tone }
    }

    pub(crate) fn tone_prefers_light_foreground(tone: f64) -> bool {
        java_round(tone) < 60
    }

    #[allow(dead_code)] // the library's, unused by these specs
    pub(crate) fn tone_allows_light_foreground(tone: f64) -> bool {
        java_round(tone) <= 49
    }

    fn initial_tone_from_background(background: &Option<Func<Option<ColorPtr>>>) -> Func<f64> {
        match background.clone() {
            None => Rc::new(|_| 50.0),
            Some(bgf) => Rc::new(move |s| bgf(s).map_or(50.0, |bg| bg.get_tone(s))),
        }
    }
}

/// DynamicColor.Builder.
#[derive(Clone)]
pub(crate) struct Builder {
    c: DynamicColor,
}

impl Builder {
    pub(crate) fn new() -> Builder {
        Builder { c: DynamicColor { name: String::new(), palette: None, tone: None, is_background: false, chroma_multiplier: None, background: None, second_background: None, contrast_curve: None, tone_delta_pair: None, opacity: None } }
    }

    pub(crate) fn from(c: &DynamicColor) -> Builder {
        Builder { c: c.clone() }
    }

    pub(crate) fn name(mut self, n: &str) -> Builder {
        self.c.name = n.to_string();
        self
    }
    pub(crate) fn palette(mut self, f: Func<PalettePtr>) -> Builder {
        self.c.palette = Some(f);
        self
    }
    pub(crate) fn tone(mut self, f: impl Fn(&DynamicScheme) -> f64 + 'static) -> Builder {
        self.c.tone = Some(Rc::new(f));
        self
    }
    pub(crate) fn is_background(mut self, b: bool) -> Builder {
        self.c.is_background = b;
        self
    }
    pub(crate) fn chroma_multiplier(mut self, f: impl Fn(&DynamicScheme) -> f64 + 'static) -> Builder {
        self.c.chroma_multiplier = Some(Rc::new(f));
        self
    }
    pub(crate) fn background(mut self, f: impl Fn(&DynamicScheme) -> Option<ColorPtr> + 'static) -> Builder {
        self.c.background = Some(Rc::new(f));
        self
    }
    pub(crate) fn second_background(mut self, f: impl Fn(&DynamicScheme) -> Option<ColorPtr> + 'static) -> Builder {
        self.c.second_background = Some(Rc::new(f));
        self
    }
    pub(crate) fn contrast_curve(mut self, f: impl Fn(&DynamicScheme) -> Option<ContrastCurve> + 'static) -> Builder {
        self.c.contrast_curve = Some(Rc::new(f));
        self
    }
    pub(crate) fn tone_delta_pair(mut self, f: impl Fn(&DynamicScheme) -> Option<ToneDeltaPair> + 'static) -> Builder {
        self.c.tone_delta_pair = Some(Rc::new(f));
        self
    }
    pub(crate) fn opacity(mut self, f: impl Fn(&DynamicScheme) -> Option<f64> + 'static) -> Builder {
        self.c.opacity = Some(Rc::new(f));
        self
    }

    /// A colour that is this one before `spec_version` and `ext` from it on.
    pub(crate) fn extend_spec_version(&self, spec_version: Spec, ext: &ColorPtr) -> Builder {
        let (base, ext, v) = (Rc::new(self.c.clone()), ext.clone(), ordinal(spec_version));
        let pick = move |s: &DynamicScheme| ordinal(s.spec_version) >= v;
        let mut b = Builder::new().name(&base.name).is_background(base.is_background);
        {
            let (base, ext) = (base.clone(), ext.clone());
            b.c.palette = Some(Rc::new(move |s| (if pick(s) { &ext.palette } else { &base.palette }).as_ref().map(|f| f(s)).expect("a palette")));
        }
        {
            let (base, ext) = (base.clone(), ext.clone());
            b.c.tone = Some(Rc::new(move |s| (if pick(s) { &ext.tone } else { &base.tone }).as_ref().map_or(0.0, |f| f(s))));
        }
        {
            let (base, ext) = (base.clone(), ext.clone());
            b.c.chroma_multiplier = Some(Rc::new(move |s| (if pick(s) { &ext.chroma_multiplier } else { &base.chroma_multiplier }).as_ref().map_or(1.0, |f| f(s))));
        }
        {
            let (base, ext) = (base.clone(), ext.clone());
            b.c.background = Some(Rc::new(move |s| (if pick(s) { &ext.background } else { &base.background }).as_ref().and_then(|f| f(s))));
        }
        {
            let (base, ext) = (base.clone(), ext.clone());
            b.c.second_background = Some(Rc::new(move |s| (if pick(s) { &ext.second_background } else { &base.second_background }).as_ref().and_then(|f| f(s))));
        }
        {
            let (base, ext) = (base.clone(), ext.clone());
            b.c.contrast_curve = Some(Rc::new(move |s| (if pick(s) { &ext.contrast_curve } else { &base.contrast_curve }).as_ref().and_then(|f| f(s))));
        }
        {
            let (base, ext) = (base.clone(), ext.clone());
            b.c.tone_delta_pair = Some(Rc::new(move |s| (if pick(s) { &ext.tone_delta_pair } else { &base.tone_delta_pair }).as_ref().and_then(|f| f(s))));
        }
        b.c.opacity = Some(Rc::new(move |s| (if pick(s) { &ext.opacity } else { &base.opacity }).as_ref().and_then(|f| f(s))));
        b
    }

    pub(crate) fn build(self) -> ColorPtr {
        let mut out = self.c;
        if out.tone.is_none() {
            out.tone = Some(DynamicColor::initial_tone_from_background(&out.background));
        }
        Rc::new(out)
    }
}

pub(crate) fn to_builder(c: &ColorPtr) -> Builder {
    Builder::from(c)
}

/// A contrast curve that does not depend on the scheme (the `curve(...)` shorthand).
pub(crate) fn curve(low: f64, normal: f64, medium: f64, high: f64) -> impl Fn(&DynamicScheme) -> Option<ContrastCurve> + 'static {
    let cc = ContrastCurve::new(low, normal, medium, high);
    move |_| Some(cc)
}

// ---- the public side --------------------------------------------------------------------------

fn roles_of(scheme: &DynamicScheme) -> Scheme {
    // MaterialDynamicColors' colorSpec
    let colors = spec::color_spec(Spec::Spec2025);
    let mut out = Scheme::default();
    for (i, slot) in out.argb.iter_mut().enumerate() {
        *slot = colors.role(i).map_or(0, |c| c.get_argb(scheme));
    }
    out
}

fn clamp_contrast(c: f64) -> f64 {
    if !(c >= -1.0) {
        // NaN too
        return if c.is_nan() { 0.0 } else { -1.0 };
    }
    if c > 1.0 { 1.0 } else { c }
}

fn clamp_variant(v: i32) -> Variant {
    match v {
        1 => Variant::Neutral,
        2 => Variant::Vibrant,
        3 => Variant::Expressive,
        4 => Variant::Fidelity,
        5 => Variant::Content,
        6 => Variant::Monochrome,
        7 => Variant::Rainbow,
        8 => Variant::FruitSalad,
        _ => Variant::TonalSpot,
    }
}

fn to_spec(s: i32) -> Spec {
    if s >= 2025 { Spec::Spec2025 } else { Spec::Spec2021 }
}

/// The Scheme* constructors: the palettes from the requested spec, the rules from the one
/// it falls back to.
fn make_dynamic(source: Hct, variant: Variant, dark: bool, contrast: f64, spec: Spec) -> DynamicScheme {
    let cs = spec::color_spec(spec);
    let p = Platform::Phone;
    DynamicScheme::new(
        source,
        variant,
        dark,
        contrast,
        p,
        spec,
        cs.get_primary_palette(variant, &source, dark, p, contrast),
        cs.get_secondary_palette(variant, &source, dark, p, contrast),
        cs.get_tertiary_palette(variant, &source, dark, p, contrast),
        cs.get_neutral_palette(variant, &source, dark, p, contrast),
        cs.get_neutral_variant_palette(variant, &source, dark, p, contrast),
        Some(cs.get_error_palette(variant, &source, dark, p, contrast)),
    )
}

/// The scheme `seed` makes. `contrast` runs from -1 (reduced) through 0 (standard), 0.5
/// (medium) to 1 (high); anything outside is clamped.
pub fn make_scheme(seed_argb: u32, variant: Variant, dark: bool, contrast: f64, spec: Spec) -> Scheme {
    let source = Hct::from_argb(seed_argb | 0xFF00_0000);
    roles_of(&make_dynamic(source, variant, dark, clamp_contrast(contrast), spec))
}

/// A variant by name, as the Material You Theme's `variant` spells it: "tonalSpot",
/// "neutral", ... -- case, underscores, spaces and dashes ignored. Anything else is
/// TonalSpot.
pub fn variant_index(name: &str) -> i32 {
    let key: String = name.chars().filter(|c| !matches!(c, '_' | ' ' | '-')).map(|c| c.to_ascii_lowercase()).collect();
    const NAMES: [&str; 9] = ["tonalspot", "neutral", "vibrant", "expressive", "fidelity", "content", "monochrome", "rainbow", "fruitsalad"];
    NAMES.iter().position(|n| *n == key).map_or(Variant::TonalSpot as i32, |i| i as i32)
}

/// A scheme from an Android 12/13 phone's five system palettes (accent1..3, neutral1..2,
/// each at Android's 13 steps). The palettes' hues and chromas are read back from their
/// middle step and the roles laid on them with `spec`'s rules.
pub fn scheme_from_palettes(palettes: &[[u32; 13]; 5], dark: bool, contrast: f64, spec: Spec) -> Scheme {
    // Step 6 of Android's 13 is "500", tone 50: the tone at which a palette's hue carries
    // the most of its chroma, so the one its hue and chroma are read back from most
    // faithfully.
    let palette_of = |i: usize| {
        let mid = Hct::from_argb(palettes[i][6] | 0xFF00_0000);
        TonalPalette::from_hue_and_chroma(mid.hue(), mid.chroma())
    };
    let source = Hct::from_argb(palettes[0][6] | 0xFF00_0000);
    let s = DynamicScheme::new(source, Variant::TonalSpot, dark, clamp_contrast(contrast), Platform::Phone, spec, palette_of(0), palette_of(1), palette_of(2), palette_of(3), palette_of(4), None);
    roles_of(&s)
}

/// The inputs a Material You Theme reads a role with: what [`theme_scheme`] keys a scheme
/// by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemeKey {
    pub seed: u32,
    pub variant: i32,
    pub contrast: f64,
    pub dark: bool,
    pub spec: i32,
}

/// The scheme a Theme's inputs make (DIL's theme_role without the system's colours, which
/// rdil-ui lays on top): `seed` in rdil's packing (0xAABBGGRR), the roles in the
/// library's.
pub fn theme_scheme(k: &ThemeKey) -> Scheme {
    make_scheme(from_dil(k.seed), clamp_variant(k.variant), k.dark, k.contrast, to_spec(k.spec))
}

/// The scheme an Android phone's palettes and named roles make (theme_role's `system`
/// half): its palettes with the spec's rules, then every role it named itself on top.
pub fn system_scheme(palettes: &[[u32; 13]; 5], named: &[u32; ROLE_COUNT], dark: bool, contrast: f64, spec: i32) -> Scheme {
    let mut made = scheme_from_palettes(palettes, dark, contrast, to_spec(spec));
    for (slot, &n) in made.argb.iter_mut().zip(named.iter()) {
        if n != 0 {
            *slot = n;
        }
    }
    made
}

/// What a cache of schemes keys the contrast by: clamped, so a NaN is one key.
pub fn clamped_contrast(c: f64) -> f64 {
    clamp_contrast(c)
}
