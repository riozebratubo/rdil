// The app's .dil files compiled into OUT_DIR (with every control they reach), and its
// identity on each platform from its manifests (DIL's dil_app(); dil2rdil wrote this from
// CMakeLists.txt).
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(
        &["animation_guide.dil", "fade_card.dil", "spring_card.dil", "swipe_card.dil", "page_flow.dil", "list_motion.dil"],
        &rdilc::build::Options::default(),
    );
    rdilc::build::windows_app();
    rdilc::build::android_app();
    rdilc::build::linux_app();
    rdilc::build::macos_app();
}
