// The probe's screen and what its APK needs.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["hostprobe.dil"], &rdilc::build::Options::default());
    rdilc::build::windows_app();
    rdilc::build::android_app();
    rdilc::build::linux_app();
    rdilc::build::macos_app();
}
