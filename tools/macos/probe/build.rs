fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["macprobe.dil"], &rdilc::build::Options::default());
    rdilc::build::macos_app();
}
