//! The probe screen, with the controls it reaches and the reflection the tests read.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["windows_probe.dil"], &rdilc::build::Options { hooks: true, ..Default::default() });
}
