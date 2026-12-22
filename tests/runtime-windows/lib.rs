//! The suite's probe screen (windows_probe.dil, DIL's tests/runtime-windows), as rdilc
//! wrote it with the controls it reaches.

#![allow(warnings, clippy::all)]

include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));

/// The face Texts and toasts are drawn with: the machine's Arial (Liberation Sans on
/// Linux; rdil-test has no bundled face yet), as the proof suite does.
pub fn install_font() {
    use rdil_render::font;
    if font::default_face() != font::FaceId::default() {
        return;
    }
    let regular = if cfg!(target_os = "linux") {
        font::load_file("/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf")
    } else if cfg!(target_os = "macos") {
        font::load_file("/System/Library/Fonts/Supplemental/Arial.ttf")
    } else {
        let dir = format!("{}\\Fonts\\", std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".to_string()));
        font::load_file(&format!("{dir}arial.ttf"))
    };
    font::register_face("Arial", 400, false, regular);
    font::set_default(regular, 16.0);
    font::set_default_family("Arial");
}
