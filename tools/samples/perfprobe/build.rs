fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["perfprobe.dil"], &rdilc::build::Options::default());
}
