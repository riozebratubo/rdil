// notifywork: the app's entry (DIL's main.cpp, converted by dil2rdil).
//
// dil_start() brings the platform up and calls the closure, as DIL's host calls
// dil_main(); run() builds the screen and does not return until the app is closed.

include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));
include!(concat!(env!("OUT_DIR"), "/dil_host_app.rs"));

mod app;
mod cxx;

#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
fn main() -> std::process::ExitCode {
    crate::cxx::register_tasks();
    dil_start(|app| {
        crate::app::log("ui ", "started");
        app.with_cx(|cx| {
            rdil_notify::set_tap_hook(cx, Some(|_cx: &mut rdil_ui::Cx, t: &rdil_notify::Tap| {
                crate::app::log("ui ", &format!("tapped #{} ({}): {}", t.id, t.source, t.payload));
            }));
            rdil_work::set_download_hook(cx, Some(|_cx: &mut rdil_ui::Cx, s: &rdil_work::DownloadStatus| {
                crate::app::log("ui ", &format!("download #{} {} -> {}{}", s.id, crate::app::state_name(s.state.clone()), s.path, if s.error.is_empty() { String::new() } else { format!(" ({})", s.error) }));
            }));
        });
        app.run::<notifywork::NotifyWork>()
    })
}
