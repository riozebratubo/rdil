fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["linuxprobe.dil"], &rdilc::build::Options::default());
    rdilc::build::linux_app();
}
