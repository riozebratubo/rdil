// The app's .dil files compiled into OUT_DIR (with every control they reach), and its
// Windows identity from WindowsManifest.json, or what its APK needs, or its Linux or Mac identity (DIL's dil_app()).
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["multiwin.dil"], &rdilc::build::Options { ..Default::default() });
    rdilc::build::windows_app();
    rdilc::build::android_app();
    rdilc::build::linux_app();
    rdilc::build::macos_app();
}
