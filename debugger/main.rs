// rdbg: the debugger for rdil apps (R15). The screen is rdbg.dil; the engine is src/.

include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));
include!(concat!(env!("OUT_DIR"), "/dil_host_app.rs"));

#[path = "src/dap.rs"]
mod dap;
#[path = "src/engine.rs"]
mod engine;
#[path = "src/inspect.rs"]
mod inspect;
#[path = "src/highlight.rs"]
mod highlight;

fn main() -> std::process::ExitCode {
    dil_start(|app| app.run::<rdbg::Rdbg>())
}
