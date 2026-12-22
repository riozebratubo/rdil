// The app's .dil files compiled into OUT_DIR (with every control they reach), and its
// identity on each platform from its manifests (DIL's dil_app(); dil2rdil wrote this from
// CMakeLists.txt).
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(
        &["ui/habits.dil", "ui/globals.dil", "ui/habit_row.dil", "ui/habit_page.dil", "ui/settings_page.dil"],
        &rdilc::build::Options {
            requests: vec!["src/quotes.req".to_string()],
            queries: vec!["src/habits.qry".to_string()],
            routes: vec!["ui/routes.nav".to_string()],
            accessibility: true,
            ..Default::default()
        },
    );
    rdilc::build::windows_app();
    rdilc::build::android_app();
    rdilc::build::linux_app();
    rdilc::build::macos_app();
}
