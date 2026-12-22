//! rdil-notify on Windows (DIL's dil_notify_win32.cpp): WinRT toasts through rdil-sys's
//! raw ABI.
//!
//! An unpackaged exe raises toasts under an AppUserModelID it registers itself
//! (HKCU\Software\Classes\AppUserModelId\DIL.<id>, the name the manifest gives), and a
//! toast's tap is a protocol launch -- "dil-<id>:tap?id=..&p=..&k=<key>" -- registered beside
//! it: the exe started with `--dil-notify-tap <uri>`, which hands the URI to the instance
//! already running (WM_COPYDATA 'DILN') or, with none, delivers it itself. A button of a
//! dil::alarm toast launches the same way with ":act?id=..&a=..&p=..". A scheduled one is a
//! ScheduledToastNotification; one that repeats is queued as its next occurrences.

use crate::{Backend, Channel, Notification, Tap, pct_decode, pct_encode, toast_xml};
use rdil_sys::win as w;
use rdil_sys::winrt::Toasts;
use rdil_ui::Cx;
use std::collections::BTreeSet;
use std::sync::Mutex;

/// What a tap handed over in WM_COPYDATA is marked with (DIL's kCopyDataTap, 'DILN').
pub const COPYDATA_TAP: usize = 0x4449_4C4E;

/// How many occurrences of a repeating one are queued ahead.
const REPEAT_AHEAD: usize = 32;

/// The value beside the protocol's registration that holds this install's key.
const KEY_VALUE: &str = "DilTapKey";

struct Ids {
    app_name: String,
    aumid: String,
    scheme: String,
    registered: bool,
    key: String,
}

static IDS: Mutex<Option<Ids>> = Mutex::new(None);

fn ids<R>(f: impl FnOnce(&mut Ids) -> R) -> Option<R> {
    IDS.lock().unwrap_or_else(|p| p.into_inner()).as_mut().map(f)
}

/// The app's id and name: the AUMID "DIL.<id>" and the protocol "dil-<id>" (lower case,
/// what a scheme may hold).
pub fn configure(app_id: &str, app_name: &str) {
    let id = if app_id.is_empty() { "app" } else { app_id };
    let name = if app_name.is_empty() { id } else { app_name };
    let scheme: String = "dil-".to_string() + &id.chars().map(|c| c.to_ascii_lowercase()).map(|c| if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.' { c } else { '-' }).collect::<String>();
    *IDS.lock().unwrap_or_else(|p| p.into_inner()) = Some(Ids { app_name: name.to_string(), aumid: format!("DIL.{id}"), scheme, registered: false, key: String::new() });
}

fn aumid() -> String {
    ids(|i| i.aumid.clone()).unwrap_or_default()
}

/// This install's key: read, or made and kept the first time. Any web page can open a URL
/// protocol, so a URI without it is dropped (a page does not know it). Empty only when the
/// system gave no random bytes and the registry took nothing.
pub fn tap_key() -> String {
    ids(|i| {
        if !i.key.is_empty() {
            return i.key.clone();
        }
        let sub = format!("Software\\Classes\\{}", i.scheme);
        if let Some(k) = w::reg_string(false, &sub, KEY_VALUE).filter(|k| !k.is_empty()) {
            i.key = k;
            return i.key.clone();
        }
        let mut raw = [0u8; 16];
        if !rdil_sys::random::fill(&mut raw) {
            return String::new();
        }
        let k: String = raw.iter().map(|b| format!("{b:02x}")).collect();
        if !w::reg_set_string(&sub, KEY_VALUE, &k) {
            return String::new();
        }
        i.key = k;
        i.key.clone()
    })
    .unwrap_or_default()
}

fn scheme() -> String {
    ids(|i| i.scheme.clone()).unwrap_or_default()
}

/// The URI a toast's tap launches.
pub fn tap_uri(id: i32, payload: &str) -> String {
    format!("{}:tap?id={id}&p={}&k={}", scheme(), pct_encode(payload), tap_key())
}

/// The URI a button of a dil::alarm toast launches.
pub fn action_uri(id: i32, action: &str, payload: &str) -> String {
    format!("{}:act?id={id}&a={}&p={}&k={}", scheme(), pct_encode(action), pct_encode(payload), tap_key())
}

pub fn escape_xml(s: &str) -> String {
    crate::xml_escape(s)
}

/// Once a process: the AUMID the shell shows toasts under, and the protocol a tap comes
/// back through (done before the first toast; [`unregister`] takes it out).
pub fn ensure_registered() {
    let Some((aumid, scheme, name)) = ids(|i| {
        let first = !i.registered;
        i.registered = true;
        first.then(|| (i.aumid.clone(), i.scheme.clone(), i.app_name.clone()))
    })
    .flatten() else {
        return;
    };
    let exe = w::exe_path();
    w::reg_set_string(&format!("Software\\Classes\\AppUserModelId\\{aumid}"), "DisplayName", &name);
    let proto = format!("Software\\Classes\\{scheme}");
    w::reg_set_string(&proto, "", &format!("URL:{name} notification"));
    w::reg_set_string(&proto, "URL Protocol", "");
    w::reg_set_string(&format!("{proto}\\shell\\open\\command"), "", &format!("\"{exe}\" --dil-notify-tap \"%1\""));
}

fn toasts() -> Toasts {
    ensure_registered();
    Toasts::new(&aumid())
}

/// A toast from its own XML under a tag and group of the caller's (`quiet` replaces one
/// already up without a popup): dil::alarm's.
pub fn show_toast_xml(xml: &str, tag: &str, group: &str, quiet: bool) -> bool {
    let r = toasts().show(xml, tag, group, quiet);
    if let Err(e) = r {
        rdil_core::log::error("dil.notify", &format!("show_toast_xml: {e:?}"));
    }
    r.is_ok()
}

pub fn remove_toast(tag: &str, group: &str) {
    toasts().remove(tag, group);
}

/// Takes the registration out again (the app's --unregister).
pub fn unregister() {
    if let Some((aumid, scheme)) = ids(|i| (i.aumid.clone(), i.scheme.clone())) {
        w::reg_delete_tree(&format!("Software\\Classes\\AppUserModelId\\{aumid}"));
        w::reg_delete_tree(&format!("Software\\Classes\\{scheme}"));
    }
}

/// What a URI's query says, parts decoded.
#[derive(Debug, Default, PartialEq)]
struct Parsed {
    kind: String,
    id: i32,
    payload: String,
    action: String,
    key: String,
}

fn parse_uri(uri: &str) -> Option<Parsed> {
    // "<scheme>:tap?id=<n>&p=<payload>&k=<key>" or "<scheme>:act?id=<n>&a=<action>&p=..&k=.."
    let q = uri.find('?')?;
    let kind = match uri.find(':') {
        Some(c) if c < q => uri[c + 1..q].to_string(),
        _ => "tap".into(),
    };
    // a shell may hand the URI with a trailing slash (or quote)
    let rest = uri[q + 1..].trim_end_matches(['/', '"']);
    let mut p = Parsed { kind, ..Parsed::default() };
    for kv in rest.split('&') {
        if let Some(v) = kv.strip_prefix("id=") {
            p.id = v.parse().unwrap_or(0);
        } else if let Some(v) = kv.strip_prefix("p=") {
            p.payload = pct_decode(v);
        } else if let Some(v) = kv.strip_prefix("a=") {
            p.action = pct_decode(v);
        } else if let Some(v) = kv.strip_prefix("k=") {
            p.key = v.to_string();
        }
    }
    Some(p)
}

type ActHook = fn(&mut Cx, i32, &str, &str);
static ACT_HOOK: Mutex<Option<ActHook>> = Mutex::new(None);

/// dil::alarm's: what a button of one of its toasts does (id, action, payload).
pub fn set_act_hook(hook: Option<ActHook>) {
    *ACT_HOOK.lock().unwrap_or_else(|p| p.into_inner()) = hook;
}

/// Whether `uri` carries this install's key (checked against `mine`).
fn keyed(p: &Parsed, mine: &str) -> bool {
    !mine.is_empty() && p.key == mine
}

/// The protocol URI a tap (or an alarm toast's button) launched the exe with: a tap to
/// Notification's taps, an action to dil::alarm. One without this install's key is dropped.
pub fn deliver_tap_uri(cx: &mut Cx, uri: &str) {
    let Some(p) = parse_uri(uri) else { return };
    if !keyed(&p, &tap_key()) {
        rdil_core::log::error("dil.notify", &format!("a {} URI without this install's key was ignored", p.kind));
        return;
    }
    if p.kind == "act" {
        rdil_core::log::info("dil.notify", &format!("alarm toast {}: button '{}'", p.id, p.action));
        let hook = *ACT_HOOK.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(h) = hook {
            h(cx, p.id, &p.action, &p.payload);
        }
        return;
    }
    rdil_core::log::info("dil.notify", &format!("toast {} tapped", p.id));
    rdil_ui::screen::notify::deliver(cx, Tap { id: p.id, payload: p.payload, source: "local".into() });
}

fn copied_tap(cx: &mut Cx, data: &[u8]) {
    let body = data.strip_suffix(&[0]).unwrap_or(data);
    deliver_tap_uri(cx, &String::from_utf8_lossy(body));
}

/// The launch's `--dil-notify-tap <uri>`, if it was one.
fn launched_by_tap() -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    args.iter().position(|a| a == "--dil-notify-tap").and_then(|i| args.get(i + 1)).cloned()
}

pub(crate) fn install(cx: &mut Cx) {
    let (id, name) = rdil_host_windows::app_info().map_or(("app", "DIL app"), |i| (i.id, i.name));
    configure(id, name);
    rdil_host_windows::add_copydata_hook(COPYDATA_TAP, copied_tap);
    rdil_ui::screen::notify::set_backend(cx, Some(Box::new(Win32 { shown: BTreeSet::new(), next_id: 0x7ff0_0000 })));
    let Some(uri) = launched_by_tap() else { return };
    // a toast's tap with the app already running: handed over, and this one goes
    if let Some(class) = rdil_host_windows::main_window_class() {
        let first = w::find_window(&class);
        if !first.is_null() {
            let mut data = uri.as_bytes().to_vec();
            data.push(0);
            w::send_copy_data(first, w::Hwnd::NULL, COPYDATA_TAP, &data);
            // a tap shows the app; a button's action leaves it as it is
            if !uri.contains(":act?") {
                if !w::is_visible(first) {
                    w::show_window(first, w::SW_SHOW);
                }
                if w::is_iconic(first) {
                    w::show_window(first, w::SW_RESTORE);
                }
                w::allow_set_foreground_any();
                w::set_foreground(first);
            }
            std::process::exit(0);
        }
    }
    // none running: a button of an alarm toast whose ring is over has nothing to act on
    if uri.contains(":act?") {
        std::process::exit(0);
    }
    deliver_tap_uri(cx, &uri);
}

struct Win32 {
    /// ids shown by this process: an update does not pop up again
    shown: BTreeSet<i32>,
    next_id: i32,
}

/// The shell's own switches: the global one and the app's, both on unless a value says
/// otherwise.
fn switches_allow(aumid: &str) -> bool {
    let base = "Software\\Microsoft\\Windows\\CurrentVersion\\Notifications\\Settings";
    if w::reg_dword(base, "NOC_GLOBAL_SETTING_TOASTS_ENABLED").unwrap_or(1) == 0 {
        return false;
    }
    w::reg_dword(&format!("{base}\\{aumid}"), "Enabled").unwrap_or(1) != 0
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

impl Backend for Win32 {
    fn create_channel(&mut self, _c: &Channel) {} // Windows has none

    fn show(&mut self, n: &Notification) -> i32 {
        let id = if n.id != 0 {
            n.id
        } else {
            self.next_id -= 1;
            self.next_id
        };
        let xml = toast_xml(n, &tap_uri(id, &n.payload));
        // an update of one already up replaces it quietly
        match toasts().show(&xml, &id.to_string(), "dil", self.shown.contains(&id)) {
            Ok(()) => {
                self.shown.insert(id);
                id
            }
            Err(e) => {
                rdil_core::log::error("dil.notify", &format!("show: {e:?}"));
                0
            }
        }
    }

    fn schedule(&mut self, n: &Notification, at_unix_ms: i64, repeat_ms: i64) -> i32 {
        let id = if n.id != 0 {
            n.id
        } else {
            self.next_id -= 1;
            self.next_id
        };
        let t = toasts();
        let wid = id.to_string();
        t.unschedule(&wid);
        let repeat = if repeat_ms > 0 { repeat_ms.max(60_000) } else { 0 };
        let at = at_unix_ms.max(now_ms() + 1000);
        let times: Vec<i64> = if repeat > 0 { (0..REPEAT_AHEAD as i64).map(|i| at + i * repeat).collect() } else { vec![at] };
        match t.schedule(&toast_xml(n, &tap_uri(id, &n.payload)), &wid, "dil", &times) {
            Ok(()) => id,
            Err(e) => {
                rdil_core::log::error("dil.notify", &format!("schedule: {e:?}"));
                0
            }
        }
    }

    fn cancel(&mut self, id: i32) {
        let t = toasts();
        t.unschedule(&id.to_string());
        t.remove(&id.to_string(), "dil");
        self.shown.remove(&id);
    }

    fn cancel_all(&mut self) {
        let t = toasts();
        t.unschedule("");
        t.clear();
        self.shown.clear();
    }

    fn permitted(&self) -> bool {
        let id = aumid();
        let Some(s) = toasts().setting() else { return false };
        // the user's global switch, or policy; the per-app answer is "disabled" for an app
        // the shell has never listed too (or none at all): its own switch under Settings
        // is what counts
        if s.is_some_and(|s| s != 0 && s != 1) {
            return false;
        }
        switches_allow(&id)
    }

    fn request_permission(&mut self) -> Option<&'static str> {
        // nothing to ask on Windows: the person's switch is in Settings, opened on the
        // notifications page when they are off
        if !self.permitted() {
            w::shell_open("ms-settings:notifications");
        }
        None
    }

    fn can_schedule_exact(&self) -> bool {
        true
    }

    fn open_exact_alarm_settings(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_uri_reads_back() {
        let p = parse_uri("dil-x:tap?id=12&p=open%3Afiles&k=abc/").expect("a uri");
        assert_eq!(p, Parsed { kind: "tap".into(), id: 12, payload: "open:files".into(), action: String::new(), key: "abc".into() });
        let a = parse_uri("dil-x:act?id=3&a=snooze&p=&k=k1\"").expect("a uri");
        assert_eq!((a.kind.as_str(), a.action.as_str(), a.key.as_str()), ("act", "snooze", "k1"));
        assert!(parse_uri("dil-x:tap").is_none());
        // only URIs with this install's key are delivered (DIL's TapKey case)
        assert!(keyed(&p, "abc"));
        assert!(!keyed(&p, "abd"));
        assert!(!keyed(&p, ""));
        let mut forged = p;
        forged.key.clear();
        assert!(!keyed(&forged, "abc"));
    }
}
