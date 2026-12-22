//! process_screen.dil: a Process element the suite drives; taskbar_screen.dil: every
//! Dil.taskbarProgress call; tray_screen.dil: a SystemTrayIcon.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // TASKBAR_PROGRESS's module for Dil.taskbarProgress, SYSTEM_TRAY's for SystemTrayIcon
    rdilc::build::app(&["process_screen.dil", "taskbar_screen.dil", "tray_screen.dil"], &rdilc::build::Options { modules: vec!["taskbar".into(), "tray".into()], ..Default::default() });
}
