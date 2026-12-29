fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["rescaleprobe.dil"], &rdilc::build::Options::default());
    rdilc::build::windows_app();
}
