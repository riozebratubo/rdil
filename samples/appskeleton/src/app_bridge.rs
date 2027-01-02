//! Between the Rust services and the screens: what the `App` global (ui/globals.dil) calls, and
//! [`ensure`], which starts the settings, the database and the theme and sets the app font.
//!
//! main.rs calls ensure() before the first frame. The preview does not run it: there the first
//! setting a screen reads opens the database, and the theme is the one globals.dil starts with.

use crate::globals::{App, ThemeValue, UI};
use crate::{database, settings};
use rdil_ui::{Color, Cx};
use std::cell::Cell;

thread_local! {
    static OPENED: Cell<bool> = const { Cell::new(false) };
}

/// The theme presets: the toolbar foreground, its background in the dark and the light theme, and
/// the Material accent, each 0xRRGGBB.
struct Preset {
    primary: u32,
    dark_bg: u32,
    light_bg: u32,
    accent: u32,
}

const fn same(c: u32) -> Preset {
    Preset { primary: 0xFFFFFF, dark_bg: c, light_bg: c, accent: c }
}

const PRESETS: [Preset; 8] = [
    same(0x607D8B), // blue grey
    same(0x673AB7), // deep purple
    same(0x009688), // teal
    same(0xFF5722), // deep orange
    same(0xE91E63), // pink
    same(0xFF8F00), // amber
    same(0x795548), // brown
    same(0x388E3C), // green
];

fn rgb(c: u32) -> Color {
    Color::rgba((c >> 16) as u8, (c >> 8) as u8, c as u8, 255)
}

/// The theme the stored theme_type and theme_preset say, published as App.theme.
fn publish_theme(cx: &mut Cx) {
    let preset = settings::int_value("theme_preset", 1).clamp(0, PRESETS.len() as i32 - 1);
    let dark = settings::value("theme_type") != "light";
    let p = &PRESETS[preset as usize];
    let theme = ThemeValue {
        r#type: if dark { "dark" } else { "light" }.to_string(),
        primary_color: rgb(p.primary),
        primary_bg_color: rgb(if dark { p.dark_bg } else { p.light_bg }),
        material_accent: rgb(p.accent),
    };
    App::set_theme(cx, theme);
    App::set_theme_preset_index(cx, preset);
}

/// The database and the settings, once: what a screen that only reads may start.
fn open(cx: &Cx) {
    if !OPENED.replace(true) {
        database::open(&format!("{}/appskeleton.db", rdil_ui::screen::platform::files_dir(cx)));
        settings::load();
    }
}

/// Everything the app starts with. Called once, by main.rs.
pub fn ensure(cx: &mut Cx) {
    open(cx);
    publish_theme(cx);

    // The app font: the face the build bundled, at the stored size, for every plain Text.
    let size = settings::int_value("app_font_size", 17);
    rdil_render::font::set_app_font("Open Sans", size as f32);
    UI::set_font_size(cx, size);
}

pub fn setting(cx: &Cx, name: &str) -> String {
    open(cx);
    settings::value(name)
}

pub fn setting_is_true(cx: &Cx, name: &str) -> bool {
    open(cx);
    settings::is_true(name)
}

pub fn setting_int(cx: &Cx, name: &str) -> i32 {
    open(cx);
    settings::int_value(name, 0)
}

pub fn save_setting(cx: &mut Cx, name: &str, value: &str) -> bool {
    open(cx);
    let saved = settings::save(name, value);
    if saved {
        App::set_settings_revision(cx, settings::revision());
    }
    saved
}

pub fn set_theme_type(cx: &mut Cx, kind: &str) {
    save_setting(cx, "theme_type", if kind == "light" { "light" } else { "dark" });
    publish_theme(cx);
}

pub fn apply_theme_preset(cx: &mut Cx, index: i32) {
    if (0..PRESETS.len() as i32).contains(&index) {
        save_setting(cx, "theme_preset", &index.to_string());
        publish_theme(cx);
    }
}

/// Copies a file over the one at `to`, which may be a file:// URL.
pub fn copy_file_to(from: &str, to: &str) -> bool {
    let prefix = if cfg!(windows) { "file:///" } else { "file://" };
    std::fs::copy(from, to.strip_prefix(prefix).unwrap_or(to)).is_ok()
}
