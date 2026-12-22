// DIL's samples/openprobe/main.cpp: a file handed to the app -- a double-click in
// Explorer, "Open with", a second launch with a path -- reaches the hook on the frame
// thread. Here it is only logged; an app's opens the book.

include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));
include!(concat!(env!("OUT_DIR"), "/dil_host_app.rs"));

fn on_open(_cx: &mut rdil_ui::Cx, path: &str) {
    rdil_core::log::info("openprobe", &format!("asked to open {path}"));
}

fn main() -> std::process::ExitCode {
    dil_start(|app| {
        app.with_cx(|cx| rdil_ui::screen::platform::set_open_file_hook(cx, Some(on_open)));
        app.run::<openprobe::OpenProbe>()
    })
}
