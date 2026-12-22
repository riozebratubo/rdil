//! DIL's menuprobe on rdil (see Cargo.toml).

#[cfg(target_os = "macos")]
mod app {
    include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));
    include!(concat!(env!("OUT_DIR"), "/dil_host_app.rs"));

    pub fn run() -> std::process::ExitCode {
        dil_start(|app| app.run::<menuprobe::Menuprobe>())
    }
}

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    app::run()
}

#[cfg(not(target_os = "macos"))]
fn main() {}
