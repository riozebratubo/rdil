//! me_later.dil.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["me_later.dil"], &rdilc::build::Options { hooks: true, ..Default::default() });
}
