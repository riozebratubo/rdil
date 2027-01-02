// The settings, the database, the theme and the app font are started before the first frame by
// app_bridge::ensure(). The window, its icon and the font file (Cargo.toml) are rdil's to do.

include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));
include!(concat!(env!("OUT_DIR"), "/dil_host_app.rs"));

#[path = "src/app_bridge.rs"]
mod app_bridge;
#[path = "src/database.rs"]
mod database;
#[path = "src/settings.rs"]
mod settings;

fn main() -> std::process::ExitCode {
    dil_start(|app| {
        app.with_cx(app_bridge::ensure);
        app.run::<main::Main>()
    })
}
