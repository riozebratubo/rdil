// The debugger's screen (rdbg.dil and the controls it reaches) and its Windows, Linux and Mac identity.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["rdbg.dil"], &rdilc::build::Options { style: "fluent".into(), ..Default::default() });
    rdilc::build::windows_app();
    rdilc::build::linux_app();
    rdilc::build::macos_app();
}
