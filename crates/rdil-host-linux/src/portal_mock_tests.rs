//! The portals against a MOCK org.freedesktop.portal.Desktop on a private dbus-daemon: the
//! portal half of DIL's dil/platform/test/linux/linux_services_test.cpp (its keyring half is
//! rdil-secret's tests/secret.rs; its pure helpers are the unit tests beside each helper).
//! Not ported: open_local_file (rdil's portal has none), the keep-awake
//! reason (rdil's is fixed), and the second launch's activation token (setting the
//! environment is `unsafe` in Rust 2024; the token's path is the same as the files').
//! DIL's LinuxReal cases (the machine's own session bus) are not here: tools/linux/
//! portal-test.sh checks the real portals inside the private session.

use super::{Notice, Services, Theme};
use rdil_dbus::private_bus::PrivateBus as Daemon;
use rdil_dbus::{Connection, Kind, Message, NAME_DO_NOT_QUEUE, NAME_PRIMARY_OWNER, Value};
use rdil_ui::pick::{FileFilter, OpenRequest, PickResult, SaveRequest};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const DESKTOP: &str = "/org/freedesktop/portal/desktop";
const INHIBIT_HANDLE: &str = "/org/freedesktop/portal/desktop/request/inh/1";

#[derive(Default)]
struct State {
    /// "Interface.Member arg" of each call
    calls: Vec<String>,
    /// "ns|key" -> value
    settings: BTreeMap<String, Value>,
    /// what a file dialog "returns", and its response code
    chooser_uri: String,
    chooser_code: u32,
    last_parent: String,
    last_title: String,
    last_current_name: String,
    last_has_filters: bool,
    /// signals the test asks the mock to send
    outbox: Vec<Message>,
}

impl State {
    fn count(&self, prefix: &str) -> usize {
        self.calls.iter().filter(|c| c.starts_with(prefix)).count()
    }
}

struct Mock {
    state: Arc<Mutex<State>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Mock {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn handle_for(sender: &str, token: &str) -> String {
    format!("{DESKTOP}/request/{}/{token}", sender.trim_start_matches(':').replace('.', "_"))
}

fn answer(s: &mut State, m: &Message, conn: &mut Connection) -> Result<Vec<Value>, String> {
    let i = m.interface.as_str();
    let arg = |n: usize| m.body.get(n).and_then(Value::str).unwrap_or("").to_string();
    if m.path == INHIBIT_HANDLE {
        s.calls.push(format!("Request.{}", m.member));
        return Ok(Vec::new());
    }
    match (i, m.member.as_str()) {
        ("org.freedesktop.portal.Settings", "Read") => {
            let v = s.settings.get(&format!("{}|{}", arg(0), arg(1))).cloned().ok_or("no such setting")?;
            // Read wraps the value twice
            Ok(vec![Value::variant(Value::variant(v))])
        }
        ("org.freedesktop.portal.FileChooser" | "org.freedesktop.portal.OpenURI", member) => {
            let opts = m.body.last().cloned().unwrap_or(Value::Array("{sv}".into(), Vec::new()));
            let handle = handle_for(&m.sender, opts.get("handle_token").and_then(Value::str).unwrap_or("x"));
            s.calls.push(format!("{}.{member} {}", &i[i.rfind('.').map_or(0, |d| d + 1)..], arg(1)));
            let mut code = 0;
            let mut results = Vec::new();
            if i.ends_with("FileChooser") {
                s.last_parent = arg(0);
                s.last_title = arg(1);
                s.last_current_name = opts.get("current_name").and_then(Value::str).unwrap_or("").to_string();
                s.last_has_filters = opts.get("filters").is_some();
                code = s.chooser_code;
                if code == 0 {
                    results.push(("uris", Value::strings(std::slice::from_ref(&s.chooser_uri))));
                }
            }
            // the signal first, then the reply: a client must not depend on the order
            let mut sig = Message::signal(&handle, "org.freedesktop.portal.Request", "Response", vec![Value::U32(code), Value::dict(results)]);
            sig.destination = m.sender.clone();
            conn.send(sig);
            Ok(vec![Value::Path(handle)])
        }
        ("org.freedesktop.portal.Inhibit", "Inhibit") => {
            let reason = m.body.get(2).and_then(|o| o.get("reason")).and_then(Value::str).unwrap_or("").to_string();
            let flags = m.body.get(1).and_then(Value::uint).unwrap_or(0);
            s.calls.push(format!("Inhibit {reason} flags={flags}"));
            Ok(vec![Value::Path(INHIBIT_HANDLE.into())])
        }
        _ => Err(format!("{i}.{}", m.member)),
    }
}

impl Mock {
    fn start(address: &str, settings: BTreeMap<String, Value>) -> Option<Mock> {
        let mut conn = Connection::open(address).ok()?;
        if conn.request_name("org.freedesktop.portal.Desktop", NAME_DO_NOT_QUEUE) != NAME_PRIMARY_OWNER {
            return None;
        }
        let state = Arc::new(Mutex::new(State { settings, ..State::default() }));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let (state, stop) = (state.clone(), stop.clone());
            std::thread::spawn(move || {
                while !stop.load(Ordering::Acquire) && conn.connected() {
                    rdil_sys::linux::sys::readable(conn.fd(), 10);
                    let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
                    for m in std::mem::take(&mut s.outbox) {
                        conn.send(m);
                    }
                    for m in conn.dispatch() {
                        if m.kind != Kind::Call {
                            continue;
                        }
                        let reply = match answer(&mut s, &m, &mut conn) {
                            Ok(body) => Message::reply_to(&m, body),
                            Err(what) => Message::error_to(&m, "org.freedesktop.portal.Error.NotFound", &what),
                        };
                        conn.send(reply);
                    }
                }
            })
        };
        Some(Mock { state, stop, thread: Some(thread) })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn saw(&self, prefix: &str) -> bool {
        self.state().count(prefix) > 0
    }

    fn setting_changed(&self, ns: &str, key: &str, v: Value) {
        self.state().outbox.push(Message::signal(DESKTOP, "org.freedesktop.portal.Settings", "SettingChanged", vec![Value::Str(ns.into()), Value::Str(key.into()), Value::variant(v)]));
    }
}

/// Turns the crank of a client until `done` or the time is up; what it was told is kept.
fn pump(s: &mut Services, told: &mut Vec<Notice>, mut done: impl FnMut(&[Notice]) -> bool, ms: u64) -> bool {
    let until = Instant::now() + Duration::from_millis(ms);
    loop {
        told.extend(s.dispatch());
        if done(told) {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        rdil_sys::linux::sys::readable(s.fd(), 10);
    }
}

fn picked(told: &[Notice]) -> Option<PickResult> {
    told.iter().find_map(|n| match n {
        Notice::Picked(_, r) => Some(r.clone()),
        _ => None,
    })
}

struct Fixture {
    s: Services,
    mock: Mock,
    daemon: Daemon,
}

fn fixture() -> Option<Fixture> {
    let Some(daemon) = Daemon::start() else {
        eprintln!("SKIPPED: dbus-daemon could not be started");
        return None;
    };
    let settings = BTreeMap::from([
        ("org.freedesktop.appearance|color-scheme".to_string(), Value::U32(1)),
        ("org.freedesktop.appearance|contrast".to_string(), Value::U32(0)),
        ("org.freedesktop.appearance|accent-color".to_string(), Value::Struct(vec![Value::F64(1.0), Value::F64(0.0), Value::F64(0.5)])),
        ("org.gnome.desktop.interface|text-scaling-factor".to_string(), Value::F64(1.25)),
    ]);
    let mock = Mock::start(&daemon.address, settings).expect("the mock portal");
    let s = Services::connect_to("org.dil.test.app", Some(&daemon.address)).expect("connected");
    Some(Fixture { s, mock, daemon })
}

fn tmp(name: &str) -> String {
    format!("{}/dil-linux-services-{}-{name}", std::env::temp_dir().display(), std::process::id())
}

fn uri(path: &str) -> String {
    crate::clipboard::uri_of(path)
}

#[test]
fn settings_are_read_at_start_and_followed() {
    let Some(mut f) = fixture() else { return };
    let t = f.s.theme();
    assert!(t.dark);
    assert_eq!(t.text_scale, 1.25);
    assert_eq!(t.accent, 0xFF80_00FF); // r=1, g=0, b=.5 -> 0xAABBGGRR
    assert_eq!(t.palette[3], 0xFF80_00FF);

    let themes = |told: &[Notice]| told.iter().filter_map(|n| if let Notice::Theme(t) = n { Some(*t) } else { None }).collect::<Vec<Theme>>();
    let mut told = Vec::new();
    f.mock.setting_changed("org.freedesktop.appearance", "color-scheme", Value::U32(2));
    assert!(pump(&mut f.s, &mut told, |t| themes(t).len() == 1, 5000));
    assert!(!themes(&told)[0].dark);
    f.mock.setting_changed("org.freedesktop.appearance", "accent-color", Value::Struct(vec![Value::F64(-1.0), Value::F64(-1.0), Value::F64(-1.0)]));
    assert!(pump(&mut f.s, &mut told, |t| themes(t).len() == 2, 5000));
    assert_eq!(themes(&told)[1].accent, 0);
    // a setting nobody asked about changes nothing
    f.mock.setting_changed("org.gnome.desktop.interface", "cursor-size", Value::I32(24));
    pump(&mut f.s, &mut told, |_| false, 150);
    assert_eq!(themes(&told).len(), 2);
}

#[test]
fn open_file_returns_the_chosen_path_and_copies_when_asked() {
    let Some(mut f) = fixture() else { return };
    let (src, dst) = (tmp("src.txt"), tmp("dst.txt"));
    std::fs::write(&src, "hello").unwrap();
    f.mock.state().chooser_uri = uri(&src);
    f.s.parent = "wayland:abc".into();

    let mut q = OpenRequest { title: "Pick one".into(), filters: vec![FileFilter { label: "Text".into(), patterns: vec!["*.txt".into()] }], ..OpenRequest::default() };
    assert!(f.s.open_file(&q, 7));
    let mut told = Vec::new();
    assert!(pump(&mut f.s, &mut told, |t| picked(t).is_some(), 5000));
    let got = picked(&told).unwrap();
    assert!(matches!(told[0], Notice::Picked(7, _)));
    assert!(got.ok);
    assert_eq!(got.path, src);
    assert_eq!(got.name, format!("dil-linux-services-{}-src.txt", std::process::id()));
    {
        let s = f.mock.state();
        assert_eq!(s.last_parent, "wayland:abc");
        assert_eq!(s.last_title, "Pick one");
        assert!(s.last_has_filters);
    }

    q.dest_path = dst.clone();
    assert!(f.s.open_file(&q, 8));
    let mut told = Vec::new();
    assert!(pump(&mut f.s, &mut told, |t| picked(t).is_some(), 5000));
    let got = picked(&told).unwrap();
    assert!(got.ok);
    assert_eq!(got.path, dst);
    assert_eq!(std::fs::read_to_string(&dst).unwrap(), "hello");

    f.mock.state().chooser_code = 1; // cancelled
    assert!(f.s.open_file(&q, 9));
    let mut told = Vec::new();
    assert!(pump(&mut f.s, &mut told, |t| picked(t).is_some(), 5000));
    let got = picked(&told).unwrap();
    assert!(!got.ok);
    assert!(got.error.is_empty());
    let _ = std::fs::remove_file(&src);
    let _ = std::fs::remove_file(&dst);
}

#[test]
fn save_file_copies_the_source_to_the_chosen_place() {
    let Some(mut f) = fixture() else { return };
    let (src, dst) = (tmp("backup-src.zip"), tmp("backup-dst.zip"));
    std::fs::write(&src, "PK-data").unwrap();
    f.mock.state().chooser_uri = uri(&dst);
    let q = SaveRequest { title: "Save backup".into(), suggested_name: "backup.zip".into(), source_path: src.clone(), ..SaveRequest::default() };
    assert!(f.s.save_file(&q, 1));
    let mut told = Vec::new();
    assert!(pump(&mut f.s, &mut told, |t| picked(t).is_some(), 5000));
    let got = picked(&told).unwrap();
    assert!(got.ok);
    assert_eq!(got.path, dst);
    assert_eq!(std::fs::read_to_string(&dst).unwrap(), "PK-data");
    assert_eq!(f.mock.state().last_current_name, "backup.zip");
    let _ = std::fs::remove_file(&src);
    let _ = std::fs::remove_file(&dst);
}

#[test]
fn a_shared_file_is_saved_and_shown() {
    let Some(mut f) = fixture() else { return };
    let (src, dst) = (tmp("share src.txt"), tmp("share dst.txt"));
    std::fs::write(&src, "shared").unwrap();
    f.mock.state().chooser_uri = uri(&dst);
    let mut files = Connection::open(&f.daemon.address).unwrap();
    assert_eq!(files.request_name("org.freedesktop.FileManager1", NAME_DO_NOT_QUEUE), NAME_PRIMARY_OWNER);
    assert!(f.s.share_file(&src, ""));
    let (mut told, mut shown) = (Vec::new(), None);
    pump(&mut f.s, &mut told, |_| {
        shown = shown.take().or_else(|| files.dispatch().into_iter().find(|m| m.member == "ShowItems"));
        shown.is_some()
    }, 5000);
    assert_eq!(shown.expect("the file manager is asked").body[0].items()[0].str(), Some(uri(&dst).as_str()));
    assert_eq!(std::fs::read_to_string(&dst).unwrap(), "shared");
    assert_eq!(f.mock.state().last_title, "Share");
    assert!(picked(&told).is_none(), "nobody asked to pick");

    // saved over itself: still whole
    f.mock.state().chooser_uri = uri(&src);
    assert!(f.s.share_file(&src, "Send"));
    pump(&mut f.s, &mut told, |_| files.dispatch().iter().any(|m| m.member == "ShowItems"), 5000);
    assert_eq!(std::fs::read_to_string(&src).unwrap(), "shared");
    let _ = std::fs::remove_file(&src);
    let _ = std::fs::remove_file(&dst);
}

#[cfg(feature = "taskbar_progress")]
#[test]
fn the_dock_hears_the_progress() {
    use rdil_ui::taskbar::{Mode, State as Bar};
    let Some(mut f) = fixture() else { return };
    let mut dock = Connection::open(&f.daemon.address).unwrap();
    dock.add_match("type='signal',interface='com.canonical.Unity.LauncherEntry'");
    // (a call answered says the match is in)
    dock.call(Message::call(rdil_dbus::BUS, rdil_dbus::BUS_PATH, rdil_dbus::BUS, "GetId", Vec::new()), 2000).unwrap();
    f.s.launcher_progress(Bar { mode: Mode::Normal, value: 40.0 });
    let (mut told, mut heard) = (Vec::new(), None);
    pump(&mut f.s, &mut told, |_| {
        heard = heard.take().or_else(|| dock.dispatch().into_iter().find(|m| m.member == "Update"));
        heard.is_some()
    }, 5000);
    let m = heard.expect("the signal");
    assert_eq!(m.path, "/com/canonical/unity/launcherentry/org_dil_test_app");
    assert_eq!(m.body[0].str(), Some("application://org.dil.test.app.desktop"));
    assert_eq!((m.body[1].get("progress").and_then(Value::real), m.body[1].get("progress-visible").and_then(Value::bool)), (Some(0.4), Some(true)));

    // a dock that starts later asks
    let serial = dock.send(Message::call(&m.sender, &m.path, &m.interface, "Query", Vec::new()));
    let mut answer = None;
    pump(&mut f.s, &mut told, |_| {
        answer = answer.take().or_else(|| dock.dispatch().into_iter().find(|r| r.reply_serial == serial));
        answer.is_some()
    }, 5000);
    assert_eq!(answer.expect("its answer").body, m.body);
}

#[test]
fn open_url_goes_through_the_portal() {
    let Some(mut f) = fixture() else { return };
    assert!(f.s.open_url("https://example.org/x"));
    let mut told = Vec::new();
    let mock = &f.mock;
    assert!(pump(&mut f.s, &mut told, |_| mock.saw("OpenURI.OpenURI https://example.org/x"), 5000));
}

#[test]
fn keep_awake_inhibits_and_releases() {
    let Some(mut f) = fixture() else { return };
    let mock = &f.mock;
    let mut told = Vec::new();
    f.s.set_keep_awake(true);
    assert!(pump(&mut f.s, &mut told, |_| mock.saw("Inhibit DIL app flags=12"), 5000)); // idle (8) | suspend (4)
    f.s.set_keep_awake(true); // again: no second inhibit
    pump(&mut f.s, &mut told, |_| false, 150);
    assert_eq!(mock.state().count("Inhibit "), 1);
    assert!(!mock.saw("Request."));
    f.s.set_keep_awake(false);
    assert!(pump(&mut f.s, &mut told, |_| mock.saw("Request.Close"), 5000));
}

#[test]
fn released_while_the_inhibit_is_on_its_way_is_still_released() {
    let Some(mut f) = fixture() else { return };
    let mock = &f.mock;
    let mut told = Vec::new();
    f.s.set_keep_awake(true);
    f.s.set_keep_awake(false); // before the portal answered
    assert!(pump(&mut f.s, &mut told, |_| mock.saw("Request.Close"), 5000));
}

#[test]
fn a_second_launch_hands_its_files_to_the_first() {
    let Some(mut f) = fixture() else { return };
    assert!(f.s.acquire_single_instance(&[])); // the first one owns the name
    let file = tmp("book.epub");
    std::fs::write(&file, "epub").unwrap();

    // The second launch is another process in real life; here another client that blocks in
    // a call, so the first must be served meanwhile.
    let serve = |first: &mut Services, launch: &dyn Fn() -> bool| {
        let stop = AtomicBool::new(false);
        let mut told = Vec::new();
        let handed = std::thread::scope(|sc| {
            let server = sc.spawn(|| {
                while !stop.load(Ordering::Acquire) {
                    rdil_sys::linux::sys::readable(first.fd(), 10);
                    told.extend(first.dispatch());
                }
            });
            let first_instance = launch();
            stop.store(true, Ordering::Release);
            let _ = server.join();
            !first_instance
        });
        (handed, told)
    };
    let address = f.daemon.address.clone();
    let (handed, told) = serve(&mut f.s, &|| Services::connect_to("org.dil.test.app", Some(&address)).expect("second").acquire_single_instance(std::slice::from_ref(&file)));
    assert!(handed, "it handed over and should exit");
    let opens: Vec<&Vec<String>> = told.iter().filter_map(|n| if let Notice::Activate { paths, .. } = n { Some(paths) } else { None }).collect();
    assert_eq!(opens, vec![&vec![file.clone()]]);

    // no arguments: Activate
    let (handed, told) = serve(&mut f.s, &|| Services::connect_to("org.dil.test.app", Some(&address)).expect("third").acquire_single_instance(&[]));
    assert!(handed);
    let opens: Vec<&Vec<String>> = told.iter().filter_map(|n| if let Notice::Activate { paths, .. } = n { Some(paths) } else { None }).collect();
    assert_eq!(opens, vec![&Vec::<String>::new()]);
    let _ = std::fs::remove_file(&file);
}

#[test]
fn an_app_with_no_bus_has_no_services() {
    assert!(Services::connect_to("org.dil.test.app", Some("unix:path=/nonexistent/dil-test-bus")).is_none());
}

#[test]
fn the_pickers_reach_the_installed_services() {
    use rdil_ui::pick::PickHost;
    let Some(f) = fixture() else { return };
    let src = tmp("hook.txt");
    std::fs::write(&src, "h").unwrap();
    f.mock.state().chooser_uri = uri(&src);
    let Fixture { s, mock, daemon: _daemon } = f;
    super::install(s);
    assert!(super::Picker::default().open_file(&OpenRequest::default(), 3));
    let mut told = Vec::new();
    let got = super::with(|s| {
        pump(s, &mut told, |t| picked(t).is_some(), 5000);
        picked(&told)
    });
    assert_eq!(got.flatten().map(|r| r.path), Some(src.clone()));
    assert!(mock.saw("FileChooser.OpenFile"));
    super::SERVICES.with(|x| x.borrow_mut().take());
    let _ = std::fs::remove_file(&src);
}
