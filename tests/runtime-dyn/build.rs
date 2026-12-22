//! dyn_screen.dil (DIL's tests/runtime-dyn), compiled with the dynamic module (DYNAMIC).

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["dyn_screen.dil"], &rdilc::build::Options { modules: vec!["dynamic".into()], ..Default::default() });
}
