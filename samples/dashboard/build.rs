// The app's .dil files compiled into OUT_DIR (with every control they reach), and its
// identity on each platform from its manifests (DIL's dil_app(); dil2rdil wrote this from
// CMakeLists.txt).
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(
        &["dashboard.dil", "stat_tile.dil"],
        &rdilc::build::Options {
            modules: vec!["dynamic".to_string()],
            dyn_components: vec!["StatTile".to_string(), "Button".to_string()],
            accessibility: true,
            ..Default::default()
        },
    );
    rdilc::build::windows_app();
    rdilc::build::android_app();
    rdilc::build::linux_app();
    rdilc::build::macos_app();
}
