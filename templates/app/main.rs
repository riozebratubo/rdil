// The app's entry: dil_start() brings the platform up and calls the closure; run() builds
// the screen called Blank (in blank.dil, so the module blank) and returns when the app is
// closed.

include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));
include!(concat!(env!("OUT_DIR"), "/dil_host_app.rs"));

fn main() -> std::process::ExitCode {
    dil_start(|app| app.run::<blank::Blank>())
}
