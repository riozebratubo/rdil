//! signals_probe.dil (DIL's tests/runtime-signals), compiled with the hooks a SignalSpy
//! attaches through.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["signals_probe.dil", "handlers_probe.dil"], &rdilc::build::Options { hooks: true, ..Default::default() });
}
