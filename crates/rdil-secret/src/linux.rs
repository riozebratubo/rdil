//! Linux: the Secret Service (org.freedesktop.secrets: GNOME Keyring, KWallet) over D-Bus
//! (DIL's dil_platform_linux.cpp, "the Secret Service"). Its own connection and a lock, so
//! any thread may seal. The secret is an item in the default collection with the attributes
//! {application: the app's id, key: key_name, id: 32 random hex}; the blob is
//! "dilsecret1:<id>", useless without the keyring.

use rdil_dbus::{Connection, Kind, Message, NO_AUTO_START, Value};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const SECRETS: &str = "org.freedesktop.secrets";
const ROOT: &str = "/org/freedesktop/secrets";
const SERVICE: &str = "org.freedesktop.Secret.Service";

#[derive(Default)]
struct Client {
    conn: Option<Connection>,
    /// a bus other than the session's (tests)
    address: String,
    /// false: a keyring that is not running is not started for us
    no_autostart: bool,
    session: String,
    collection: String,
}

static CLIENT: Mutex<Option<Client>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Client) -> R) -> R {
    let mut g = CLIENT.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(Client::default))
}

/// Tests: the Secret Service on this bus address rather than the session bus.
pub fn set_bus_address(address: Option<&str>) {
    with(|c| {
        c.address = address.unwrap_or("").to_string();
        c.conn = None;
    });
}

/// Whether a keyring that is not running may be started for a seal (D-Bus activation).
pub fn set_autostart(on: bool) {
    with(|c| c.no_autostart = !on);
}

fn app_id() -> String {
    rdil_sys::identity::app_id()
}

fn call(conn: &mut Connection, m: Message, ms: u32) -> Option<Message> {
    conn.call(m, ms).ok().filter(|r| !r.is_error())
}

fn attributes(key: &str, id: &str) -> Value {
    let mut a = vec![("application", app_id()), ("key", key.to_string())];
    if !id.is_empty() {
        a.push(("id", id.to_string()));
    }
    Value::Array("{ss}".into(), a.into_iter().map(|(k, v)| Value::Entry(Box::new(Value::Str(k.into())), Box::new(Value::Str(v)))).collect())
}

impl Client {
    fn connect(&mut self) -> bool {
        if self.conn.as_ref().is_some_and(Connection::connected) {
            return true;
        }
        self.conn = None;
        let Ok(mut conn) = (if self.address.is_empty() { Connection::session() } else { Connection::open(&self.address) }) else { return false };
        let mut open = Message::call(SECRETS, ROOT, SERVICE, "OpenSession", vec![Value::Str("plain".into()), Value::variant(Value::Str(String::new()))]);
        if self.no_autostart {
            open.flags |= NO_AUTO_START;
        }
        let Some(reply) = call(&mut conn, open, 5000).filter(|r| r.body.len() >= 2) else { return false };
        self.session = reply.body[1].str().unwrap_or("").to_string();
        // the default collection ("login" on GNOME and KDE)
        let Some(reply) = call(&mut conn, Message::call(SECRETS, ROOT, SERVICE, "ReadAlias", vec![Value::Str("default".into())]), 5000) else { return false };
        let col = reply.body.first().and_then(Value::str).unwrap_or("").to_string();
        if col.is_empty() || col == "/" {
            return false;
        }
        self.collection = col;
        self.conn = Some(conn);
        true
    }

    fn conn(&mut self) -> &mut Connection {
        self.conn.as_mut().expect("connected")
    }

    /// Waits for a prompt object's Completed; false when dismissed or on timeout.
    fn prompt(&mut self, prompt: &str) -> bool {
        if prompt.is_empty() || prompt == "/" {
            return true;
        }
        let rule = format!("type='signal',interface='org.freedesktop.Secret.Prompt',member='Completed',path='{prompt}'");
        let conn = self.conn();
        conn.add_match(&rule);
        if call(conn, Message::call(SECRETS, prompt, "org.freedesktop.Secret.Prompt", "Prompt", vec![Value::Str(String::new())]), 5000).is_none() {
            conn.remove_match(&rule);
            return false;
        }
        let until = Instant::now() + Duration::from_secs(120);
        let mut answer = None;
        while answer.is_none() && Instant::now() < until && conn.connected() {
            for m in conn.dispatch() {
                if m.kind == Kind::Signal && m.interface == "org.freedesktop.Secret.Prompt" && m.member == "Completed" && m.path == prompt {
                    // (dismissed, result)
                    answer = Some(!m.body.first().and_then(Value::bool).unwrap_or(true));
                }
            }
            if answer.is_none() {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        conn.remove_match(&rule);
        answer.unwrap_or(false)
    }

    fn unlock(&mut self, object: &str) -> bool {
        let paths = Value::Array("o".into(), vec![Value::Path(object.to_string())]);
        let Some(reply) = call(self.conn(), Message::call(SECRETS, ROOT, SERVICE, "Unlock", vec![paths]), 5000).filter(|r| r.body.len() >= 2) else { return false };
        let p = reply.body[1].str().unwrap_or("").to_string();
        self.prompt(&p)
    }

    /// The item paths SearchItems answers for these attributes, unlocked and locked alike.
    fn items(&mut self, attrs: Value) -> Vec<String> {
        let Some(reply) = call(self.conn(), Message::call(SECRETS, ROOT, SERVICE, "SearchItems", vec![attrs]), 10000) else { return Vec::new() };
        reply.body.iter().take(2).flat_map(|v| v.items().iter().filter_map(Value::str).filter(|s| !s.is_empty() && *s != "/").map(str::to_string).collect::<Vec<_>>()).collect()
    }

    /// A seal replaces what this key_name held: every other item of this app with this key
    /// goes. Called after the new item is in, so a failure here never loses the secret.
    fn drop_others(&mut self, key: &str, keep_id: &str) {
        let keep = self.items(attributes(key, keep_id));
        if keep.is_empty() {
            return; // the new one cannot be told apart: delete nothing
        }
        for item in self.items(attributes(key, "")) {
            if keep.contains(&item) {
                continue;
            }
            if let Some(reply) = call(self.conn(), Message::call(SECRETS, &item, "org.freedesktop.Secret.Item", "Delete", Vec::new()), 10000) {
                let p = reply.body.first().and_then(Value::str).unwrap_or("").to_string();
                self.prompt(&p);
            }
        }
    }

    fn seal(&mut self, key_name: &str, plain: &[u8]) -> Option<Vec<u8>> {
        if !self.connect() {
            return None;
        }
        let col = self.collection.clone();
        if !self.unlock(&col) {
            return None; // (an unlocked collection answers with no prompt)
        }
        let raw = rdil_crypto::random_bytes(16);
        if raw.len() != 16 {
            return None;
        }
        let id: String = raw.iter().map(|b| format!("{b:02x}")).collect();
        let props = Value::Array("{sv}".into(), vec![
            Value::Entry(Box::new(Value::Str("org.freedesktop.Secret.Item.Label".into())), Box::new(Value::variant(Value::Str(format!("{}: {key_name}", app_id()))))),
            Value::Entry(Box::new(Value::Str("org.freedesktop.Secret.Item.Attributes".into())), Box::new(Value::variant(attributes(key_name, &id)))),
        ]);
        let secret = Value::Struct(vec![Value::Path(self.session.clone()), Value::Bytes(Vec::new()), Value::Bytes(plain.to_vec()), Value::Str("application/octet-stream".into())]);
        let reply = call(self.conn(), Message::call(SECRETS, &col, "org.freedesktop.Secret.Collection", "CreateItem", vec![props, secret, Value::Bool(false)]), 10000).filter(|r| r.body.len() >= 2)?;
        let p = reply.body[1].str().unwrap_or("").to_string();
        if !self.prompt(&p) {
            return None;
        }
        self.drop_others(key_name, &id);
        Some(format!("dilsecret1:{id}").into_bytes())
    }

    fn open(&mut self, key_name: &str, sealed: &[u8]) -> Option<Vec<u8>> {
        let id = std::str::from_utf8(sealed).ok()?.strip_prefix("dilsecret1:")?.to_string();
        if !self.connect() {
            return None;
        }
        let reply = call(self.conn(), Message::call(SECRETS, ROOT, SERVICE, "SearchItems", vec![attributes(key_name, &id)]), 10000).filter(|r| r.body.len() >= 2)?;
        let unlocked = reply.body[0].items().first().and_then(Value::str).map(str::to_string);
        let item = match unlocked {
            Some(i) => i,
            None => {
                let i = reply.body[1].items().first().and_then(Value::str)?.to_string();
                if !self.unlock(&i) {
                    return None;
                }
                i
            }
        };
        let session = self.session.clone();
        let reply = call(self.conn(), Message::call(SECRETS, &item, "org.freedesktop.Secret.Item", "GetSecret", vec![Value::Path(session)]), 10000)?;
        // (session, parameters, value, content type)
        let parts = reply.body.first()?.items();
        match parts.get(2)? {
            Value::Bytes(b) => Some(b.clone()),
            v => Some(v.items().iter().filter_map(|x| x.uint().map(|u| u as u8)).collect()),
        }
    }
}

pub fn available() -> bool {
    !app_id().is_empty() && with(Client::connect)
}

pub fn seal(key_name: &str, plain: &[u8]) -> Option<Vec<u8>> {
    if app_id().is_empty() {
        return None;
    }
    with(|c| c.seal(key_name, plain))
}

pub fn open(key_name: &str, sealed: &[u8]) -> Option<Vec<u8>> {
    with(|c| c.open(key_name, sealed))
}
