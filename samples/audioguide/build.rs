// The app's .dil files compiled into OUT_DIR (with every control they reach), and its
// identity on each platform from its manifests (DIL's dil_app(); dil2rdil wrote this from
// CMakeLists.txt).
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(
        &["ui/tapes.dil", "ui/studio.dil", "ui/pad.dil", "ui/pads_page.dil", "ui/music_page.dil", "ui/memos_page.dil", "ui/tone_page.dil"],
        &rdilc::build::Options {
            modules: vec!["audio".to_string()],
            ..Default::default()
        },
    );
    rdilc::build::windows_app();
    rdilc::build::android_app();
    rdilc::build::linux_app();
    rdilc::build::macos_app();
}
