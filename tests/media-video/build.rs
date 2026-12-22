//! video_element.dil: a screen holding a Video element.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["video_element.dil"], &rdilc::build::Options { hooks: true, ..Default::default() });
}
