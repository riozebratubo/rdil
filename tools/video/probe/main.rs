// videoprobe: a video in a window (Cargo.toml says how to run it).
//
// dil_start() brings the platform up and calls the closure, as DIL's host calls
// dil_main(); run() builds the screen and does not return until the app is closed.

include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));
include!(concat!(env!("OUT_DIR"), "/dil_host_app.rs"));

fn main() -> std::process::ExitCode {
    dil_start(|app| app.run::<videoprobe::VideoProbe>())
}

/// The video: $VIDEO_PROBE_FILE.
fn file() -> String {
    std::env::var("VIDEO_PROBE_FILE").unwrap_or_default()
}
