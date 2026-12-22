//! The two screens, compiled as a REGEX app (dilc --regex) without REGEX_UNICODE.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["regex_screen.dil", "regex2_screen.dil"], &rdilc::build::Options { regex: true, ..Default::default() });
}
