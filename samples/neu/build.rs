// The neu style's showcase: samples/demo's controls gallery compiled with the neu style
// into OUT_DIR (with every control it reaches), and the app's identity on each platform
// from its manifests.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(
        &["neu.dil", "../demo/controls_gallery.dil"],
        &rdilc::build::Options {
            style: "neu".to_string(),
            ..Default::default()
        },
    );
    rdilc::build::windows_app();
    rdilc::build::android_app();
    rdilc::build::linux_app();
    rdilc::build::macos_app();
}
