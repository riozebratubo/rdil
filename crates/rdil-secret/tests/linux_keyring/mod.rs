// A mock Secret Service (org.freedesktop.secrets) on a private dbus-daemon: the keyring half of
// DIL's dil/platform/test/linux/linux_services_test.cpp. Each Keyring is a bus of its own and
// a thread answering on it; dropping it stops both.

pub use rdil_dbus::private_bus::PrivateBus as Daemon;
use rdil_dbus::{Connection, Kind, Message, NAME_DO_NOT_QUEUE, NAME_PRIMARY_OWNER, Value};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

const ROOT: &str = "/org/freedesktop/secrets";
const LOGIN: &str = "/org/freedesktop/secrets/collection/login";
const PROMPT: &str = "/org/freedesktop/secrets/prompt/p1";
const SESSION: &str = "/org/freedesktop/secrets/session/s1";

#[derive(Default)]
pub struct Item {
    pub attrs: BTreeMap<String, String>,
    pub value: Vec<u8>,
    pub deleted: bool,
}

#[derive(Default)]
pub struct State {
    /// "Member arg" of each call that matters
    pub calls: Vec<String>,
    pub items: BTreeMap<String, Item>,
    pub locked: bool,
    pub prompts: u32,
    next_item: u32,
}

impl State {
    pub fn saw(&self, prefix: &str) -> bool {
        self.calls.iter().any(|c| c.starts_with(prefix))
    }
}

pub struct Keyring {
    pub daemon: Daemon,
    pub state: Arc<Mutex<State>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Keyring {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn paths(list: Vec<String>) -> Value {
    Value::Array("o".into(), list.into_iter().map(Value::Path).collect())
}

fn string_map(v: &Value) -> BTreeMap<String, String> {
    v.items()
        .iter()
        .filter_map(|e| match e {
            Value::Entry(k, v) => Some((k.str()?.to_string(), v.str()?.to_string())),
            _ => None,
        })
        .collect()
}

fn bytes_of(v: &Value) -> Vec<u8> {
    match v.unwrap() {
        Value::Bytes(b) => b.clone(),
        v => v.items().iter().filter_map(|x| x.uint().map(|u| u as u8)).collect(),
    }
}

/// What a call gets back: a reply's body, or an error.
fn answer(s: &mut State, m: &Message) -> (Result<Vec<Value>, String>, Option<Message>) {
    let unknown = || Err(format!("{}.{}", m.interface, m.member));
    let mut signal = None;
    let body = match (m.path.as_str(), m.member.as_str()) {
        (ROOT, "OpenSession") => {
            let alg = m.body.first().and_then(Value::str).unwrap_or("").to_string();
            s.calls.push(format!("OpenSession {alg}"));
            Ok(vec![Value::variant(Value::Str(String::new())), Value::Path(SESSION.into())])
        }
        (ROOT, "ReadAlias") => Ok(vec![Value::Path(LOGIN.into())]),
        (ROOT, "Unlock") => {
            s.calls.push("Unlock".into());
            if s.locked {
                Ok(vec![paths(Vec::new()), Value::Path(PROMPT.into())])
            } else {
                let asked = m.body.first().map_or_else(Vec::new, |v| v.items().iter().filter_map(Value::str).map(str::to_string).collect());
                Ok(vec![paths(asked), Value::Path("/".into())])
            }
        }
        (ROOT, "SearchItems") => {
            let want = m.body.first().map(string_map).unwrap_or_default();
            let found: Vec<String> = s.items.iter().filter(|(_, it)| !it.deleted && want.iter().all(|(k, v)| it.attrs.get(k) == Some(v))).map(|(p, _)| p.clone()).collect();
            let (unlocked, locked) = if s.locked { (Vec::new(), found) } else { (found, Vec::new()) };
            Ok(vec![paths(unlocked), paths(locked)])
        }
        (LOGIN, "CreateItem") => {
            let attrs = m.body.first().and_then(|p| p.get("org.freedesktop.Secret.Item.Attributes")).map(string_map).unwrap_or_default();
            let secret = m.body.get(1).map(Value::items).unwrap_or(&[]);
            let value = secret.get(2).map(bytes_of).unwrap_or_default();
            let ctype = secret.get(3).and_then(Value::str).unwrap_or("").to_string();
            s.next_item += 1;
            let path = format!("/org/freedesktop/secrets/item/i{}", s.next_item);
            s.items.insert(path.clone(), Item { attrs, value, deleted: false });
            s.calls.push(format!("CreateItem {ctype}"));
            Ok(vec![Value::Path(path), Value::Path("/".into())])
        }
        (PROMPT, "Prompt") => {
            s.prompts += 1;
            s.locked = false;
            signal = Some(Message::signal(PROMPT, "org.freedesktop.Secret.Prompt", "Completed", vec![Value::Bool(false), Value::variant(Value::Str(String::new()))]));
            Ok(Vec::new())
        }
        (p, "GetSecret") if s.items.get(p).is_some_and(|i| !i.deleted) => {
            let v = s.items[p].value.clone();
            Ok(vec![Value::Struct(vec![Value::Path(SESSION.into()), Value::Bytes(Vec::new()), Value::Bytes(v), Value::Str("application/octet-stream".into())])])
        }
        (p, "Delete") if s.items.contains_key(p) => {
            if let Some(i) = s.items.get_mut(p) {
                i.deleted = true;
            }
            Ok(vec![Value::Path("/".into())])
        }
        _ => unknown(),
    };
    (body, signal)
}

impl Keyring {
    /// None when dbus-daemon cannot be started here.
    pub fn start() -> Option<Keyring> {
        let daemon = Daemon::start()?;
        let mut conn = Connection::open(&daemon.address).ok()?;
        if conn.request_name("org.freedesktop.secrets", NAME_DO_NOT_QUEUE) != NAME_PRIMARY_OWNER {
            return None;
        }
        let state = Arc::new(Mutex::new(State::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let (state, stop) = (state.clone(), stop.clone());
            std::thread::spawn(move || {
                while !stop.load(Ordering::Acquire) && conn.connected() {
                    rdil_sys::linux::sys::readable(conn.fd(), 20);
                    for m in conn.dispatch() {
                        if m.kind != Kind::Call {
                            continue;
                        }
                        let (body, signal) = answer(&mut state.lock().unwrap_or_else(|e| e.into_inner()), &m);
                        // the reply first, then the Completed the client waits for
                        conn.send(match body {
                            Ok(b) => Message::reply_to(&m, b),
                            Err(what) => Message::error_to(&m, "org.freedesktop.DBus.Error.UnknownMethod", &what),
                        });
                        if let Some(sig) = signal {
                            conn.send(sig);
                        }
                    }
                }
            })
        };
        Some(Keyring { daemon, state, stop, thread: Some(thread) })
    }

    pub fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}
