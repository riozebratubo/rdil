// No screen of its own: the glue, and what the APK needs.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&[], &rdilc::build::Options::default());
    rdilc::build::android_app();
}
