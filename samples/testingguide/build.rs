// The app's .dil files compiled into OUT_DIR (with every control they reach), and its
// identity on each platform from its manifests (DIL's dil_app(); dil2rdil wrote this from
// CMakeLists.txt).
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(
        &["splitter.dil"],
        &rdilc::build::Options {
            queries: vec!["bills.qry".to_string()],
            ..Default::default()
        },
    );
    rdilc::build::windows_app();
    rdilc::build::android_app();
    rdilc::build::linux_app();
    rdilc::build::macos_app();
}
