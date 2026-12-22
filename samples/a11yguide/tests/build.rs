//! The guide's screens, compiled as DIL's a11yguide-test.ps1 does: with accessibility (the
//! screens and every control keep their Accessible.*, as DIL's `--accessibility`), and with
//! the hooks a test calls a screen's functions through.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(
        &["../step1_bare.dil", "../step3_grouped.dil", "../step7_controls.dil", "../player_button.dil", "../volume_bar.dil"],
        &rdilc::build::Options { accessibility: true, hooks: true, ..Default::default() },
    );
}
