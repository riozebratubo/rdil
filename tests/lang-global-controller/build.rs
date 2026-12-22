//! controller_probe.dil (DIL's tests/lang-global-controller).

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["controller_probe.dil"], &rdilc::build::Options::default());
}
