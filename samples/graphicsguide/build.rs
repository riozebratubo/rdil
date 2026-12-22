// The app's .dil files compiled into OUT_DIR (with every control they reach), and its
// identity on each platform from its manifests (DIL's dil_app(); dil2rdil wrote this from
// CMakeLists.txt).
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(
        &["ui/guide.dil", "ui/step1_bars.dil", "ui/step2_motion.dil", "ui/step3_line.dil", "ui/step4_handles.dil", "ui/step5_canvas.dil", "ui/chartview.dil", "ui/step6_painted.dil", "ui/step7_layers.dil", "ui/step8_shader.dil", "ui/step9_flip.dil"],
        &rdilc::build::Options::default(),
    );
    rdilc::build::windows_app();
    rdilc::build::android_app();
    rdilc::build::linux_app();
    rdilc::build::macos_app();
}
