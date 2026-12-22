// The app's .dil files compiled into OUT_DIR (with every control they reach), and its
// identity on each platform from its manifests (DIL's dil_app(); dil2rdil wrote this from
// CMakeLists.txt).
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(
        &["ui/main.dil", "ui/globals.dil", "ui/common.dil", "ui/where_page.dil", "ui/form_page.dil", "ui/presets_page.dil", "ui/twoway_page.dil", "ui/lists_page.dil", "ui/detail_page.dil", "ui/loading_page.dil", "ui/undo_page.dil", "ui/settings_page.dil", "ui/watch_page.dil"],
        &rdilc::build::Options {
            requests: vec!["stateguide.req".to_string()],
            routes: vec!["ui/stateguide.nav".to_string()],
            ..Default::default()
        },
    );
    rdilc::build::windows_app();
    rdilc::build::android_app();
    rdilc::build::linux_app();
    rdilc::build::macos_app();
}
