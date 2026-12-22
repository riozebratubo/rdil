//! notify_screen.dil: DIL's cases/ok_builtins.dil (every builtin from a handler, the facts
//! from bindings) as a screen the suite drives.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["notify_screen.dil"], &rdilc::build::Options::default());
}
