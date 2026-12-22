// What the probe's buttons do: the Android host's own functions, each result logged under
// "RdilTest". On another platform a button says there is nothing to ask.

include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));
include!(concat!(env!("OUT_DIR"), "/dil_host_app.rs"));

pub mod probe {
    use rdil_ui::Cx;

    pub fn log(line: &str) {
        rdil_core::log::info("RdilTest", line);
    }

    /// A list as text: a release build prints nothing for `{:?}` (-Zfmt-debug=none).
    #[cfg(target_os = "android")]
    fn list<T: std::fmt::Display>(v: &[T]) -> String {
        format!("[{}]", v.iter().map(|s| format!("\"{s}\"")).collect::<Vec<_>>().join(", "))
    }

    #[cfg(not(target_os = "android"))]
    pub fn act(_: &mut Cx, name: &str) {
        log(&format!("{name}: not here"));
    }

    #[cfg(target_os = "android")]
    pub fn act(cx: &mut Cx, name: &str) {
        use rdil::host::{activity, intents, permissions, pick, platform as host};
        use rdil_ui::screen::{clipboard, platform};
        let files = activity::files_dir();
        let made = |leaf: &str, text: &str| {
            let _ = std::fs::write(format!("{files}/{leaf}"), text);
            leaf.to_string()
        };
        let said = |r: &pick::DocResult| format!("ok {} name \"{}\" error \"{}\" bytes {}", r.ok, r.display_name, r.error, std::fs::metadata(&r.path).map_or(0, |m| m.len()));
        match name {
            "info" => {
                let s = platform::system_info(cx).clone();
                log(&format!("info: {} | {} {} | {} | {} | sdk {} | {}", s.name, s.manufacturer, s.model, s.arch, s.name, s.api_level, s.host_name));
                log(&format!("dirs: {} | {} | {}", files, activity::cache_dir(), activity::external_dir()));
                log(&format!("package: {} locales {} os {}", activity::package_id(), list(&rdil::host::config::locales()), platform::os_name(cx)));
            }
            "power" => {
                let p = host::power();
                log(&format!("power: known {} plugged {} level {}", p.known, p.plugged, p.level));
            }
            "copy" => {
                clipboard::set_text(cx, "olá 🙂 from rdil");
                log("copy: done");
            }
            "paste" => {
                clipboard::poll(cx);
                log(&format!("paste: \"{}\" formats {}", clipboard::text(cx), list(&clipboard::formats(cx))));
            }
            "html" => {
                let ok = clipboard::set_html(cx, "<b>bold</b> ação", "bold ação");
                log(&format!("html: {ok} \"{}\" plain {}", clipboard::html(cx), clipboard::data(cx, "text/plain").len()));
            }
            "image" => {
                let dot = rdil::host::activity::with_context(|_, _| ()).map(|()| format!("{files}/dot.png")).unwrap_or_default();
                if let Some(b) = asset("pics/dot.png") {
                    let _ = std::fs::write(&dot, b);
                }
                let ok = clipboard::set_image(cx, &dot);
                clipboard::poll(cx);
                log(&format!("image: {ok} has {} read \"{}\"", clipboard::has_image(cx), clipboard::image(cx)));
            }
            "files" => {
                let a = format!("{files}/{}", made("one.txt", "one"));
                let b = format!("{}/two.txt", activity::cache_dir());
                let _ = std::fs::write(&b, "two!");
                let ok = clipboard::set_files(cx, &[a, b]);
                let back: Vec<String> = clipboard::files(cx).iter().map(|f| format!("{}={}", f.rsplit('/').next().unwrap_or(""), std::fs::read_to_string(f).unwrap_or_default())).collect();
                log(&format!("files: {ok} {}", list(&back)));
            }
            "data" => {
                let ok = clipboard::set_data(cx, "application/x-rdil", b"\x00\x01bytes");
                log(&format!("data: {ok} {} formats {}", list(&clipboard::data(cx, "application/x-rdil")), list(&clipboard::formats(cx))));
            }
            "share" => log(&format!("share: {}", intents::share_text("shared from rdil 🙂", "Share it"))),
            "share2" => {
                let (a, b) = (made("one.txt", "one"), made("two words.txt", "two"));
                log(&format!("share2: {}", intents::share_files(&[a, b], "text/plain", "", "")));
            }
            "openwith" => log(&format!("openwith: {}", intents::open_file(&made("one.txt", "one"), "text/plain", None))),
            "handlers" => {
                let h = intents::query_handlers("text/plain");
                let again = h.first().map(|h| intents::handler_label(&h.package, &h.activity) == h.label);
                log(&format!("handlers: {} same label {} gone \"{}\"", h.len(), again == Some(true), intents::handler_label("no.such.app", "no.Activity")));
            }
            "pick" => log(&format!("pick: asked {}", pick::open_document(&[], "", move |_, r| log(&format!("picked: {}", said(&r)))))),
            "pickmany" => log(&format!("pickmany: asked {}", pick::open_documents(&[], move |_, r| log(&format!("picked many: {}", said(&r)))))),
            "save" => {
                let source = format!("{files}/{}", made("one.txt", "one"));
                log(&format!("save: asked {}", pick::create_document("from rdil.txt", "text/plain", &source, move |_, r| log(&format!("saved: {}", said(&r))))));
            }
            "folder" => log(&format!("folder: asked {}", pick::open_document_tree("", &[], move |_, r| log(&format!("folder picked: {}", said(&r)))))),
            "camera" => log(&format!("camera: asked {}", pick::capture_photo("shots/photo.jpg", move |_, r| log(&format!("photo: {}", said(&r)))))),
            "permit" => {
                permissions::request_permissions(cx, &["android.permission.CAMERA".into()], |_, ok| log(&format!("permit: all granted {ok}")));
                log("permit: asked");
            }
            "buzz" => {
                platform::vibrate(cx, 30);
                log("buzz: done");
            }
            "awake" => {
                let on = !platform::keep_awake(cx);
                platform::set_keep_awake(cx, on);
                log(&format!("awake: wanted {on} held {}", activity::keep_awake()));
            }
            "nonav" => {
                let on = !platform::hide_navigation(cx);
                platform::set_hide_navigation(cx, on);
                log(&format!("nonav: {on}"));
            }
            "url" => log(&format!("url: {}", rdil_ui::screen::url::open_external(cx, "nosuchscheme:thing"))),
            "quit" => rdil::host::quit(),
            _ => log(&format!("{name}: ?")),
        }
    }

    #[cfg(target_os = "android")]
    fn asset(path: &str) -> Option<Vec<u8>> {
        rdil::host::read_asset(path)
    }
}

fn main() -> std::process::ExitCode {
    dil_start(|app| app.run::<hostprobe::Hostprobe>())
}
