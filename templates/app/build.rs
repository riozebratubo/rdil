// The app's .dil files compiled into OUT_DIR (with every control they reach), and its
// identity on each platform from its manifests.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["blank.dil"], &rdilc::build::Options::default());
    rdilc::build::windows_app();
    rdilc::build::android_app();
    rdilc::build::linux_app();
    rdilc::build::macos_app();
}
