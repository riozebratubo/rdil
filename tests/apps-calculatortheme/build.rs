//! DIL's tests/apps-calculatortheme: drawer-swipe-probe.dil, and samples/calculatortheme's
//! own screen (as DIL's -App run built it), compiled in material with accessibility (the
//! app's keys are found by their accessible names) and hooks.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(
        &["drawer-swipe-probe.dil", "../../samples/calculatortheme/calculatortheme.dil"],
        &rdilc::build::Options { style: "material".into(), hooks: true, accessibility: true, ..Default::default() },
    );
}
