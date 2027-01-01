//! The configuration as a .dil reads it (DIL's dil_android.cpp, "The platform, as a .dil
//! reads it"): density, font scale and dark mode, the displays, Material You's colours,
//! the language list and the 12/24-hour setting, and what of them goes into `Screen.*`.

use crate::activity::{insets, with_activity};
use crate::logi;
use rdil_sys::android::glue::{self, Activity};
use rdil_sys::android::jni::{Env, Obj, Ref, Val};
use rdil_sys::android::ndk;
use rdil_ui::screen::{self, DynamicColors, Info, ROLE_COUNT};
use rdil_ui::{Cx, Rect};
use std::cell::RefCell;
use rdil_core::vecmap::VecMap;
use std::sync::atomic::{AtomicI32, Ordering};

#[derive(Clone, Copy, Debug, PartialEq)]
struct Config {
    density_dpi: i32,
    font_scale: f32,
    dark: bool,
    /// "Remove animations": the animator duration scale at 0
    reduce_motion: bool,
}

/// The frame thread's own.
struct State {
    c: Config,
    /// what else a configuration change moves: the window's size and turn
    sig: i64,
    /// when everything is read again whatever moved, monotonic seconds
    next_full: f64,
    locale: String,
    locales: Vec<String>,
    locale_hook: Option<fn(&mut Cx, &str)>,
    /// android.R.color ids by name: getIdentifier() searches the framework's strings,
    /// several ms for the ~150 colours, and an id does not change. 0 is kept too.
    color_ids: VecMap<String, i32>,
    /// the colours as they were read: dark or not, and the probe's colour
    colors_read: Option<(bool, u32)>,
}

impl Default for State {
    fn default() -> State {
        State { c: Config { density_dpi: 160, font_scale: 1.0, dark: false, reduce_motion: false }, sig: -1, next_full: 0.0, locale: String::new(), locales: Vec::new(), locale_hook: None, color_ids: VecMap::new(), colors_read: None }
    }
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// How far up the soft keyboard reaches from the display's bottom, px: the input method's
/// bridge says it, from the UI thread.
static KEYBOARD: AtomicI32 = AtomicI32::new(0);

pub(crate) fn set_keyboard(px: i32) {
    if KEYBOARD.swap(px.max(0), Ordering::AcqRel) != px.max(0) {
        crate::activity::wake(); // the next frame lays out in what is left
    }
}

pub fn keyboard() -> i32 {
    KEYBOARD.load(Ordering::Acquire)
}

/// density / 160, as the configuration last said.
pub fn scale() -> f32 {
    STATE.with(|s| s.borrow().c.density_dpi) as f32 / 160.0
}

/// The display less the insets, and less the keyboard where it covers more than they do.
/// Edge to edge, the whole display: the screen pads itself by Screen.safe*, and only a
/// keyboard is kept out, since nothing underneath it can be seen or touched.
pub(crate) fn safe_area(cx: &Cx, full: Rect) -> Rect {
    let i = insets();
    if screen::platform::edge_to_edge(cx) {
        let h = full.h - keyboard() as f32;
        return if h > 0.0 { Rect { h, ..full } } else { full };
    }
    let w = full.w - i.left as f32 - i.right as f32;
    let h = full.h - i.top as f32 - i.bottom.max(keyboard()) as f32;
    if w <= 0.0 || h <= 0.0 {
        return full;
    }
    Rect { x: full.x + i.left as f32, y: full.y + i.top as f32, w, h }
}

/// What a .dil reads as `Screen.*`, in dp; nothing is dirtied where nothing moved.
pub(crate) fn push_screen(cx: &mut Cx, display: Rect) {
    let (c, i, s) = (STATE.with(|s| s.borrow().c), insets(), scale());
    screen::set_size(cx, display.w / s, display.h / s);
    screen::set_insets(cx, i.left as f32 / s, i.top as f32 / s, i.right as f32 / s, i.bottom as f32 / s);
    screen::set_keyboard(cx, keyboard() as f32 / s);
    // dots per millimetre from the logical density: Android's densityDpi is a bucket
    // rather than the panel's measured xdpi, which is the number layouts are written
    // against anyway
    screen::set_density(cx, s, c.density_dpi as f32 / 25.4);
    screen::set_font_scale(cx, c.font_scale);
    screen::set_dark(cx, c.dark);
    screen::set_reduce_motion(cx, c.reduce_motion);
}

fn resources(env: Env, a: &Activity) -> Option<Obj> {
    env.obj(&a.object, c"getResources", c"()Landroid/content/res/Resources;", &[])
}

fn configuration(env: Env, ctx: &dyn Ref) -> Option<Obj> {
    let res = env.obj(ctx, c"getResources", c"()Landroid/content/res/Resources;", &[])?;
    env.obj(&res, c"getConfiguration", c"()Landroid/content/res/Configuration;", &[])
}

/// Configuration.getLocales().toLanguageTags() (API 24): "pt-BR", "en-US".
fn read_locales(env: Env, cfg: &Obj) -> Vec<String> {
    let tags = env.obj(cfg, c"getLocales", c"()Landroid/os/LocaleList;", &[]).and_then(|l| env.string(&l, c"toLanguageTags", &[])).unwrap_or_default();
    tags.split(',').filter(|t| !t.is_empty()).map(str::to_string).collect()
}

/// The device's language, "pt_BR" or "de"; empty before there is an activity.
pub fn locale() -> String {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        if s.locale.is_empty() {
            s.locale = glue::activity().map(|a| a.assets.locale()).unwrap_or_default();
        }
        s.locale.clone()
    })
}

/// The person's whole list, most preferred first, as BCP 47 tags.
pub fn locales() -> Vec<String> {
    let known = STATE.with(|s| s.borrow().locales.clone());
    if !known.is_empty() {
        return known;
    }
    let read = crate::activity::with_context(|env, ctx| configuration(env, ctx).map(|c| read_locales(env, &c))).flatten().unwrap_or_default();
    if read.is_empty() {
        let one = locale().replace('_', "-");
        return if one.is_empty() { Vec::new() } else { vec![one] };
    }
    STATE.with(|s| s.borrow_mut().locales.clone_from(&read));
    read
}

/// Called on the frame thread when the system's language changed under a live activity
/// (one whose manifest lists `locale` in its configChanges).
pub fn set_locale_hook(hook: Option<fn(&mut Cx, &str)>) {
    STATE.with(|s| s.borrow_mut().locale_hook = hook);
}

// ---- Material You ------------------------------------------------------------------------------

/// android.R.color.<name>, opaque; 0 where this Android has none.
fn read_color(env: Env, res: &Obj, name: &str) -> Option<u32> {
    let known = STATE.with(|s| s.borrow().color_ids.get(name).copied());
    let id = match known {
        Some(id) => id,
        None => {
            let (n, ty, pkg) = (env.jstring(name)?, env.jstring("color")?, env.jstring("android")?);
            let id = env.int(res, c"getIdentifier", c"(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I", &[Val::L(&n), Val::L(&ty), Val::L(&pkg)])?;
            STATE.with(|s| s.borrow_mut().color_ids.insert(name.to_string(), id));
            id
        }
    };
    if id == 0 {
        return Some(0);
    }
    Some(env.int(res, c"getColor", c"(ILandroid/content/res/Resources$Theme;)I", &[Val::I(id), Val::Null]).map_or(0, |c| c as u32 | 0xFF00_0000))
}

/// The colours the system made from the wallpaper: android.R.color.system_accent1_600 and
/// kin from Android 12, and the roles themselves, system_primary_light and the rest, from
/// Android 14. By name, so one a version lacks reads as 0 rather than as a wrong number.
/// None when they could not be asked.
fn read_dynamic_colors(env: Env, a: &Activity) -> Option<DynamicColors> {
    let mut dc = DynamicColors::default();
    if a.sdk < 31 {
        return Some(dc);
    }
    let res = resources(env, a)?;
    const PALETTES: [&str; 5] = ["accent1", "accent2", "accent3", "neutral1", "neutral2"];
    const STEPS: [i32; 13] = [0, 10, 50, 100, 200, 300, 400, 500, 600, 700, 800, 900, 1000];
    for (p, name) in PALETTES.iter().enumerate() {
        for (s, step) in STEPS.iter().enumerate() {
            dc.palettes[p][s] = read_color(env, &res, &format!("system_{name}_{step}"))?;
        }
    }
    if a.sdk >= 34 {
        for r in 0..ROLE_COUNT {
            // primary_palette_key_color is system_palette_key_color_primary_*
            let name = rdil_ui::dyncolor::role_name(r as i32);
            let role = match name.strip_suffix("_palette_key_color") {
                Some(of) => format!("palette_key_color_{of}"),
                None => name.to_string(),
            };
            dc.light[r] = read_color(env, &res, &format!("system_{role}_light"))?;
            dc.dark[r] = read_color(env, &res, &format!("system_{role}_dark"))?;
            if dc.light[r] == 0 && dc.dark[r] == 0 {
                // the fixed roles are the same in both: system_primary_fixed
                let both = read_color(env, &res, &format!("system_{role}"))?;
                (dc.light[r], dc.dark[r]) = (both, both);
            }
        }
    }
    Some(dc)
}

// ---- the displays ---------------------------------------------------------------------------------

/// DisplayManager.getDisplays(), each a screen in dp of its own density, and which of them
/// the activity is on.
fn read_displays(env: Env, a: &Activity) -> Option<(Vec<Info>, usize)> {
    let what = env.jstring("display")?;
    let dm = env.obj(&a.object, c"getSystemService", c"(Ljava/lang/String;)Ljava/lang/Object;", &[Val::L(&what)])?;
    // Activity.getDisplay() from API 30, else the built-in one
    let id_of = |d: &Obj| env.int(d, c"getDisplayId", c"()I", &[]);
    let on = if a.sdk >= 30 { env.obj(&a.object, c"getDisplay", c"()Landroid/view/Display;", &[]).and_then(|d| id_of(&d)) } else { None }.unwrap_or(0);
    let all = env.obj(&dm, c"getDisplays", c"()[Landroid/view/Display;", &[])?;
    let metrics = env.class(c"android/util/DisplayMetrics")?;
    let (mut list, mut index) = (Vec::new(), 0);
    for i in 0..env.array_len(&all) {
        let Some(d) = env.element(&all, i) else { continue };
        let mut s = Info { name: env.string(&d, c"getName", &[]).unwrap_or_default(), ..Info::default() };
        if let Some(m) = env.new_object(&metrics, c"()V", &[])
            && env.void(&d, c"getRealMetrics", c"(Landroid/util/DisplayMetrics;)V", &[Val::L(&m)])
        {
            let dens = env.get_float(&m, c"density").filter(|d| *d > 0.0).unwrap_or(1.0);
            s.width = env.get_int(&m, c"widthPixels").unwrap_or(0) as f32 / dens;
            s.height = env.get_int(&m, c"heightPixels").unwrap_or(0) as f32 / dens;
            (s.avail_width, s.avail_height) = (s.width, s.height);
            s.device_pixel_ratio = dens;
            s.pixel_density = env.get_float(&m, c"xdpi").unwrap_or(0.0) / 25.4;
        }
        if a.sdk >= 31
            && let Some(info) = env.obj(&d, c"getDeviceProductInfo", c"()Landroid/hardware/display/DeviceProductInfo;", &[])
        {
            s.manufacturer = env.string(&info, c"getManufacturerPnpId", &[]).unwrap_or_default();
            s.model = env.string(&info, c"getName", &[]).unwrap_or_default();
        }
        if id_of(&d) == Some(on) {
            index = list.len();
        }
        list.push(s);
    }
    (!list.is_empty()).then_some((list, index))
}

/// Settings.Global's animator_duration_scale is 0 (a string: "0" or "0.0"). False where it
/// is not set or cannot be read.
fn read_reduce_motion(env: Env, a: &Activity) -> bool {
    let scale = (|| {
        let cr = env.obj(&a.object, c"getContentResolver", c"()Landroid/content/ContentResolver;", &[])?;
        let global = env.class(c"android/provider/Settings$Global")?;
        let key = env.jstring("animator_duration_scale")?;
        let v = env.s_obj(&global, c"getString", c"(Landroid/content/ContentResolver;Ljava/lang/String;)Ljava/lang/String;", &[Val::L(&cr), Val::L(&key)])?;
        env.text(&v).trim().parse::<f32>().ok()
    })();
    scale == Some(0.0)
}

// ---- reading it all ----------------------------------------------------------------------------------

/// What one look at the platform found; applied once the JNI is done.
struct Read {
    full: bool,
    locale: String,
    locales: Vec<String>,
    displays: Option<(Vec<Info>, usize)>,
    colors: Option<DynamicColors>,
    is24: Option<bool>,
}

/// `full` reads everything again; without it the displays, the language list and the
/// 12/24-hour setting -- some sixty JNI calls -- are read only when the configuration
/// moved, or every five seconds: poll() comes here twice a second, and neither a monitor
/// plugged in nor the 24-hour switch is part of the Configuration.
fn look(env: Env, a: &Activity, mut full: bool, want_colors: bool) -> Option<Read> {
    let cfg = configuration(env, &a.object)?;
    let old = STATE.with(|s| s.borrow().c);
    let mut c = old;
    if let Some(v) = env.get_float(&cfg, c"fontScale") {
        c.font_scale = v;
    }
    if let Some(v) = env.get_int(&cfg, c"uiMode") {
        c.dark = v & 0x30 == 0x20; // UI_MODE_NIGHT_MASK, _YES
    }
    if let Some(v) = env.get_int(&cfg, c"densityDpi") {
        c.density_dpi = v;
    }
    let sig = [c"orientation", c"screenWidthDp", c"screenHeightDp"].iter().fold(0i64, |s, f| s.wrapping_mul(31).wrapping_add(env.get_int(&cfg, f).unwrap_or(0) as i64));
    if !(80..=1280).contains(&c.density_dpi) {
        c.density_dpi = old.density_dpi; // nothing believable: keep the last
    }
    if c.font_scale <= 0.0 {
        c.font_scale = 1.0;
    }
    if c != old {
        logi(&format!("configuration: {} dpi, font scale {}, {}", c.density_dpi, rdil_core::text::fixed((c.font_scale) as f64, 2), if c.dark { "dark" } else { "light" }));
    }
    let now = ndk::now_seconds();
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        full = full || c != old || sig != s.sig || now >= s.next_full;
        if full {
            s.sig = sig;
            s.next_full = now + 5.0;
        }
    });
    // Settings > Accessibility > Remove animations (or the developer options' animator
    // scale at "off"): not in the Configuration, so read with the displays.
    if full {
        c.reduce_motion = read_reduce_motion(env, a);
    }
    STATE.with(|s| s.borrow_mut().c = c);

    // Material You's colours, read again only when they may have moved: the first time,
    // dark mode switched, or the wallpaper's (one colour that follows it, through its
    // known id, tells). Reading all of them each time was a dropped frame each time.
    let colors = if want_colors {
        let probed = STATE.with(|s| s.borrow().color_ids.get("system_accent1_500").copied()).unwrap_or(0);
        let probe = if probed == 0 { 0 } else { resources(env, a).and_then(|r| read_color(env, &r, "system_accent1_500")).unwrap_or(0) };
        if STATE.with(|s| s.borrow().colors_read) == Some((c.dark, probe)) {
            None
        } else {
            let dc = read_dynamic_colors(env, a);
            let seen = if probe == 0 { dc.as_ref().map_or(0, |d| d.palettes[0][7]) } else { probe };
            STATE.with(|s| s.borrow_mut().colors_read = Some((c.dark, seen)));
            dc
        }
    } else {
        None
    };

    // android.text.format.DateFormat.is24HourFormat(context): the user's switch, or the
    // locale's habit
    let is24 = if full { env.class(c"android/text/format/DateFormat").and_then(|f| env.s_boolean(&f, c"is24HourFormat", c"(Landroid/content/Context;)Z", &[Val::L(&a.object)])) } else { None };

    Some(Read { full, locale: a.assets.locale(), locales: if full { read_locales(env, &cfg) } else { Vec::new() }, displays: if full { read_displays(env, a) } else { None }, colors, is24 })
}

/// Re-reads the configuration: on a configuration change (`full`), and from poll().
pub(crate) fn refresh(cx: &mut Cx, full: bool) {
    let want = screen::dynamic_colors_wanted(cx);
    let Some(r) = with_activity(|env, a| look(env, a, full, want)).flatten() else { return };

    if let Some((list, index)) = r.displays {
        // every window of the app is on the activity's display
        crate::app::set_display_index(cx, index);
        screen::set_screens(cx, list);
    }
    if let Some(dc) = r.colors {
        let was = screen::dynamic_colors(cx).serial;
        screen::set_dynamic_colors(cx, &dc);
        if screen::dynamic_colors(cx).serial != was {
            logi(&format!("configuration: dynamic colours {:08x}", dc.palettes[0][8]));
        }
    }

    // The language, which with `locale` in the manifest's configChanges changes under a
    // live activity rather than restarting it.
    let hook = STATE.with(|s| {
        let mut s = s.borrow_mut();
        if r.locale.is_empty() || r.locale == s.locale {
            return None;
        }
        logi(&format!("configuration: locale {}", r.locale));
        let first = s.locale.is_empty();
        s.locale.clone_from(&r.locale);
        if first { None } else { s.locale_hook }
    });
    if let Some(h) = hook {
        h(cx, &r.locale);
    }
    // The whole list: a reorder that keeps the first one is a change too, for what follows
    // the system's language.
    if r.full && !r.locales.is_empty() {
        let changed = STATE.with(|s| {
            let mut s = s.borrow_mut();
            let first = s.locales.is_empty();
            let moved = s.locales != r.locales;
            s.locales.clone_from(&r.locales);
            moved && !first
        });
        if changed {
            rdil_text::i18n::system_languages_changed(&r.locales);
        }
    }
    if let Some(on) = r.is24 {
        screen::platform::set_system_24_hour(cx, if on { 1 } else { 0 });
    }
}

/// The system's languages handed to the i18n engine, once, before the app's main (DIL's
/// dil::i18n::host_start()).
pub(crate) fn follow_system_languages() {
    let l = locales();
    rdil_text::i18n::system_languages_changed(&l);
    let now = rdil_text::i18n::current_language();
    rdil_core::log::info("i18n", &format!("system languages {}; language {}", if l.is_empty() { "(none)".to_string() } else { l.join(",") }, if now.is_empty() { "(source)" } else { &now }));
}
