// The kinds probe compiled with its .dilmap (a debug build writes one by itself).
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["kinds/kinds.dil"], &rdilc::build::Options { debug_lines: true, ..Default::default() });
    rdilc::build::windows_app();
    rdilc::build::linux_app();
    rdilc::build::macos_app();
}
