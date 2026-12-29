//! json_struct_probe.dil (DIL's tests/runtime-json-struct).

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["json_struct_probe.dil"], &rdilc::build::Options::default());
}
