//! The proof suite's screens, as rdilc wrote them (build.rs).

// generated code is not held to the workspace's lints
#[allow(warnings, clippy::all)]
pub mod harness_selftest {
    include!(concat!(env!("OUT_DIR"), "/harness-selftest.rs"));
}

#[allow(warnings, clippy::all)]
pub mod counter {
    include!(concat!(env!("OUT_DIR"), "/counter.rs"));
}

#[allow(warnings, clippy::all)]
pub mod content_to {
    include!(concat!(env!("OUT_DIR"), "/content_to.rs"));
}

#[allow(warnings, clippy::all)]
pub mod held_toggle {
    include!(concat!(env!("OUT_DIR"), "/held_toggle.rs"));
}

/// The face the suite's Texts are drawn with: the machine's Arial (Liberation Sans on
/// Linux), as the parity tools use. (rdil-test has no bundled face yet.)
pub fn install_font() {
    use rdil_render::font;
    if font::default_face() != font::FaceId::default() {
        return;
    }
    let regular = if cfg!(target_os = "android") {
        font::load_file("/system/fonts/Roboto-Regular.ttf")
    } else if cfg!(target_os = "linux") {
        // (metric-compatible with Arial, and on every desktop distribution)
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
