fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["winprobe.dil"], &rdilc::build::Options::default());
    rdilc::build::linux_app();
}
