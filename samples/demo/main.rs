// demo: the app's entry (DIL's main.cpp, converted by dil2rdil).
//
// dil_start() brings the platform up and calls the closure, as DIL's host calls
// dil_main(); run() builds the screen and does not return until the app is closed.

include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));
include!(concat!(env!("OUT_DIR"), "/dil_host_app.rs"));

mod app;
mod cxx;
mod demo;

#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
fn main() -> std::process::ExitCode {
    dil_start(|app| {
        crate::demo::install_image_providers();
        app.run_with::<main_screen::MainScreen>(move |cx: &mut rdil_ui::Cx| {
            crate::app::STATE.with_borrow_mut(|state| state.frames += 1);
        })
    })
}
