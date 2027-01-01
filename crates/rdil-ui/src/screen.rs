//! DIL's platform facts (dil_screen.h / .cpp): the display, the application's lifecycle
//! state, the clipboard, opening a URL, and what a window asks of the system.
//!
//! The seam between the runtime and a host: the host pushes what it knows (`&mut Cx`), a
//! screen reads it back (`&Cx`). Each group has a version that moves only when a value
//! did, which a component compares once a frame. As the globals are (D31), the facts are
//! the context's, not the process's.
//!
//! The names are DIL's namespaces: `screen::`, `screen::app`, `screen::clipboard`,
//! `screen::url`, `screen::platform`. DIL's function-pointer hooks are two traits the host
//! implements, [`PlatformHost`] and [`ClipboardHost`]; a method it leaves alone does what
//! DIL does with that hook unset.
//!
//! Every length here is **dp**.

use crate::cx::Cx;
use crate::item::ItemId;
use std::borrow::Cow;
use std::cell::{Cell, RefCell};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Orientation {
    #[default]
    Portrait,
    Landscape,
}

/// What a host pushes. The defaults are a plausible phone, so a screen with no host reads
/// sane numbers rather than zeroes it would divide by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    /// the whole display
    pub width: f32,
    pub height: f32,
    pub orientation: Orientation,
    /// Android's `density`, 1.0 at mdpi
    pub device_pixel_ratio: f32,
    /// dots per millimetre, Screen.pixelDensity
    pub pixel_density: f32,
    /// the system's font-size setting; [`font_scale`] has the app's on top
    pub font_scale: f32,
    pub dark: bool,
    /// the system's "reduce motion": Windows' "Animation effects" off, Android's "Remove
    /// animations", reduce motion on macOS, GNOME's enable-animations off
    pub reduce_motion: bool,
    /// 0xAABBGGRR, 0 when the platform has none
    pub accent: u32,
    /// Windows' shades of it: Light3, Light2, Light1, the accent, Dark1..Dark3
    pub accent_palette: [u32; 7],
    pub safe_left: f32,
    pub safe_top: f32,
    pub safe_right: f32,
    pub safe_bottom: f32,
    /// how much of the display's bottom the soft keyboard covers
    pub keyboard_height: f32,
}

impl Default for Metrics {
    fn default() -> Metrics {
        Metrics {
            width: 360.0,
            height: 640.0,
            orientation: Orientation::Portrait,
            device_pixel_ratio: 3.0,
            pixel_density: 11.81,
            font_scale: 1.0,
            dark: false,
            reduce_motion: false,
            accent: 0,
            accent_palette: [0; 7],
            safe_left: 0.0,
            safe_top: 0.0,
            safe_right: 0.0,
            safe_bottom: 0.0,
            keyboard_height: 0.0,
        }
    }
}

/// How many roles dil/color/dil_color_roles.h names.
pub const ROLE_COUNT: usize = 67;

/// Material You's dynamic colours, as the host hands them over. 0xAARRGGBB.
#[derive(Clone, Debug, PartialEq)]
pub struct DynamicColors {
    /// 0 when the platform has none, otherwise moves each time the colours do
    pub serial: u32,
    /// accent1, accent2, accent3, neutral1, neutral2, 13 steps each
    pub palettes: [[u32; 13]; 5],
    /// the roles the system names itself, by Role; 0 where it names none
    pub light: [u32; ROLE_COUNT],
    pub dark: [u32; ROLE_COUNT],
}

impl DynamicColors {
    pub const NONE: DynamicColors = DynamicColors { serial: 0, palettes: [[0; 13]; 5], light: [0; ROLE_COUNT], dark: [0; ROLE_COUNT] };
}

impl Default for DynamicColors {
    fn default() -> DynamicColors {
        DynamicColors::NONE
    }
}

/// One of the screens there are: a screen as a value. Lengths on the virtual desktop.
#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    pub name: String,
    pub manufacturer: String,
    pub model: String,
    pub serial_number: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// its work area: less the taskbar, the menu bar
    pub avail_x: f32,
    pub avail_y: f32,
    pub avail_width: f32,
    pub avail_height: f32,
    pub device_pixel_ratio: f32,
    /// dots per mm
    pub pixel_density: f32,
    /// every screen's work area together; set by [`set_screens`]
    pub desktop_available_width: f32,
    pub desktop_available_height: f32,
}

impl Default for Info {
    fn default() -> Info {
        Info {
            name: String::new(),
            manufacturer: String::new(),
            model: String::new(),
            serial_number: String::new(),
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
            avail_x: 0.0,
            avail_y: 0.0,
            avail_width: 0.0,
            avail_height: 0.0,
            device_pixel_ratio: 1.0,
            pixel_density: 0.0,
            desktop_available_width: 0.0,
            desktop_available_height: 0.0,
        }
    }
}

/// What system the app runs on (`Dil.platform.*`). A string is empty where
/// the system does not say.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SystemInfo {
    pub name: String,
    pub version: String,
    pub product_type: String,
    pub model: String,
    pub manufacturer: String,
    pub arch: String,
    /// Android's SDK_INT; 0 elsewhere
    pub api_level: i32,
    pub host_name: String,
    pub machine_id: String,
}

/// The processor the build was compiled for: what is known before asking.
fn build_arch() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "arm64"
    } else if cfg!(target_arch = "arm") {
        "arm"
    } else if cfg!(target_arch = "x86_64") {
        "x86_64"
    } else if cfg!(target_arch = "x86") {
        "i386"
    } else if cfg!(target_arch = "riscv64") {
        "riscv64"
    } else {
        ""
    }
}

/// Dil.platform.os's name for the system this was built for.
const fn build_os() -> &'static str {
    if cfg!(target_os = "android") {
        "android"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "ios") {
        "ios"
    } else if cfg!(target_os = "macos") {
        "osx"
    } else {
        "linux"
    }
}

fn build_facts(os: &str, arch: &str) -> SystemInfo {
    let (product_type, name) = match os {
        "android" => ("android", "Android"),
        "ios" => ("ios", "iOS"),
        "osx" => ("macos", "macOS"),
        "windows" => ("windows", "Windows"),
        _ => ("unknown", "Linux"),
    };
    SystemInfo { name: name.into(), product_type: product_type.into(), arch: arch.into(), ..SystemInfo::default() }
}

/// What a desktop host reads of the style each frame: the colour behind the window
/// (DIL's host reads `Theme::window()`) and how large a dp is against the system's scale
/// (`Theme::desktopScale`). A style's theme registers where they come from in its module
/// init (D60), as it does the toast's look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowLook {
    /// 0xAABBGGRR
    pub window: u32,
    pub desktop_scale: f32,
}

impl Default for WindowLook {
    fn default() -> WindowLook {
        WindowLook { window: 0xFFFF_FFFF, desktop_scale: 0.8 }
    }
}

pub fn set_window_look_source(cx: &mut Cx, source: fn(&Cx) -> WindowLook) {
    cx.facts.window_look = Some(source);
}

/// How `Theme.dark` is set from outside (a host's debug switch): a style's theme
/// registers it as it does its look.
pub fn set_theme_dark_setter(cx: &mut Cx, f: fn(&mut Cx, bool)) {
    cx.facts.theme_dark = Some(f);
}

/// `Theme.dark = on`, where the app has a theme.
pub fn set_theme_dark(cx: &mut Cx, on: bool) {
    if let Some(f) = cx.facts.theme_dark {
        f(cx, on);
    }
}

/// The look in force: the style's, or white at 0.8 with no style.
pub fn window_look(cx: &Cx) -> WindowLook {
    cx.facts.window_look.map_or_else(WindowLook::default, |f| f(cx))
}

/// What a host does for the runtime. Every method has DIL's behaviour with no hook set.
pub trait PlatformHost {
    fn set_full_screen(&mut self, _on: bool) {}
    fn set_keep_awake(&mut self, _on: bool) {}
    fn set_edge_to_edge(&mut self, _on: bool) {}
    fn set_hide_navigation(&mut self, _on: bool) {}
    fn vibrate(&mut self, _ms: i32) {}
    fn vibrate_pattern(&mut self, _ms: &[i32], _repeat_from: i32) {}
    fn stop_vibration(&mut self) {}
    /// With no permission model every permission reads as granted.
    fn has_permission(&self, _name: &str) -> bool {
        true
    }
    fn request_permissions(&mut self, _names: &[String]) {}
    /// True when the system took it.
    fn open_url(&mut self, _url: &str) -> bool {
        false
    }
    /// The folders of a StandardLocation the host knows better than the environment
    /// does; empty is "no answer".
    fn standard_locations(&self, _kind: i32) -> Vec<String> {
        Vec::new()
    }
    // Notification.*, SystemToast and Work. With no host there are none of these, and each
    // answers as DIL's `none` backends do: nothing happens on the machine.
    /// The id shown, or None when there are no notifications here (it is toasted instead).
    fn notify_show(&mut self, _title: &str, _body: &str, _payload: &str) -> Option<i32> {
        None
    }
    /// 0 when it could not be scheduled.
    fn notify_schedule(&mut self, _title: &str, _body: &str, _at_unix_ms: i64, _payload: &str) -> i32 {
        0
    }
    fn notify_cancel(&mut self, _id: i32) {}
    fn notify_cancel_all(&mut self) {}
    fn notify_request_permission(&mut self) {}
    /// False where there is no system toast (DIL's own is drawn).
    fn system_toast(&mut self, _text: &str, _duration: i32) -> bool {
        false
    }
    fn work_schedule(&mut self, _task: &str, _data: &str, _delay_ms: i64, _period_ms: i64) -> bool {
        false
    }
    fn work_cancel(&mut self, _tag: &str) {}
    /// 0 when it did not start.
    fn download(&mut self, _url: &str, _path: &str, _title: &str, _by_system: bool) -> i32 {
        0
    }
    fn cancel_download(&mut self, _id: i32) {}
    /// Moves the window with this root item to the screen of that index.
    fn move_to_screen(&mut self, _root: Option<ItemId>, _screen: usize) {}
    /// The system's share UI for text and files (paths under the files directory, checked
    /// already): Android's chooser, Windows' share UI (SHARE) or the file shown in Explorer.
    /// False when nothing could be shown (dil_platform.h's share_file / share_files).
    fn share(&mut self, _paths_under_files_dir: &[String], _mime: &str, _text: &str, _title: &str) -> bool {
        false
    }
}

/// A picture on the clipboard, as the platform has it.
#[derive(Clone, Debug, PartialEq)]
pub enum ClipImage {
    /// as a file holds it
    Encoded(Vec<u8>),
    /// 8-bit RGBA
    Rgba { pixels: Vec<u8>, width: i32, height: i32 },
}

/// The system clipboard. Without one the clipboard is the context's own.
pub trait ClipboardHost {
    /// None when it could not be read.
    fn read_text(&mut self) -> Option<String>;
    fn write_text(&mut self, text: &str);
    /// Whether it holds text, without reading it (iOS asks the person at each read);
    /// None when the host has no such check.
    fn has_text(&mut self) -> Option<bool> {
        None
    }
    fn has_image(&mut self) -> bool {
        false
    }
    fn read_image(&mut self) -> Option<ClipImage> {
        None
    }
    /// The picture both as the file it came from and as pixels.
    fn write_image(&mut self, _path: &str, _file: &[u8], _rgba: &[u8], _width: i32, _height: i32) -> bool {
        false
    }
    fn read_files(&mut self) -> Vec<String> {
        Vec::new()
    }
    fn read_html(&mut self) -> String {
        String::new()
    }
    fn formats(&mut self) -> Vec<String> {
        Vec::new()
    }
    fn read_data(&mut self, _mime: &str) -> Vec<u8> {
        Vec::new()
    }
    /// Each write: true when the system took it.
    fn write_files(&mut self, _paths: &[String]) -> bool {
        false
    }
    fn write_html(&mut self, _html: &str, _plain: &str) -> bool {
        false
    }
    fn write_data(&mut self, _mime: &str, _bytes: &[u8]) -> bool {
        false
    }
}

/// With no host at all: every method's default.
struct NoHost;
impl PlatformHost for NoHost {}

/// What the [`Cx`] holds for this module.
pub(crate) struct Facts {
    metrics: Metrics,
    version: u32,
    keyboard_serial: u32,
    app_font_scale: f32,
    dynamic: Box<DynamicColors>,
    dynamic_serials: u32,
    dynamic_wanted: bool,
    screens: Vec<Info>,
    /// which screen each window's root is on; the first when not said
    root_screens: Vec<(ItemId, usize)>,
    /// The boxes inside which the system's insets are already kept clear
    /// ([`inset_clear_mark`]).
    inset_boxes: Vec<ItemId>,

    state: app::State,
    state_version: u32,
    activations: u32,
    suspensions: u32,
    low_memory: Vec<fn(&mut Cx)>,
    /// the style's Theme.window and Theme.desktopScale, as a host asks for them
    window_look: Option<fn(&Cx) -> WindowLook>,
    theme_dark: Option<fn(&mut Cx, bool)>,
    /// what reads the local day looks again when the clock or the zone changed
    day_recheck: Option<fn(&mut Cx)>,
    /// files the system asked the app to open, and the app's hook for them
    open_file_hook: Option<fn(&mut Cx, &str)>,
    pending_open: Vec<String>,

    /// the host's, made when something first asks for it ([`clipboard::HOST`])
    clip: std::cell::OnceCell<Option<RefCell<Box<dyn ClipboardHost>>>>,
    /// the cached text, and whether the system may hold something else
    clip_text: RefCell<(String, bool)>,
    clip_version: u32,
    /// the version has_image was asked at, and what it said
    clip_image: Cell<(u32, bool)>,
    /// the version whose picture the cache was handed
    clip_put: Cell<u32>,

    host: Box<dyn PlatformHost>,
    full_screen: bool,
    keep_awake: bool,
    edge_to_edge: bool,
    hide_navigation: bool,
    top_gap_color: u32,
    system_24_hour: i32,
    /// how long the pointer rests on a menu row before its submenu opens, ms: the
    /// system's (Windows' MenuShowDelay) when a host says, else 400
    menu_show_delay_ms: i32,
    /// Fluent asked for its own faces (Segoe UI Variable): what the Windows host's font
    /// resolver reads (DIL's dil::desktop::use_fluent_faces)
    fluent_faces: bool,
    os_override: Option<&'static str>,
    system: SystemInfo,
    /// what is shown while os_override stands
    shown: SystemInfo,
    last_vibrate_ms: i32,
    vibrate_count: i32,
    permissions_version: u32,

    /// notifications: not permitted until a host says so, as DIL's with no backend
    notify_permitted: bool,
    /// ids for what is shown where there are no notifications
    pub(crate) notify_fake_id: i32,
    last_tap: String,
    tap_count: u32,
    /// the notifications module's (rdil-notify, NOTIFICATIONS): what Notification.* go
    /// through when it is there
    notify_backend: Option<Box<dyn notify::Backend>>,
    /// the app's tap hook, and the taps that came before it was set
    tap_hook: Option<fn(&mut Cx, &notify::Tap)>,
    taps_waiting: Vec<notify::Tap>,
    /// the background work module's (rdil-work, BACKGROUND_WORK): what Work.* go through
    work_backend: Option<Box<dyn work::Backend>>,

    /// where the app keeps its files
    files_dir: String,
    cache_dir: String,
}

impl Default for Facts {
    fn default() -> Facts {
        Facts {
            metrics: Metrics::default(),
            version: 1,
            keyboard_serial: 0,
            app_font_scale: 1.0,
            dynamic: Box::new(DynamicColors::NONE),
            dynamic_serials: 0,
            dynamic_wanted: false,
            screens: Vec::new(),
            root_screens: Vec::new(),
            inset_boxes: Vec::new(),
            state: app::State::Active,
            state_version: 1,
            activations: 0,
            suspensions: 0,
            low_memory: Vec::new(),
            window_look: None,
            theme_dark: None,
            day_recheck: None,
            open_file_hook: None,
            pending_open: Vec::new(),
            clip: Default::default(),
            clip_text: RefCell::new((String::new(), false)),
            clip_version: 1,
            clip_image: Cell::new((0, false)),
            clip_put: Cell::new(0),
            host: Box::new(NoHost),
            full_screen: false,
            keep_awake: false,
            edge_to_edge: false,
            hide_navigation: false,
            top_gap_color: 0,
            system_24_hour: -1,
            menu_show_delay_ms: 400,
            fluent_faces: false,
            os_override: None,
            system: build_facts(build_os(), build_arch()),
            shown: SystemInfo::default(),
            last_vibrate_ms: 0,
            vibrate_count: 0,
            permissions_version: 1,
            notify_permitted: false, notify_fake_id: 0x5000_0000,
            last_tap: String::new(),
            tap_count: 0,
            notify_backend: None,
            tap_hook: None,
            taps_waiting: Vec::new(),
            work_backend: None,
            files_dir: ".".to_string(),
            cache_dir: String::new(),
        }
    }
}

impl Facts {
    /// The platform's part of `Cx::globals_epoch`: any of these moving moves it.
    pub(crate) fn epoch(&self) -> u32 {
        self.version.wrapping_add(self.state_version).wrapping_add(self.clip_version).wrapping_add(self.permissions_version).wrapping_add(self.tap_count)
    }

    fn bump(&mut self) {
        self.version = self.version.wrapping_add(1);
    }
}

/// "The host pushed the same number again", without calling two different dp values equal.
fn same(a: f32, b: f32) -> bool {
    let d = a - b;
    d > -0.001 && d < 0.001
}

// ---- Screen ----

/// Replaces the lot. The version moves only if something differs, so a host may call this
/// every frame.
pub fn set_metrics(cx: &mut Cx, m: &Metrics) {
    set_size(cx, m.width, m.height);
    set_insets(cx, m.safe_left, m.safe_top, m.safe_right, m.safe_bottom);
    set_keyboard(cx, m.keyboard_height);
    set_density(cx, m.device_pixel_ratio, m.pixel_density);
    set_font_scale(cx, m.font_scale);
    set_dark(cx, m.dark);
    set_reduce_motion(cx, m.reduce_motion);
    set_accent(cx, m.accent);
    set_accent_palette(cx, m.accent_palette);
}

pub fn set_size(cx: &mut Cx, width: f32, height: f32) {
    // orientation follows the size; a square display reads as portrait
    let o = if width > height { Orientation::Landscape } else { Orientation::Portrait };
    let f = &mut cx.facts;
    if same(f.metrics.width, width) && same(f.metrics.height, height) && f.metrics.orientation == o {
        return;
    }
    f.metrics.width = width;
    f.metrics.height = height;
    f.metrics.orientation = o;
    f.bump();
}

pub fn set_insets(cx: &mut Cx, left: f32, top: f32, right: f32, bottom: f32) {
    let f = &mut cx.facts;
    let m = &mut f.metrics;
    if same(m.safe_left, left) && same(m.safe_top, top) && same(m.safe_right, right) && same(m.safe_bottom, bottom) {
        return;
    }
    (m.safe_left, m.safe_top, m.safe_right, m.safe_bottom) = (left, top, right, bottom);
    f.bump();
}

pub fn set_density(cx: &mut Cx, device_pixel_ratio: f32, pixel_density: f32) {
    let f = &mut cx.facts;
    if same(f.metrics.device_pixel_ratio, device_pixel_ratio) && same(f.metrics.pixel_density, pixel_density) {
        return;
    }
    f.metrics.device_pixel_ratio = device_pixel_ratio;
    f.metrics.pixel_density = pixel_density;
    f.bump();
}

pub fn set_font_scale(cx: &mut Cx, scale: f32) {
    // nonsense (NaN and infinity too) must not collapse every `sp` length
    let scale = if scale > 0.0 && scale <= 1.0e6 { scale } else { 1.0 };
    let f = &mut cx.facts;
    if same(f.metrics.font_scale, scale) {
        return;
    }
    f.metrics.font_scale = scale;
    f.bump();
}

/// The app's own text size, on top of the system's; 0.5..3 kept.
pub fn set_app_font_scale(cx: &mut Cx, scale: f32) {
    let scale = if scale.is_nan() { 1.0 } else { scale.clamp(0.5, 3.0) };
    let f = &mut cx.facts;
    if same(f.app_font_scale, scale) {
        return;
    }
    f.app_font_scale = scale;
    f.bump();
}

pub fn app_font_scale(cx: &Cx) -> f32 {
    cx.facts.app_font_scale
}

pub fn set_dark(cx: &mut Cx, dark: bool) {
    let f = &mut cx.facts;
    if f.metrics.dark != dark {
        f.metrics.dark = dark;
        f.bump();
    }
}

pub fn set_reduce_motion(cx: &mut Cx, reduce: bool) {
    let f = &mut cx.facts;
    if f.metrics.reduce_motion != reduce {
        f.metrics.reduce_motion = reduce;
        f.bump();
    }
}

pub fn set_accent(cx: &mut Cx, packed: u32) {
    let f = &mut cx.facts;
    if f.metrics.accent != packed {
        f.metrics.accent = packed;
        f.bump();
    }
}

pub fn set_accent_palette(cx: &mut Cx, shades: [u32; 7]) {
    let f = &mut cx.facts;
    if f.metrics.accent_palette != shades {
        f.metrics.accent_palette = shades;
        f.bump();
    }
}

pub fn set_keyboard(cx: &mut Cx, height: f32) {
    let height = if height < 0.0 { 0.0 } else { height };
    let f = &mut cx.facts;
    if same(f.metrics.keyboard_height, height) {
        return;
    }
    f.metrics.keyboard_height = height;
    f.bump();
    f.keyboard_serial = f.keyboard_serial.wrapping_add(1);
}

/// Replaces what the system handed over; `serial` is set here, whatever the argument says.
/// Palettes of all zeroes are "none".
pub fn set_dynamic_colors(cx: &mut Cx, colors: &DynamicColors) {
    let f = &mut cx.facts;
    if colors.palettes.iter().flatten().all(|&c| c == 0) {
        if f.dynamic.serial != 0 {
            *f.dynamic = DynamicColors::NONE;
            f.bump();
        }
        return;
    }
    let mut next = colors.clone();
    next.serial = f.dynamic.serial;
    if f.dynamic.serial != 0 && next == *f.dynamic {
        return;
    }
    f.dynamic_serials = f.dynamic_serials.wrapping_add(1).max(1); // 0 means "none"
    next.serial = f.dynamic_serials;
    *f.dynamic = next;
    f.bump();
}

pub fn dynamic_colors(cx: &Cx) -> &DynamicColors {
    &cx.facts.dynamic
}

/// Reading them costs a host many calls, so it does so only for a program that asks.
pub fn want_dynamic_colors(cx: &mut Cx) {
    cx.facts.dynamic_wanted = true;
}

pub fn dynamic_colors_wanted(cx: &Cx) -> bool {
    cx.facts.dynamic_wanted
}

/// Windows' default accent, #0078D4, and the shades it publishes for it, 0xAABBGGRR.
const DEFAULT_ACCENT: u32 = 0xFFD4_7800;
const DEFAULT_PALETTE: [u32; 7] = [0xFFFF_EB99, 0xFFFF_CD60, 0xFFF9_9300, 0xFFD4_7800, 0xFFB8_5F00, 0xFF92_3E00, 0xFF68_1A00];

fn channel(c: u32, shift: u32) -> f32 {
    ((c >> shift) & 0xFF) as f32 / 255.0
}

/// A shade by HSL lightness, the hue and saturation kept.
fn derive_shade(base: u32, step: i32) -> u32 {
    let (r, g, b) = (channel(base, 0), channel(base, 8), channel(base, 16));
    let mx = r.max(g).max(b);
    let mn = r.min(g).min(b);
    let mut l = (mx + mn) * 0.5;
    let (mut h, mut s) = (0.0f32, 0.0f32);
    let d = mx - mn;
    if d > 0.0 {
        s = if l > 0.5 { d / (2.0 - mx - mn) } else { d / (mx + mn) };
        h = if mx == r {
            (g - b) / d + if g < b { 6.0 } else { 0.0 }
        } else if mx == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        };
        h /= 6.0;
    }
    const LIGHTEN: [f32; 3] = [0.13, 0.47, 0.66];
    const DARKEN: [f32; 3] = [0.87, 0.69, 0.49];
    let i = step.unsigned_abs() as usize - 1;
    l = if step > 0 { l + (1.0 - l) * LIGHTEN[i] } else { l * DARKEN[i] };

    let hue = |p: f32, q: f32, mut t: f32| {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    let (mut nr, mut ng, mut nb) = (l, l, l);
    if s > 0.0 {
        let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
        let p = 2.0 * l - q;
        nr = hue(p, q, h + 1.0 / 3.0);
        ng = hue(p, q, h);
        nb = hue(p, q, h - 1.0 / 3.0);
    }
    let byte = |v: f32| if v <= 0.0 { 0 } else if v >= 1.0 { 255 } else { (v * 255.0 + 0.5) as u32 };
    (base & 0xFF00_0000) | byte(nr) | (byte(ng) << 8) | (byte(nb) << 16)
}

/// One shade of an accent, as Windows names them: `step` 1..3 is Light1..Light3, -1..-3
/// Dark1..Dark3, 0 the colour itself. A `base` with no alpha stands for Windows' blue.
pub fn accent_shade(cx: &Cx, base: u32, step: i32) -> u32 {
    let step = step.clamp(-3, 3);
    let base = if base >> 24 == 0 { DEFAULT_ACCENT } else { base };
    if step == 0 {
        return base;
    }
    let i = (3 - step) as usize; // Light3 first
    let sys = &cx.facts.metrics.accent_palette;
    if sys[3] != 0 && (sys[3] & 0x00FF_FFFF) == (base & 0x00FF_FFFF) {
        return (sys[i] & 0x00FF_FFFF) | (base & 0xFF00_0000);
    }
    if (base & 0x00FF_FFFF) == (DEFAULT_ACCENT & 0x00FF_FFFF) {
        return (DEFAULT_PALETTE[i] & 0x00FF_FFFF) | (base & 0xFF00_0000);
    }
    derive_shade(base, step)
}

pub fn metrics(cx: &Cx) -> &Metrics {
    &cx.facts.metrics
}

/// What there is to lay out in, vertically: the height less the top inset and the larger
/// of the bottom inset and the keyboard.
pub fn visible_height(cx: &Cx) -> f32 {
    let m = &cx.facts.metrics;
    let bottom = if m.safe_bottom > m.keyboard_height { m.safe_bottom } else { m.keyboard_height };
    let h = m.height - m.safe_top - bottom;
    if h > 0.0 { h } else { m.height }
}

/// Moves when the keyboard's height does, and only then.
pub fn keyboard_serial(cx: &Cx) -> u32 {
    cx.facts.keyboard_serial
}

/// Something a Screen.* binding reads changed outside Metrics.
pub fn bump_version(cx: &mut Cx) {
    cx.facts.bump();
}

pub fn orientation_name(cx: &Cx) -> &'static str {
    match cx.facts.metrics.orientation {
        Orientation::Portrait => "portrait",
        Orientation::Landscape => "landscape",
    }
}

/// 16sp is 16dp times this: the system's setting and the app's.
pub fn font_scale(cx: &Cx) -> f32 {
    cx.facts.metrics.font_scale * cx.facts.app_font_scale
}

pub fn version(cx: &Cx) -> u32 {
    cx.facts.version
}

// ---- the screens there are ----

/// The one screen there is when the host reports none: the display `metrics()` describes.
fn lone_screen(m: &Metrics) -> Info {
    Info {
        width: m.width,
        height: m.height,
        avail_width: m.width,
        avail_height: m.height,
        device_pixel_ratio: m.device_pixel_ratio,
        pixel_density: m.pixel_density,
        desktop_available_width: m.width,
        desktop_available_height: m.height,
        ..Info::default()
    }
}

/// Replaces the list (the first is the primary).
pub fn set_screens(cx: &mut Cx, mut next: Vec<Info>) {
    // the desktop's work area: every screen's, together
    let (mut x0, mut y0, mut x1, mut y1) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for (i, s) in next.iter().enumerate() {
        if i == 0 || s.avail_x < x0 {
            x0 = s.avail_x;
        }
        if i == 0 || s.avail_y < y0 {
            y0 = s.avail_y;
        }
        if i == 0 || s.avail_x + s.avail_width > x1 {
            x1 = s.avail_x + s.avail_width;
        }
        if i == 0 || s.avail_y + s.avail_height > y1 {
            y1 = s.avail_y + s.avail_height;
        }
    }
    for s in &mut next {
        s.desktop_available_width = x1 - x0;
        s.desktop_available_height = y1 - y0;
    }
    let f = &mut cx.facts;
    if f.screens != next {
        f.screens = next;
        f.bump();
    }
}

pub fn screens(cx: &Cx) -> Cow<'_, [Info]> {
    if cx.facts.screens.is_empty() { Cow::Owned(vec![lone_screen(&cx.facts.metrics)]) } else { Cow::Borrowed(&cx.facts.screens) }
}

/// The host's: the window whose root item is `root` is on screen `index` now (a window
/// it never spoke of is on the first). What reads Screen.* there reads afresh.
pub fn set_window_screen(cx: &mut Cx, root: ItemId, index: usize) {
    let f = &mut cx.facts;
    match f.root_screens.iter_mut().find(|r| r.0 == root) {
        Some(r) => r.1 = index,
        None => f.root_screens.push((root, index)),
    }
    f.bump();
}

/// The same, said every frame: nothing moves when it is there already.
pub fn set_window_screen_if(cx: &mut Cx, root: ItemId, index: usize) {
    let at = cx.facts.root_screens.iter().find(|r| r.0 == root).map_or(0, |r| r.1);
    if at != index {
        set_window_screen(cx, root, index);
    }
}

fn root_of(cx: &Cx, item: ItemId) -> ItemId {
    let mut at = item;
    while let Some(p) = cx.tree.get(at).and_then(|n| n.parent) {
        at = p;
    }
    at
}

/// The index in the host's list of the screen the window with this root is on.
fn index_of(cx: &Cx, root: Option<ItemId>) -> usize {
    let i = root.and_then(|r| cx.facts.root_screens.iter().find(|s| s.0 == r)).map_or(0, |s| s.1);
    if i < cx.facts.screens.len() { i } else { 0 }
}

/// The screen `item`'s window is on (None: the app's own window's).
pub fn screen_of(cx: &Cx, item: Option<ItemId>) -> Cow<'_, Info> {
    let root = item.map(|it| root_of(cx, it));
    match cx.facts.screens.get(index_of(cx, root)) {
        Some(s) => Cow::Borrowed(s),
        None => Cow::Owned(lone_screen(&cx.facts.metrics)),
    }
}

/// A box inside which the system's insets are already kept clear: an ApplicationWindow's
/// body in an edge-to-edge window, which the window pads by whatever of the safe area its
/// own bars do not cover. A bar written inside such a box -- a Page's header ToolBar, a
/// NavigationBar at a page's foot -- asks [`inset_clear`] and adds no inset of its own: it
/// used to pad itself by Screen.safeTop wherever it sat, so the status bar's height was
/// counted twice under a window with no header of its own (controls review 2026-12-25).
pub fn inset_clear_mark(cx: &mut Cx, item: ItemId) {
    if !cx.facts.inset_boxes.contains(&item) {
        cx.facts.inset_boxes.push(item);
    }
}

pub fn inset_clear_drop(cx: &mut Cx, item: ItemId) {
    cx.facts.inset_boxes.retain(|&b| b != item);
}

/// Whether `item` is inside a marked box (the box itself is not).
pub fn inset_clear(cx: &Cx, item: ItemId) -> bool {
    if cx.facts.inset_boxes.is_empty() {
        return false;
    }
    let mut at = item;
    while let Some(p) = cx.tree.get(at).and_then(|n| n.parent) {
        if cx.facts.inset_boxes.contains(&p) {
            return true;
        }
        at = p;
    }
    false
}

/// Moves the window `item` is in to the screen of that name, if it is on another: what
/// assigning a Window's `screen` does.
pub fn move_to_screen(cx: &mut Cx, item: Option<ItemId>, name: &str) {
    if name.is_empty() {
        return;
    }
    let root = item.map(|it| root_of(cx, it));
    let on = index_of(cx, root);
    if let Some(i) = cx.facts.screens.iter().position(|s| s.name == name)
        && i != on
    {
        cx.facts.host.move_to_screen(root, i);
    }
}

/// The host's own doings. Asking about permissions may answer differently from here on.
pub fn set_host(cx: &mut Cx, host: Box<dyn PlatformHost>) {
    cx.facts.host = host;
    cx.facts.bump();
    platform::permissions_changed(cx);
}

impl Facts {
    /// The system's clipboard, asked for the first time or again.
    fn clip(&self) -> Option<&RefCell<Box<dyn ClipboardHost>>> {
        self.clip
            .get_or_init(|| {
                let host = clipboard::HOST.get()?;
                if let Ok(mut t) = self.clip_text.try_borrow_mut() {
                    t.1 = true; // it has not been read
                }
                Some(RefCell::new(host()))
            })
            .as_ref()
    }
}

/// The clipboard's text, read from the host once a change.
fn clip_read(f: &Facts) -> String {
    f.clip();
    let mut cached = f.clip_text.borrow_mut();
    if cached.1
        && let Some(host) = f.clip()
    {
        cached.1 = false;
        if let Some(s) = host.borrow_mut().read_text() {
            cached.0 = s;
        }
    }
    cached.0.clone()
}

fn clip_write(f: &mut Facts, s: &str) {
    if let Some(host) = f.clip() {
        host.borrow_mut().write_text(s);
    }
    let cached = f.clip_text.get_mut();
    cached.1 = false; // what was just written is what the system holds
    if cached.0 != s {
        cached.0 = s.to_string();
        f.clip_version = f.clip_version.wrapping_add(1);
    }
}

/// The text editors' clipboard is this one.
impl crate::textinput::Clipboard for Facts {
    fn text(&mut self) -> String {
        clip_read(self)
    }
    fn set_text(&mut self, text: &str) {
        clip_write(self, text);
    }
    fn has_text(&mut self) -> Option<bool> {
        self.clip().and_then(|h| h.borrow_mut().has_text())
    }
}

/// DIL's `dil::app`: the lifecycle state, Dil.application.state.
pub mod app {
    use crate::cx::Cx;

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum State {
        /// on screen and taking input
        #[default]
        Active,
        /// visible but not focused
        Inactive,
        /// not visible; the process may be killed without warning
        Suspended,
        /// not visible, but still running
        Hidden,
    }

    fn visible(s: State) -> bool {
        matches!(s, State::Active | State::Inactive)
    }

    pub fn set_state(cx: &mut Cx, s: State) {
        let f = &mut cx.facts;
        if f.state == s {
            return;
        }
        if s == State::Active {
            f.activations = f.activations.wrapping_add(1);
        }
        if visible(f.state) && !visible(s) {
            f.suspensions = f.suspensions.wrapping_add(1);
        }
        f.state = s;
        f.state_version = f.state_version.wrapping_add(1);
    }

    pub fn state(cx: &Cx) -> State {
        cx.facts.state
    }

    pub fn state_name(cx: &Cx) -> &'static str {
        match cx.facts.state {
            State::Active => "active",
            State::Inactive => "inactive",
            State::Suspended => "suspended",
            State::Hidden => "hidden",
        }
    }

    pub fn active(cx: &Cx) -> bool {
        cx.facts.state == State::Active
    }

    /// Whether the keyboard is what is in use (`Dil.application.keyboardNavigation`): the
    /// Tree keeps it, with the focus.
    pub fn keyboard_navigation(cx: &Cx) -> bool {
        cx.tree.keyboard_navigation()
    }

    pub fn version(cx: &Cx) -> u32 {
        cx.facts.state_version.wrapping_add(cx.tree.keyboard_navigation_version())
    }

    /// Something that holds a cache it can rebuild drops it here when the system asks
    /// for memory back. Hooks run in the order they were added, each once.
    pub fn add_low_memory_hook(cx: &mut Cx, hook: fn(&mut Cx)) {
        if !cx.facts.low_memory.iter().any(|&h| std::ptr::fn_addr_eq(h, hook)) {
            cx.facts.low_memory.push(hook);
        }
    }

    pub fn low_memory(cx: &mut Cx) {
        for hook in cx.facts.low_memory.clone() {
            hook(cx);
        }
    }

    /// How many times the app has become active. Counted rather than sampled: a host
    /// draws no frames in the background.
    pub fn activations(cx: &Cx) -> u32 {
        cx.facts.activations
    }

    /// How many times it has stopped being visible.
    pub fn suspensions(cx: &Cx) -> u32 {
        cx.facts.suspensions
    }
}

/// DIL's `dil::clipboard`. The system's is read lazily: [`clipboard::text`] asks the host
/// only when something reads after [`clipboard::poll`] said it may have changed.
pub mod clipboard {
    use super::{ClipImage, ClipboardHost};
    use crate::cx::Cx;

    /// How a host gives its clipboard: an app that never touches the clipboard then has
    /// none of it.
    pub static HOST: rdil_core::used::Late<fn() -> Box<dyn ClipboardHost>> = rdil_core::used::Late::new();

    /// ...and this context's at once (a test's).
    pub fn set_host(cx: &mut Cx, host: Box<dyn ClipboardHost>) {
        cx.facts.clip = std::cell::OnceCell::from(Some(std::cell::RefCell::new(host)));
        poll(cx);
    }

    /// The system clipboard may have changed. Does nothing without a host.
    pub fn poll(cx: &mut Cx) {
        let f = &mut cx.facts;
        // (with nothing having asked for it yet there is nothing to ask again)
        if f.clip.get().is_none_or(|h| h.is_none()) {
            return;
        }
        f.clip_text.get_mut().1 = true;
        f.clip_version = f.clip_version.wrapping_add(1);
    }

    pub fn text(cx: &Cx) -> String {
        super::clip_read(&cx.facts)
    }

    /// Writes through to the system and updates the cache.
    pub fn set_text(cx: &mut Cx, s: &str) {
        super::clip_write(&mut cx.facts, s);
    }

    /// Whether the system clipboard holds text, without reading it; None when the host
    /// has no such check.
    pub fn has_text_known(cx: &Cx) -> Option<bool> {
        cx.facts.clip().and_then(|h| h.borrow_mut().has_text())
    }

    pub fn version(cx: &Cx) -> u32 {
        cx.facts.clip_version
    }

    /// Asked of the host once a version.
    pub fn has_image(cx: &Cx) -> bool {
        let v = cx.facts.clip_version;
        let (at, has) = cx.facts.clip_image.get();
        if at == v {
            return has;
        }
        let has = cx.facts.clip().is_some_and(|h| h.borrow_mut().has_image());
        cx.facts.clip_image.set((v, has));
        has
    }

    /// The name an Image shows the picture by; "" with no picture. The picture is handed
    /// to the picture cache under that name, once a version (D44).
    pub fn image(cx: &Cx) -> String {
        if !has_image(cx) {
            return String::new();
        }
        let v = version(cx);
        let name = format!("image://clipboard/{v}");
        if cx.facts.clip_put.get() != v {
            cx.facts.clip_put.set(v);
            let bytes = match cx.facts.clip().and_then(|h| h.borrow_mut().read_image()) {
                Some(ClipImage::Encoded(b)) => b,
                // PNG made from pixels when the platform has only those
                Some(ClipImage::Rgba { pixels, width, height }) => rdil_image::encode::encode_png(&pixels, width, height, 1),
                None => Vec::new(),
            };
            if !bytes.is_empty() {
                crate::pictures::with(|p| p.put_bytes(&name, bytes));
            }
        }
        name
    }

    /// As AudioRecorder's outputLocation: a file:// URL or a path; a relative one is in
    /// the app's files directory.
    fn resolve(cx: &Cx, path: &str) -> String {
        let path = path.strip_prefix("file://").map_or_else(|| path.to_string(), crate::pictures::local_path_of);
        let b = path.as_bytes();
        let absolute = matches!(b.first(), Some(b'/' | b'\\')) || b.get(1) == Some(&b':');
        if absolute || path.is_empty() { path } else { format!("{}/{path}", super::platform::files_dir(cx)) }
    }

    fn is_png(b: &[u8]) -> bool {
        b.len() > 8 && b.starts_with(b"\x89PN")
    }

    /// PNG, JPEG or a GIF's first frame, as RGBA.
    fn decode(b: &[u8]) -> Option<(Vec<u8>, i32, i32)> {
        if is_png(b) {
            return rdil_image::png::decode_png(b).ok().map(|d| (d.rgba, d.width, d.height));
        }
        if rdil_image::jpeg::is_jpeg(b) {
            return rdil_image::jpeg::decode_jpeg(b, 0, 0).ok().map(|d| (d.rgba, d.width, d.height));
        }
        if rdil_image::gif::is_gif(b) {
            let d = rdil_image::gif::decode_gif(b, 1).ok()?;
            return d.frames.into_iter().next().map(|f| (f.rgba, d.width, d.height));
        }
        None
    }

    /// The clipboard's picture written to a .png or .jpg.
    pub fn save_image(cx: &mut Cx, to: &str) -> bool {
        let path = resolve(cx, to);
        let Some(image) = cx.facts.clip().and_then(|h| h.borrow_mut().read_image()) else { return false };
        let lower = path.to_ascii_lowercase();
        let (want_png, want_jpeg) = (lower.ends_with(".png"), lower.ends_with(".jpg") || lower.ends_with(".jpeg"));
        let (pixels, width, height) = match image {
            // as the platform had it
            ClipImage::Encoded(b) if (want_png && is_png(&b)) || (want_jpeg && rdil_image::jpeg::is_jpeg(&b)) => return std::fs::write(&path, b).is_ok(),
            ClipImage::Encoded(b) => match decode(&b) {
                Some(d) => d,
                None => return false,
            },
            ClipImage::Rgba { pixels, width, height } => (pixels, width, height),
        };
        let ok = rdil_image::encode::write_image_file(&path, &pixels, width, height, 90);
        if !ok {
            rdil_core::log::error("dil", &format!("Clipboard.saveImage: cannot write {path} (a .png or .jpg path)"));
        }
        ok
    }

    pub fn set_image(cx: &mut Cx, from: &str) -> bool {
        let path = resolve(cx, from);
        let file = std::fs::read(&path).unwrap_or_default();
        let Some((pixels, width, height)) = decode(&file) else {
            rdil_core::log::error("dil", &format!("Clipboard.setImage: {path} is not a PNG, JPEG or GIF this can read"));
            return false;
        };
        write(cx, |h| h.write_image(&path, &file, &pixels, width, height))
    }

    pub fn files(cx: &Cx) -> Vec<String> {
        cx.facts.clip().map_or_else(Vec::new, |h| h.borrow_mut().read_files())
    }

    pub fn html(cx: &Cx) -> String {
        cx.facts.clip().map_or_else(String::new, |h| h.borrow_mut().read_html())
    }

    pub fn formats(cx: &Cx) -> Vec<String> {
        cx.facts.clip().map_or_else(Vec::new, |h| h.borrow_mut().formats())
    }

    pub fn has_format(cx: &Cx, mime: &str) -> bool {
        formats(cx).iter().any(|f| f == mime)
    }

    pub fn data(cx: &Cx, mime: &str) -> Vec<u8> {
        cx.facts.clip().map_or_else(Vec::new, |h| h.borrow_mut().read_data(mime))
    }

    /// A write beyond text: what reads the clipboard reads it again.
    fn write(cx: &mut Cx, f: impl FnOnce(&mut dyn ClipboardHost) -> bool) -> bool {
        let ok = cx.facts.clip().is_some_and(|h| f(h.borrow_mut().as_mut()));
        if ok {
            poll(cx);
        }
        ok
    }

    /// Paths as they are; empty ones are dropped.
    pub fn set_files(cx: &mut Cx, paths: &[String]) -> bool {
        let paths: Vec<String> = paths.iter().filter(|p| !p.is_empty()).cloned().collect();
        !paths.is_empty() && write(cx, |h| h.write_files(&paths))
    }

    pub fn set_html(cx: &mut Cx, html: &str, plain: &str) -> bool {
        write(cx, |h| h.write_html(html, plain))
    }

    pub fn set_data(cx: &mut Cx, mime: &str, bytes: &[u8]) -> bool {
        !mime.is_empty() && write(cx, |h| h.write_data(mime, bytes))
    }
}

/// Work.* (dil/work): through the background work module when the app has it (rdil-work,
/// BACKGROUND_WORK), else the host's (none: false and 0).
pub mod work {
    use super::notify::whole_ms;
    use crate::cx::Cx;

    /// What rdil-work puts under Work.* at start.
    pub trait Backend {
        fn schedule(&mut self, task: &str, data: &str, delay_ms: i64, period_ms: i64) -> bool;
        fn cancel(&mut self, tag: &str);
        /// 0 when it did not start.
        fn download(&mut self, url: &str, path: &str, title: &str, by_system: bool) -> i32;
        fn cancel_download(&mut self, id: i32);
    }

    pub fn set_backend(cx: &mut Cx, b: Option<Box<dyn Backend>>) {
        cx.facts.work_backend = b;
    }

    pub fn schedule(cx: &mut Cx, task: &str, data: &str, delay_ms: f64, period_ms: f64) -> bool {
        if task.is_empty() {
            return false;
        }
        let (d, p) = (whole_ms(delay_ms), whole_ms(period_ms));
        match cx.facts.work_backend.as_mut() {
            Some(b) => b.schedule(task, data, d, p),
            None => cx.facts.host.work_schedule(task, data, d, p),
        }
    }

    pub fn cancel(cx: &mut Cx, tag: &str) {
        match cx.facts.work_backend.as_mut() {
            Some(b) => b.cancel(tag),
            None => cx.facts.host.work_cancel(tag),
        }
    }

    pub fn download(cx: &mut Cx, url: &str, path: &str, title: &str) -> i32 {
        match cx.facts.work_backend.as_mut() {
            Some(b) => b.download(url, path, title, false),
            None => cx.facts.host.download(url, path, title, false),
        }
    }

    pub fn system_download(cx: &mut Cx, url: &str, path: &str, title: &str) -> i32 {
        match cx.facts.work_backend.as_mut() {
            Some(b) => b.download(url, path, title, true),
            None => cx.facts.host.download(url, path, title, true),
        }
    }

    pub fn cancel_download(cx: &mut Cx, id: i32) {
        match cx.facts.work_backend.as_mut() {
            Some(b) => b.cancel_download(id),
            None => cx.facts.host.cancel_download(id),
        }
    }
}

pub mod notify {
    //! What a screen reads and asks of `dil::notify` (DIL's dil_notify.h): the types, the
    //! builtins (Notification.*), and the taps. Posting them is the notifications module's
    //! (rdil-notify, NOTIFICATIONS), which sets a [`Backend`] at start; without one a
    //! notification is logged and toasted, as DIL's front does.
    use crate::cx::Cx;

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum Importance {
        /// no sound, shown in the shade
        Low,
        /// sound
        #[default]
        Default,
        /// sound, and peeks over what is on screen
        High,
    }

    /// An Android channel (a no-op elsewhere).
    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Channel {
        pub id: String,
        pub name: String,
        pub description: String,
        pub importance: Importance,
    }

    #[derive(Clone, Debug, PartialEq)]
    pub struct Notification {
        /// 0 picks one; the same id again replaces it in place
        pub id: i32,
        pub channel: String,
        pub title: String,
        pub body: String,
        /// handed back on a tap
        pub payload: String,
        /// a bar: progress of progress_max, indeterminate with -2, none with -1
        pub progress: i32,
        pub progress_max: i32,
        /// cannot be swiped away
        pub ongoing: bool,
        /// no sound or vibration
        pub silent: bool,
    }

    impl Default for Notification {
        fn default() -> Notification {
            Notification { id: 0, channel: "default".into(), title: String::new(), body: String::new(), payload: String::new(), progress: -1, progress_max: 100, ongoing: false, silent: false }
        }
    }

    /// A notification tapped.
    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Tap {
        pub id: i32,
        pub payload: String,
        /// "local" for this API's own, "push" for a push message's
        pub source: String,
    }

    /// What a platform supplies (DIL's dil_notify_backend.h).
    pub trait Backend {
        fn create_channel(&mut self, c: &Channel);
        /// The id it went out under; 0 when it could not be shown.
        fn show(&mut self, n: &Notification) -> i32;
        /// The id it was scheduled under; 0 when it could not be.
        fn schedule(&mut self, n: &Notification, at_unix_ms: i64, repeat_ms: i64) -> i32;
        fn cancel(&mut self, id: i32);
        fn cancel_all(&mut self);
        fn permitted(&self) -> bool;
        /// Asks where there is something to ask: a runtime permission the platform asks the
        /// person for is handed back (Android 13's POST_NOTIFICATIONS) and asked for here.
        fn request_permission(&mut self) -> Option<&'static str>;
        fn can_schedule_exact(&self) -> bool;
        fn open_exact_alarm_settings(&mut self);
        /// The system's own toast; false where there is none.
        fn system_toast(&mut self, _text: &str, _duration: i32) -> bool {
            false
        }
    }

    /// The notifications module's, at start.
    pub fn set_backend(cx: &mut Cx, b: Option<Box<dyn Backend>>) {
        cx.facts.notify_backend = b;
        super::platform::permissions_changed(cx);
    }

    pub fn has_backend(cx: &Cx) -> bool {
        cx.facts.notify_backend.is_some()
    }

    fn backend(cx: &mut Cx) -> Option<&mut Box<dyn Backend>> {
        cx.facts.notify_backend.as_mut()
    }

    pub fn permitted(cx: &Cx) -> bool {
        match &cx.facts.notify_backend {
            Some(b) => b.permitted(),
            None => cx.facts.notify_permitted,
        }
    }

    pub fn create_channel(cx: &mut Cx, c: &Channel) {
        if let Some(b) = backend(cx) {
            b.create_channel(c);
        }
    }

    /// Shows it now (DIL's notify::show): without a module, logged and toasted.
    pub fn show_notification(cx: &mut Cx, n: &Notification) -> i32 {
        if let Some(b) = backend(cx) {
            return b.show(n);
        }
        if let Some(id) = cx.facts.host.notify_show(&n.title, &n.body, &n.payload) {
            return id;
        }
        // no notifications here: said, and put where it can be seen
        rdil_core::log::info("dil.notify", &format!("notification: {} -- {}", n.title, n.body));
        let text = if n.body.is_empty() { n.title.clone() } else { format!("{}: {}", n.title, n.body) };
        crate::toast::show(cx, &text, crate::toast::LONG);
        if n.id != 0 {
            return n.id;
        }
        cx.facts.notify_fake_id += 1;
        cx.facts.notify_fake_id
    }

    /// At `at_unix_ms`, and every `repeat_ms` after when that is not 0; 0 when it cannot be.
    pub fn schedule_notification(cx: &mut Cx, n: &Notification, at_unix_ms: i64, repeat_ms: i64) -> i32 {
        match backend(cx) {
            Some(b) => b.schedule(n, at_unix_ms, repeat_ms),
            None => {
                let id = cx.facts.host.notify_schedule(&n.title, &n.body, at_unix_ms, &n.payload);
                if id == 0 {
                    rdil_core::log::info("dil.notify", "schedule: no notifications in this build (NOTIFICATIONS)");
                }
                id
            }
        }
    }

    pub fn show(cx: &mut Cx, title: &str, body: &str, payload: &str) -> i32 {
        show_notification(cx, &Notification { title: title.into(), body: body.into(), payload: payload.into(), ..Notification::default() })
    }

    /// A .dil's real as whole milliseconds: NaN is 0, the rest clamped.
    pub(super) fn whole_ms(v: f64) -> i64 {
        if v.is_nan() {
            0
        } else {
            v.clamp(-9.2e18, 9.2e18) as i64
        }
    }

    pub fn schedule_at(cx: &mut Cx, title: &str, body: &str, at_unix_ms: f64, payload: &str) -> i32 {
        schedule_notification(cx, &Notification { title: title.into(), body: body.into(), payload: payload.into(), ..Notification::default() }, whole_ms(at_unix_ms), 0)
    }

    pub fn schedule_in(cx: &mut Cx, title: &str, body: &str, delay_ms: f64, payload: &str) -> i32 {
        let now = rdil_core::sysclock::unix_ms();
        // added as reals, so a huge delay saturates rather than wrapping the sum
        schedule_at(cx, title, body, now as f64 + delay_ms, payload)
    }

    pub fn cancel(cx: &mut Cx, id: i32) {
        match backend(cx) {
            Some(b) => b.cancel(id),
            None => cx.facts.host.notify_cancel(id),
        }
    }

    pub fn cancel_all(cx: &mut Cx) {
        match backend(cx) {
            Some(b) => b.cancel_all(),
            None => cx.facts.host.notify_cancel_all(),
        }
    }

    pub fn request_permission(cx: &mut Cx) {
        let ask = match backend(cx) {
            Some(b) => b.request_permission(),
            None => {
                cx.facts.host.notify_request_permission();
                None
            }
        };
        if let Some(name) = ask {
            super::platform::request_permissions(cx, &[name.to_string()]);
        }
    }

    pub fn can_schedule_exact(cx: &Cx) -> bool {
        cx.facts.notify_backend.as_ref().is_none_or(|b| b.can_schedule_exact())
    }

    pub fn open_exact_alarm_settings(cx: &mut Cx) {
        if let Some(b) = backend(cx) {
            b.open_exact_alarm_settings();
        }
    }

    pub fn system_toast(cx: &mut Cx, text: &str, duration: i32) {
        let done = match backend(cx) {
            Some(b) => b.system_toast(text, duration),
            None => false,
        } || cx.facts.host.system_toast(text, duration);
        if !done {
            crate::toast::show(cx, text, duration);
        }
    }

    /// The host's. What reads it hangs on the permissions' version.
    pub fn set_permitted(cx: &mut Cx, on: bool) {
        if cx.facts.notify_permitted != on {
            cx.facts.notify_permitted = on;
            super::platform::permissions_changed(cx);
        }
    }

    pub fn last_tap_payload(cx: &Cx) -> &str {
        &cx.facts.last_tap
    }

    pub fn tap_count(cx: &Cx) -> u32 {
        cx.facts.tap_count
    }

    /// The app's hook for each tap (DIL's set_tap_hook): the taps that came before it, the
    /// one that started the app among them, are handed over now.
    pub fn set_tap_hook(cx: &mut Cx, hook: Option<fn(&mut Cx, &Tap)>) {
        cx.facts.tap_hook = hook;
        if let Some(h) = hook {
            for t in std::mem::take(&mut cx.facts.taps_waiting) {
                h(cx, &t);
            }
        }
    }

    /// A notification was tapped (on the frame thread: a backend posts it there).
    pub fn deliver(cx: &mut Cx, tap: Tap) {
        cx.facts.last_tap = tap.payload.clone();
        cx.facts.tap_count = cx.facts.tap_count.wrapping_add(1);
        cx.tree.want_next_frame();
        match cx.facts.tap_hook {
            Some(h) => h(cx, &tap),
            None => cx.facts.taps_waiting.push(tap),
        }
    }

    /// The host's: a notification was tapped.
    pub fn deliver_tap(cx: &mut Cx, payload: &str) {
        deliver(cx, Tap { id: 0, payload: payload.to_string(), source: "local".into() });
    }
}

/// DIL's `dil::url`: Dil.openUrlExternally().
pub mod url {
    use crate::cx::Cx;

    /// True when the system took it.
    pub fn open_external(cx: &mut Cx, u: &str) -> bool {
        !u.is_empty() && cx.facts.host.open_url(u)
    }
}

/// DIL's `dil::platform`: full screen, keep awake, edge to edge, vibration, permissions,
/// and what system this is. A host that does nothing still has each request read back.
pub mod platform {
    use super::{SystemInfo, build_facts, build_os};
    use crate::cx::Cx;

    /// Whether the device runs on external power (a charger, a dock, a desktop with no
    /// battery) and how full its battery is: what the host's `platform::power()` answers.
    /// `known` is false where the system cannot say (then `plugged` is true: a caller
    /// holding work back until the device is plugged in must not hold it for ever).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Power {
        pub known: bool,
        pub plugged: bool,
        /// 0..100; -1 when there is no battery or it cannot say
        pub level: i32,
    }

    impl Default for Power {
        fn default() -> Power {
            Power { known: false, plugged: true, level: -1 }
        }
    }

    /// A screen in physical pixels, on the virtual desktop: what a desktop host's
    /// `platform::pointer_screen()` answers and `start_on_screen()` takes.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct ScreenRect {
        pub x: i32,
        pub y: i32,
        pub w: i32,
        pub h: i32,
    }

    /// The system's share UI for a file under the files directory ("backup/x.db"): the
    /// chooser on Android, the shell on Windows (its share UI with the `share` feature,
    /// otherwise the file selected in Explorer). False when nothing could be shown. `title`
    /// empty picks the platform's own wording (dil::platform::share_file).
    pub fn share_file(cx: &mut Cx, path_under_files_dir: &str, mime_type: &str, title: &str) -> bool {
        share_files(cx, &[path_under_files_dir.to_string()], mime_type, "", title)
    }

    /// The share UI for text alone.
    pub fn share_text(cx: &mut Cx, text: &str, title: &str) -> bool {
        !text.is_empty() && cx.facts.host.share(&[], "text/plain", text, title)
    }

    /// Text and any number of files (paths under the files directory) at once; a path that
    /// is empty or climbs out with `..` refuses the whole share.
    pub fn share_files(cx: &mut Cx, paths_under_files_dir: &[String], mime_type: &str, text: &str, title: &str) -> bool {
        if paths_under_files_dir.iter().any(|p| p.is_empty() || p.contains("..")) || (paths_under_files_dir.is_empty() && text.is_empty()) {
            return false;
        }
        cx.facts.host.share(paths_under_files_dir, mime_type, text, title)
    }

    pub use crate::pick::{PickResult, can_capture_photo, capture_photo, open_file, pick_folder, save_file};

    pub fn set_full_screen(cx: &mut Cx, on: bool) {
        // Screen.fullScreen reads this, F11 included
        if on != cx.facts.full_screen {
            cx.facts.full_screen = on;
            cx.facts.bump();
        }
        cx.facts.host.set_full_screen(on);
    }

    pub fn full_screen(cx: &Cx) -> bool {
        cx.facts.full_screen
    }

    pub fn set_keep_awake(cx: &mut Cx, on: bool) {
        cx.facts.keep_awake = on;
        cx.facts.host.set_keep_awake(on);
    }

    pub fn keep_awake(cx: &Cx) -> bool {
        cx.facts.keep_awake
    }

    pub fn set_edge_to_edge(cx: &mut Cx, on: bool) {
        if on != cx.facts.edge_to_edge {
            cx.facts.edge_to_edge = on;
            cx.facts.bump();
        }
        cx.facts.host.set_edge_to_edge(on);
    }

    pub fn edge_to_edge(cx: &Cx) -> bool {
        cx.facts.edge_to_edge
    }

    pub fn set_hide_navigation(cx: &mut Cx, on: bool) {
        if on != cx.facts.hide_navigation {
            cx.facts.hide_navigation = on;
            cx.facts.bump();
        }
        cx.facts.host.set_hide_navigation(on);
    }

    pub fn hide_navigation(cx: &Cx) -> bool {
        cx.facts.hide_navigation
    }

    /// 0xAABBGGRR; any transparent colour is the one "not set", 0.
    pub fn set_top_gap_color(cx: &mut Cx, abgr: u32) {
        let abgr = if abgr >> 24 == 0 { 0 } else { abgr };
        if abgr != cx.facts.top_gap_color {
            cx.facts.top_gap_color = abgr;
            cx.facts.bump();
        }
    }

    pub fn top_gap_color(cx: &Cx) -> u32 {
        cx.facts.top_gap_color
    }

    /// Files the system asks the app to open (a double-click in Explorer, "Open with", a
    /// second launch forwarding its file): the hook runs on the frame thread; a file that
    /// arrived before the app set one is handed over the moment it does.
    pub fn set_open_file_hook(cx: &mut Cx, hook: Option<fn(&mut Cx, &str)>) {
        cx.facts.open_file_hook = hook;
        let Some(h) = hook else { return };
        for p in std::mem::take(&mut cx.facts.pending_open) {
            h(cx, &p);
        }
    }

    /// The host's: a file arrived.
    pub fn deliver_open_file(cx: &mut Cx, path: &str) {
        match cx.facts.open_file_hook {
            Some(h) => h(cx, path),
            None => cx.facts.pending_open.push(path.to_string()),
        }
    }

    /// What reads the local day (Date.today(), a calendar's `today`) installs how it looks
    /// again (DIL's set_day_hooks' recheck).
    pub fn set_day_recheck(cx: &mut Cx, f: Option<fn(&mut Cx)>) {
        cx.facts.day_recheck = f;
    }

    /// The host's: the system's clock or time zone was changed (WM_TIMECHANGE), so the day
    /// is looked at again on the next read rather than within the hour.
    pub fn clock_changed(cx: &mut Cx) {
        if let Some(f) = cx.facts.day_recheck {
            f(cx);
        }
        cx.bump_globals_epoch();
    }

    /// The host's: where the app keeps its files.
    pub fn set_files_dir(cx: &mut Cx, dir: &str) {
        cx.facts.files_dir = dir.to_string();
    }

    pub fn files_dir(cx: &Cx) -> &str {
        &cx.facts.files_dir
    }

    /// The host's: where the app may keep what it can rebuild (DIL's
    /// dil::platform::cache_dir); "" when the host said nothing.
    pub fn set_cache_dir(cx: &mut Cx, dir: &str) {
        cx.facts.cache_dir = dir.to_string();
    }

    pub fn cache_dir(cx: &Cx) -> &str {
        &cx.facts.cache_dir
    }

    /// The system's clock setting: 1 for 24-hour, 0 for 12-hour, -1 for not known.
    pub fn set_system_24_hour(cx: &mut Cx, on: i32) {
        cx.facts.system_24_hour = on.signum();
        // what Dil.locale().timeFormat() and Dil.formatTime() read
        rdil_text::date::set_system_24_hour(on.signum());
    }

    pub fn system_24_hour(cx: &Cx) -> i32 {
        cx.facts.system_24_hour
    }

    /// The host's: the user's menu delay (Windows' SPI_GETMENUSHOWDELAY), at most 5 s.
    pub fn set_menu_show_delay_ms(cx: &mut Cx, ms: i32) {
        cx.facts.menu_show_delay_ms = ms.clamp(0, 5000);
    }

    /// How long the pointer rests on a menu row before its submenu opens, or another
    /// row's closes (DIL's dil::menu_show_delay_ms): 400 unless a host said.
    pub fn menu_show_delay_ms(cx: &Cx) -> i32 {
        cx.facts.menu_show_delay_ms
    }

    /// A style asks for Fluent's own faces (DIL's dil::desktop::use_fluent_faces): the
    /// Windows host's font resolver reads it; elsewhere the platform's face stays.
    pub fn use_fluent_faces(cx: &mut Cx, on: bool) {
        cx.facts.fluent_faces = on;
    }

    pub fn fluent_faces(cx: &Cx) -> bool {
        cx.facts.fluent_faces
    }

    /// A host that shows another system's screen says which, so that `Dil.platform`
    /// answers as that system would, as far as can be known without one.
    pub fn set_os_override(cx: &mut Cx, os: Option<&'static str>) {
        cx.facts.os_override = os;
        if let Some(os) = os {
            cx.facts.shown = build_facts(os, "arm64"); // a phone's processor
        }
    }

    pub fn os_name(cx: &Cx) -> &'static str {
        cx.facts.os_override.unwrap_or(build_os())
    }

    pub fn is_mobile(cx: &Cx) -> bool {
        matches!(os_name(cx), "android" | "ios")
    }

    pub fn is_desktop(cx: &Cx) -> bool {
        !is_mobile(cx)
    }

    /// The host's: what the system says. Until then, what the build knows.
    pub fn set_system_info(cx: &mut Cx, info: SystemInfo) {
        cx.facts.system = info;
    }

    pub fn system_info(cx: &Cx) -> &SystemInfo {
        if cx.facts.os_override.is_some() { &cx.facts.shown } else { &cx.facts.system }
    }

    /// A touch's pulse, clamped to 1..80 ms; 0 or less does nothing.
    pub fn vibrate(cx: &mut Cx, ms: i32) {
        if ms <= 0 {
            return;
        }
        let ms = ms.min(80);
        cx.facts.last_vibrate_ms = ms;
        cx.facts.vibrate_count += 1;
        cx.facts.host.vibrate(ms);
    }

    pub fn last_vibrate_ms(cx: &Cx) -> i32 {
        cx.facts.last_vibrate_ms
    }

    pub fn vibrate_count(cx: &Cx) -> i32 {
        cx.facts.vibrate_count
    }

    /// Off, on, off, on ... in ms, repeated from `repeat_from` (-1: once).
    pub fn vibrate_pattern(cx: &mut Cx, ms: &[i32], repeat_from: i32) {
        if !ms.is_empty() {
            cx.facts.host.vibrate_pattern(ms, repeat_from);
        }
    }

    pub fn stop_vibration(cx: &mut Cx) {
        cx.facts.host.stop_vibration();
    }

    pub fn has_permission(cx: &Cx, name: &str) -> bool {
        cx.facts.host.has_permission(name)
    }

    pub fn request_permissions(cx: &mut Cx, names: &[String]) {
        if !names.is_empty() {
            cx.facts.host.request_permissions(names);
        }
    }

    pub fn permissions_version(cx: &Cx) -> u32 {
        cx.facts.permissions_version
    }

    /// The host's: something may have been granted or revoked.
    pub fn permissions_changed(cx: &mut Cx) {
        cx.facts.permissions_version = cx.facts.permissions_version.wrapping_add(1);
    }

    /// `StandardPaths.standardLocations(kind)`, kind StandardLocation number: the
    /// folders of that kind, the one to use first. Empty where none is known.
    pub fn standard_locations(cx: &Cx, kind: i32) -> Vec<String> {
        let hooked = cx.facts.host.standard_locations(kind);
        if !hooked.is_empty() {
            return hooked;
        }
        const DESKTOP: i32 = 0;
        const DOCUMENTS: i32 = 1;
        const MUSIC: i32 = 4;
        const MOVIES: i32 = 5;
        const PICTURES: i32 = 6;
        const TEMP: i32 = 7;
        const HOME: i32 = 8;
        const DOWNLOAD: i32 = 14;
        if cfg!(target_os = "android") {
            // the shared storage's folders, as this API names them
            let folder = match kind {
                DOCUMENTS => "Documents",
                MUSIC => "Music",
                MOVIES => "Movies",
                PICTURES => "Pictures",
                DOWNLOAD => "Download",
                _ => return Vec::new(),
            };
            return vec![format!("/storage/emulated/0/{folder}")];
        }
        let var = |name| std::env::var(name).ok().filter(|v| !v.is_empty());
        let Some(home) = var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }) else { return Vec::new() };
        let folder = match kind {
            DESKTOP => "Desktop",
            DOCUMENTS => "Documents",
            MUSIC => "Music",
            MOVIES => "Videos",
            PICTURES => "Pictures",
            DOWNLOAD => "Downloads",
            TEMP => return if cfg!(windows) { var("TEMP").into_iter().collect() } else { vec!["/tmp".into()] },
            HOME => return vec![home],
            _ => return Vec::new(),
        };
        let sep = if cfg!(windows) { '\\' } else { '/' };
        vec![format!("{home}{sep}{folder}")]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    #[test]
    fn the_defaults_are_a_phone() {
        let cx = Cx::manual();
        assert_eq!((metrics(&cx).width, metrics(&cx).height, orientation_name(&cx)), (360.0, 640.0, "portrait"));
        assert_eq!((version(&cx), app::version(&cx), clipboard::version(&cx), platform::permissions_version(&cx)), (1, 1, 1, 1));
        assert_eq!((app::state_name(&cx), platform::system_24_hour(&cx), font_scale(&cx)), ("active", -1, 1.0));
        assert!(platform::has_permission(&cx, "x"));
        assert_eq!(screens(&cx).len(), 1);
        assert_eq!(screen_of(&cx, None).width, 360.0);
    }

    #[test]
    fn a_version_moves_only_with_its_value() {
        let mut cx = Cx::manual();
        let same_again = *metrics(&cx);
        set_metrics(&mut cx, &same_again);
        assert_eq!(version(&cx), 1);
        let epoch = cx.globals_epoch();
        set_size(&mut cx, 800.0, 400.0);
        assert_eq!((version(&cx), orientation_name(&cx), keyboard_serial(&cx)), (2, "landscape", 0));
        assert_ne!(cx.globals_epoch(), epoch);
        set_keyboard(&mut cx, 100.0);
        set_keyboard(&mut cx, 100.0);
        assert_eq!((version(&cx), keyboard_serial(&cx), visible_height(&cx)), (3, 1, 300.0));
        set_insets(&mut cx, 0.0, 24.0, 0.0, 48.0);
        assert_eq!(visible_height(&cx), 276.0);
        set_font_scale(&mut cx, f32::NAN);
        assert_eq!(version(&cx), 4);
        set_app_font_scale(&mut cx, 10.0);
        set_font_scale(&mut cx, 1.5);
        assert_eq!(font_scale(&cx), 4.5);
        platform::set_top_gap_color(&mut cx, 0x00FF_FFFF);
        assert_eq!((platform::top_gap_color(&cx), version(&cx)), (0, 6));
        platform::set_full_screen(&mut cx, true);
        assert_eq!((platform::full_screen(&cx), version(&cx)), (true, 7));
    }

    #[test]
    fn dynamic_colors_count_their_changes() {
        let mut cx = Cx::manual();
        let mut c = DynamicColors::NONE;
        set_dynamic_colors(&mut cx, &c);
        assert_eq!((dynamic_colors(&cx).serial, version(&cx)), (0, 1));
        c.palettes[0][0] = 7;
        set_dynamic_colors(&mut cx, &c);
        set_dynamic_colors(&mut cx, &c);
        assert_eq!((dynamic_colors(&cx).serial, version(&cx)), (1, 2));
        c.light[0] = 9;
        set_dynamic_colors(&mut cx, &c);
        assert_eq!(dynamic_colors(&cx).serial, 2);
        set_dynamic_colors(&mut cx, &DynamicColors::NONE);
        assert_eq!((dynamic_colors(&cx).serial, version(&cx)), (0, 4));
    }

    #[test]
    fn accent_shades() {
        let mut cx = Cx::manual();
        assert_eq!(accent_shade(&cx, 0, 0), DEFAULT_ACCENT);
        assert_eq!(accent_shade(&cx, 0, 3), DEFAULT_PALETTE[0]);
        assert_eq!(accent_shade(&cx, 0, -9), DEFAULT_PALETTE[6]);
        // grey has no hue: lightness alone moves, 128/255 + (1 - 128/255) * 0.13
        assert_eq!(accent_shade(&cx, 0xFF80_8080, 1), 0xFF91_9191);
        set_accent_palette(&mut cx, [1, 2, 3, 0xFF11_2233, 5, 6, 7]);
        assert_eq!(accent_shade(&cx, 0x8011_2233, 1), 0x8000_0003);
    }

    #[test]
    fn windows_are_on_screens() {
        let mut cx = Cx::manual();
        let a = Info { name: "a".into(), avail_width: 100.0, avail_height: 50.0, ..Info::default() };
        let b = Info { name: "b".into(), avail_x: 100.0, avail_width: 200.0, avail_height: 80.0, ..Info::default() };
        set_screens(&mut cx, vec![a.clone(), b.clone()]);
        set_screens(&mut cx, vec![a, b]);
        assert_eq!(version(&cx), 2);
        let root = cx.tree.create(crate::item::Kind::Item(crate::Container::default()));
        assert_eq!(screen_of(&cx, Some(root)).name, "a");
        set_window_screen(&mut cx, root, 1);
        let s = screen_of(&cx, Some(root));
        assert_eq!((s.name.as_str(), s.desktop_available_width, s.desktop_available_height), ("b", 300.0, 80.0));
    }

    #[test]
    fn leaving_and_coming_back_is_counted() {
        let mut cx = Cx::manual();
        app::set_state(&mut cx, app::State::Inactive);
        app::set_state(&mut cx, app::State::Hidden);
        app::set_state(&mut cx, app::State::Suspended);
        app::set_state(&mut cx, app::State::Active);
        assert_eq!((app::activations(&cx), app::suspensions(&cx), app::version(&cx), app::active(&cx)), (1, 1, 5, true));
    }

    struct Clip(Rc<RefCell<(String, u32)>>);
    impl ClipboardHost for Clip {
        fn read_text(&mut self) -> Option<String> {
            let mut s = self.0.borrow_mut();
            s.1 += 1;
            Some(s.0.clone())
        }
        fn write_text(&mut self, text: &str) {
            self.0.borrow_mut().0 = text.into();
        }
    }

    #[test]
    fn the_clipboard_is_read_only_when_asked() {
        let mut cx = Cx::manual();
        clipboard::poll(&mut cx);
        assert_eq!(clipboard::version(&cx), 1); // no host: nothing to look at
        clipboard::set_text(&mut cx, "mine");
        assert_eq!((clipboard::text(&cx).as_str(), clipboard::version(&cx)), ("mine", 2));
        let system = Rc::new(RefCell::new(("theirs".to_string(), 0)));
        clipboard::set_host(&mut cx, Box::new(Clip(system.clone())));
        assert_eq!(system.borrow().1, 0);
        assert_eq!(clipboard::text(&cx), "theirs");
        assert_eq!(clipboard::text(&cx), "theirs");
        assert_eq!(system.borrow().1, 1);
        clipboard::set_text(&mut cx, "new");
        assert_eq!((system.borrow().0.as_str(), clipboard::text(&cx).as_str(), system.borrow().1), ("new", "new", 1));
        assert_eq!(clipboard::has_text_known(&cx), None);
        assert!(!clipboard::set_html(&mut cx, "<b>", "b"));
    }

    #[test]
    fn another_systems_screen_says_so() {
        let mut cx = Cx::manual();
        platform::set_system_info(&mut cx, SystemInfo { name: "N".into(), version: "1".into(), ..SystemInfo::default() });
        assert_eq!(platform::system_info(&cx).name, "N");
        platform::set_os_override(&mut cx, Some("ios"));
        let s = platform::system_info(&cx);
        assert_eq!((s.name.as_str(), s.product_type.as_str(), s.arch.as_str()), ("iOS", "ios", "arm64"));
        assert!(platform::is_mobile(&cx));
        platform::set_os_override(&mut cx, None);
        assert_eq!(platform::system_info(&cx).version, "1");
    }
}
