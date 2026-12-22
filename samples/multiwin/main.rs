// DIL's samples/multiwin/main.cpp: the platform up, then the screen run.

include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));
include!(concat!(env!("OUT_DIR"), "/dil_host_app.rs"));

fn main() -> std::process::ExitCode {
    dil_start(|app| app.run::<multiwin::MultiWin>())
}
