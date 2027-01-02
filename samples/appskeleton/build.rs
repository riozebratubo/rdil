// Compiles the screens, and gives the app its name, id and icon on each platform from the manifests.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // what the settings page shows after the version: "+g" and the git tree's short revision
    let rev = std::process::Command::new("git").args(["rev-parse", "--short", "HEAD"]).output();
    let rev = rev.ok().filter(|o| o.status.success()).map(|o| format!("+g{}", String::from_utf8_lossy(&o.stdout).trim()));
    println!("cargo:rustc-env=APP_REVISION={}", rev.unwrap_or_default());

    rdilc::build::app(
        &["ui/main.dil", "ui/globals.dil", "ui/toast.dil", "ui/toolbar.dil", "ui/settings_switch.dil", "ui/settings_screen.dil"],
        &rdilc::build::Options {
            // every statement the app's SQLite file runs (src/database.rs calls them)
            queries: vec!["src/skeleton.qry".to_string()],
            // the settings page, a route
            routes: vec!["ui/app.nav".to_string()],
            // the screens write their colours alpha first ("#FF607D8B")
            argb_colors: true,
            style: "material2".to_string(),
            ..Default::default()
        },
    );
    rdilc::build::windows_app();
    rdilc::build::android_app();
    rdilc::build::linux_app();
    rdilc::build::macos_app();
}
