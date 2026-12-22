fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["sheetprobe.dil"], &rdilc::build::Options::default());
    rdilc::build::windows_app();
    rdilc::build::linux_app();
    rdilc::build::macos_app();
}
