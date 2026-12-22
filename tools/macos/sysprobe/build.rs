fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // SYSTEM_TRAY and TASKBAR_PROGRESS's modules; LINKS' scheme
    rdilc::build::app(&["sysprobe.dil"], &rdilc::build::Options { modules: vec!["taskbar".into(), "tray".into(), "inbound".into()], links: vec!["rdilsysprobe:".into()], ..Default::default() });
    rdilc::build::macos_app();
}
