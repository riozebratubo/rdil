//! fast-test.dil (DIL's tests/runtime-fast-frames).

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["fast-test.dil"], &rdilc::build::Options { hooks: true, ..Default::default() });
}
