//! The notes exporter's back end (DIL's exporter.h and exporter.cpp): writing an export,
//! reading a file the system hands over, sharing, and a token kept sealed with the platform's
//! secret store. The screen reaches it through native functions (targetsguide.dil).

use rdil_ui::Cx;
use rdil_ui::screen::platform;

const TOKEN_KEY: &str = "notesexporter.token";

fn write_all(path: &str, bytes: &[u8]) -> bool {
    std::fs::write(path, bytes).is_ok()
}

fn token_path(cx: &mut Cx) -> String {
    format!("{}/token.sealed", platform::files_dir(cx))
}

// What a file the system asks the app to open goes to: the screen's closure, which reaches
// the screen through the context it is given.
thread_local! {
    static OPEN: std::cell::RefCell<Option<Box<dyn FnMut(&mut Cx, &str)>>> = std::cell::RefCell::new(None);
}

fn open_hook(cx: &mut Cx, path: &str) {
    // (taken out while it runs: it may set another)
    let Some(mut f) = OPEN.with_borrow_mut(Option::take) else { return };
    f(cx, path);
    OPEN.with_borrow_mut(|g| {
        if g.is_none() {
            *g = Some(f);
        }
    });
}

pub fn write_export(cx: &mut Cx, name: &str, text: &str) -> String {
    let dir = format!("{}/exports", platform::files_dir(cx));
    let _ = std::fs::create_dir_all(&dir);
    let path = format!("{dir}/{name}");
    if write_all(&path, text.as_bytes()) { path } else { String::new() }
}

pub fn read_text(path: &str) -> String {
    // (the bytes as they are: a sealed token is not text)
    std::fs::read(path).map(|b| String::from_utf8(b).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())).unwrap_or_default()
}

pub fn share_export(cx: &mut Cx, name: &str, text: &str) -> bool {
    if write_export(cx, name, text).is_empty() {
        return false;
    }
    // relative to files_dir(): the FileProvider hands it out as content://
    platform::share_file(cx, &format!("exports/{name}"), "text/plain", "Share the note")
}

pub fn share_text(cx: &mut Cx, text: &str) -> bool {
    platform::share_text(cx, text, "")
}

pub fn secrets_available() -> bool {
    rdil_secret::available()
}

pub fn save_token(cx: &mut Cx, token: &str) -> bool {
    let path = token_path(cx);
    if token.is_empty() {
        // gone, or never there
        return std::fs::remove_file(&path).is_ok() || !std::path::Path::new(&path).exists();
    }
    let Some(sealed) = rdil_secret::seal(TOKEN_KEY, token.as_bytes()) else { return false };
    write_all(&path, &sealed)
}

pub fn load_token(cx: &mut Cx) -> String {
    let sealed = std::fs::read(token_path(cx)).unwrap_or_default();
    // A blob that no longer opens (Android: the app's data was cleared, or the keystore
    // reset) is "ask again", never corruption.
    if sealed.is_empty() {
        return String::new();
    }
    rdil_secret::open(TOKEN_KEY, &sealed).and_then(|p| String::from_utf8(p).ok()).unwrap_or_default()
}

// The platform's hook takes a plain function, so the closure waits here behind it.
pub fn on_open_file(cx: &mut Cx, f: Box<dyn FnMut(&mut Cx, &str)>) {
    OPEN.with_borrow_mut(|g| *g = Some(f));
    platform::set_open_file_hook(cx, Some(open_hook));
}
