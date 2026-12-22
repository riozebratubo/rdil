// The app's .dil files compiled into OUT_DIR (with every control they reach), and its
// identity on each platform from its manifests (DIL's dil_app(); dil2rdil wrote this from
// CMakeLists.txt).
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(
        &["a11yguide.dil", "step1_bare.dil", "step2_named.dil", "step3_grouped.dil", "step4_keyboard.dil", "step5_sizes.dil", "step6_colour.dil", "step7_controls.dil", "player_button.dil", "volume_bar.dil"],
        &rdilc::build::Options {
            accessibility: true,
            ..Default::default()
        },
    );
    rdilc::build::windows_app();
    rdilc::build::android_app();
    rdilc::build::linux_app();
    rdilc::build::macos_app();
}
