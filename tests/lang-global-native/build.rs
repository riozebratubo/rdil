//! native_probe.dil (DIL's tests/lang-global-native).

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["native_probe.dil"], &rdilc::build::Options::default());
}
