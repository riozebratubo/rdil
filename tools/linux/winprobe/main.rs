//! The Linux host's window probe (see Cargo.toml).

#[cfg(target_os = "linux")]
mod app {
    include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));
    include!(concat!(env!("OUT_DIR"), "/dil_host_app.rs"));

    pub fn run() -> std::process::ExitCode {
        dil_start(|app| app.run::<winprobe::Winprobe>())
    }
}

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    app::run()
}

#[cfg(not(target_os = "linux"))]
fn main() {}
