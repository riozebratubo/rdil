// The kinds probe as a window: what debugger and check_lines.py stop in.

include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));
include!(concat!(env!("OUT_DIR"), "/dil_host_app.rs"));

fn main() -> std::process::ExitCode {
    dil_start(|app| app.run::<kinds::Kinds>())
}
