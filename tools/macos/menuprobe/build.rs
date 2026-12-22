fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["menuprobe.dil"], &rdilc::build::Options::default());
    rdilc::build::macos_app();
}
