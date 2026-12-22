// fetch: the app's entry (DIL's main.cpp, converted by dil2rdil).
//
// dil_start() brings the platform up and calls the closure, as DIL's host calls
// dil_main(); run() builds the screen and does not return until the app is closed.

include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));
include!(concat!(env!("OUT_DIR"), "/dil_host_app.rs"));

mod app;

#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
fn main() -> std::process::ExitCode {
    dil_start(|app| {
        app.with_cx(|cx| {
            crate::app::STATE.with_borrow_mut(|state| state.dir = rdil_ui::screen::platform::files_dir(cx).to_string());
        });
        app.run_with::<fetch::Fetch>(move |cx: &mut rdil_ui::Cx| {
            crate::app::STATE.with_borrow_mut(|state| state.frames += 1);
        })
    })
}
