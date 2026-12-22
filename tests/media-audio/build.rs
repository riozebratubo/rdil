//! audio_element.dil: DIL's tests/media-audio screen, with the audio module's controls.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["audio_element.dil"], &rdilc::build::Options { modules: vec!["audio".into()], ..Default::default() });
}
