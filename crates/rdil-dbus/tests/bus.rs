//! rdil-dbus against a real bus: a private dbus-daemon, a service on another connection, and
//! gdbus / busctl as clients that share nothing with rdil (DIL's dil/support/test/dbus
//! dbus_test.cpp, its DBusBus cases). Not ported: the file descriptor case (rdil-dbus passes
//! none: nothing in rdil sends one), the async calls (rdil-dbus's calls are the caller's to
//! match by serial) and the socketpair cases (no attach to a bare socket).
//!
//!   cargo test -p rdil-dbus --test bus
#![cfg(all(target_os = "linux", not(target_os = "android")))]

use rdil_dbus::private_bus::PrivateBus;
use rdil_dbus::{BUS, BUS_PATH, Connection, Kind, Message, NAME_DO_NOT_QUEUE, NAME_PRIMARY_OWNER, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const OBJ: &str = "/org/dil/Obj";
const IFACE: &str = "org.dil.Test";
const NAME_ALREADY_OWNER: u32 = 4;
const NAME_EXISTS: u32 = 3;
const NAME_IN_QUEUE: u32 = 2;

fn bus() -> Option<PrivateBus> {
    let b = PrivateBus::start();
    if b.is_none() {
        eprintln!("SKIPPED: dbus-daemon could not be started");
    }
    b
}

/// The other end: a connection that owns `name` and answers on /org/dil/Obj -- Echo gives
/// back what it was given, Fail an error of its own, EmitPing a Ping and an Other signal.
struct Service {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Service {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn answer(m: &Message) -> (Message, Vec<Message>) {
    if m.path != OBJ {
        return (Message::error_to(m, "org.freedesktop.DBus.Error.UnknownObject", &m.path), Vec::new());
    }
    match m.member.as_str() {
        "Echo" => (Message::reply_to(m, m.body.clone()), Vec::new()),
        "Fail" => (Message::error_to(m, "org.dil.Test.Error.Nope", "refused on purpose"), Vec::new()),
        "EmitPing" => {
            let ping = Message::signal(OBJ, IFACE, "Ping", vec![Value::Str("pong".into()), Value::U32(7)]);
            let other = Message::signal(OBJ, IFACE, "Other", Vec::new());
            (Message::reply_to(m, Vec::new()), vec![ping, other])
        }
        _ => (Message::error_to(m, "org.freedesktop.DBus.Error.UnknownMethod", &m.member), Vec::new()),
    }
}

impl Service {
    fn start(address: &str, name: &str) -> Service {
        let mut c = Connection::open(address).expect("the service's connection");
        assert_eq!(c.request_name(name, NAME_DO_NOT_QUEUE), NAME_PRIMARY_OWNER);
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        let thread = std::thread::spawn(move || {
            while !s.load(Ordering::Acquire) && c.connected() {
                rdil_sys::linux::sys::readable(c.fd(), 10);
                for m in c.dispatch() {
                    if m.kind == Kind::Call {
                        let (reply, signals) = answer(&m);
                        // the signals before the reply: a caller that sees the reply has them too
                        for sig in signals {
                            c.send(sig);
                        }
                        c.send(reply);
                    }
                }
            }
        });
        Service { stop, thread: Some(thread) }
    }
}

fn call(c: &mut Connection, dest: &str, path: &str, iface: &str, member: &str, body: Vec<Value>) -> Message {
    c.call(Message::call(dest, path, iface, member, body), 10_000).expect("an answer")
}

fn daemon_call(c: &mut Connection, member: &str, body: Vec<Value>) -> Message {
    call(c, BUS, BUS_PATH, BUS, member, body)
}

/// The signals that arrive within `ms`, waiting no longer once `enough` holds.
fn signals(c: &mut Connection, ms: u64, enough: impl Fn(&[Message]) -> bool) -> Vec<Message> {
    let until = Instant::now() + Duration::from_millis(ms);
    let mut got = Vec::new();
    while Instant::now() < until && !enough(&got) {
        rdil_sys::linux::sys::readable(c.fd(), 10);
        got.extend(c.dispatch().into_iter().filter(|m| m.kind == Kind::Signal));
    }
    got
}

fn run(cmd: &str, args: &[&str]) -> Option<(bool, String)> {
    let out = std::process::Command::new(cmd).args(args).output().ok()?;
    Some((out.status.success(), String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)))
}

fn all_values() -> Vec<Value> {
    let e = |k: &str, v: Value| Value::Entry(Box::new(Value::Str(k.into())), Box::new(Value::variant(v)));
    vec![
        Value::Byte(0xFE),
        Value::Bool(true),
        Value::I16(-12345),
        Value::U16(54321),
        Value::I32(-7),
        Value::U32(0xDEAD_BEEF),
        Value::I64(i64::MIN),
        Value::U64(u64::MAX),
        Value::F64(-0.125),
        Value::Str("héllo, wörld".into()),
        Value::Path("/a/b_c/d1".into()),
        Value::Sig("a{sv}(iu)".into()),
        Value::Bytes(vec![0, 1, 2, 255]),
        Value::Bytes(Vec::new()),
        Value::Array("i".into(), vec![Value::I32(1), Value::I32(-2), Value::I32(3)]),
        Value::Array("s".into(), Vec::new()),
        Value::Array("x".into(), vec![Value::I64(5)]),
        Value::Array("{sv}".into(), vec![e("a", Value::U32(1)), e("b", Value::Str("two".into())), e("c", Value::Array("d".into(), vec![Value::F64(1.5)]))]),
        Value::Struct(vec![Value::Byte(1), Value::Str("x".into()), Value::Struct(vec![Value::F64(2.0), Value::Bool(false)])]),
        Value::variant(Value::Struct(vec![Value::I32(9), Value::Path("/p".into())])),
        Value::Array("aq".into(), vec![Value::Array("q".into(), vec![Value::U16(1), Value::U16(2)]), Value::Array("q".into(), Vec::new())]),
        Value::Array("(ix)".into(), vec![Value::Struct(vec![Value::I32(1), Value::I64(2)])]),
    ]
}

#[test]
fn connects_says_hello_and_lists_names() {
    let Some(b) = bus() else { return };
    let mut c = Connection::open(&b.address).unwrap();
    assert!(c.unique_name().len() > 2 && c.unique_name().starts_with(':'));
    let r = daemon_call(&mut c, "ListNames", Vec::new());
    assert!(!r.is_error());
    assert!(r.body[0].items().iter().any(|n| n.str() == Some(c.unique_name())));
}

#[test]
fn a_dict_from_the_daemon_parses() {
    let Some(b) = bus() else { return };
    let mut c = Connection::open(&b.address).unwrap();
    let me = c.unique_name().to_string();
    let r = daemon_call(&mut c, "GetConnectionCredentials", vec![Value::Str(me)]);
    assert!(!r.is_error(), "{}", r.error_text());
    let uid = std::fs::metadata("/proc/self").map(|m| std::os::unix::fs::MetadataExt::uid(&m)).unwrap();
    assert_eq!(r.body[0].get("UnixUserID").and_then(Value::uint), Some(u64::from(uid)));
    assert_eq!(r.body[0].get("ProcessID").and_then(Value::uint), Some(u64::from(std::process::id())));
}

#[test]
fn errors_come_back_as_errors() {
    let Some(b) = bus() else { return };
    let mut c = Connection::open(&b.address).unwrap();
    let r = call(&mut c, "org.nobody.Home", "/x", "a.B", "C", Vec::new());
    assert!(r.is_error());
    assert_eq!(r.error_name, "org.freedesktop.DBus.Error.ServiceUnknown");
    assert!(!r.error_text().is_empty());

    let _s = Service::start(&b.address, "org.dil.test.Errors");
    let r = call(&mut c, "org.dil.test.Errors", OBJ, IFACE, "Fail", Vec::new());
    assert_eq!((r.error_name.as_str(), r.error_text().as_str()), ("org.dil.Test.Error.Nope", "refused on purpose"));
    let r = call(&mut c, "org.dil.test.Errors", "/nowhere", IFACE, "Echo", Vec::new());
    assert_eq!(r.error_name, "org.freedesktop.DBus.Error.UnknownObject");
    let r = call(&mut c, "org.dil.test.Errors", OBJ, IFACE, "Nothing", Vec::new());
    assert_eq!(r.error_name, "org.freedesktop.DBus.Error.UnknownMethod");
}

#[test]
fn every_type_survives_a_trip_through_another_client() {
    let Some(b) = bus() else { return };
    let _s = Service::start(&b.address, "org.dil.test.Echo");
    let mut c = Connection::open(&b.address).unwrap();
    let vs = all_values();
    for v in &vs {
        let r = call(&mut c, "org.dil.test.Echo", OBJ, IFACE, "Echo", vec![v.clone()]);
        assert!(!r.is_error(), "{v:?}: {}", r.error_text());
        assert_eq!(r.body, vec![v.clone()]);
    }
    // all at once, as one call with many arguments
    let r = call(&mut c, "org.dil.test.Echo", OBJ, IFACE, "Echo", vs.clone());
    assert_eq!(r.body, vs);
}

#[test]
fn name_ownership() {
    let Some(b) = bus() else { return };
    let mut a = Connection::open(&b.address).unwrap();
    let mut c = Connection::open(&b.address).unwrap();
    assert_eq!(a.request_name("org.dil.test.Owned", 0), NAME_PRIMARY_OWNER);
    assert_eq!(a.request_name("org.dil.test.Owned", 0), NAME_ALREADY_OWNER);
    assert_eq!(c.request_name("org.dil.test.Owned", NAME_DO_NOT_QUEUE), NAME_EXISTS);
    assert_eq!(c.request_name("org.dil.test.Owned", 0), NAME_IN_QUEUE);
    let r = daemon_call(&mut a, "ReleaseName", vec![Value::Str("org.dil.test.Owned".into())]);
    assert_eq!(r.body[0].uint(), Some(1)); // released
    let r = daemon_call(&mut c, "GetNameOwner", vec![Value::Str("org.dil.test.Owned".into())]);
    assert_eq!(r.body[0].str(), Some(c.unique_name())); // the queue moved up
}

#[test]
fn signals_and_match_rules() {
    let Some(b) = bus() else { return };
    let _s = Service::start(&b.address, "org.dil.test.Sig");
    let mut c = Connection::open(&b.address).unwrap();
    let ping = "type='signal',interface='org.dil.Test',member='Ping',path='/org/dil/Obj'";
    c.add_match(ping);
    let r = call(&mut c, "org.dil.test.Sig", OBJ, IFACE, "EmitPing", Vec::new());
    assert!(!r.is_error());
    // only what a rule asked for: the Ping, not the Other
    let got = signals(&mut c, 500, |g| !g.is_empty());
    let got: Vec<&Message> = got.iter().filter(|m| m.interface == IFACE).collect();
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].member, "Ping");
    assert_eq!((got[0].body[0].str(), got[0].body[1].uint()), (Some("pong"), Some(7)));

    // a wider rule brings both; after remove_match the narrow one's alone are gone
    c.add_match("type='signal',interface='org.dil.Test'");
    c.remove_match(ping);
    call(&mut c, "org.dil.test.Sig", OBJ, IFACE, "EmitPing", Vec::new());
    let got = signals(&mut c, 2000, |g| g.len() >= 2);
    let members: Vec<&str> = got.iter().filter(|m| m.interface == IFACE).map(|m| m.member.as_str()).collect();
    assert_eq!(members, vec!["Ping", "Other"]); // once each: two rules matched the Ping before
}

#[test]
fn the_daemons_own_signals_arrive() {
    let Some(b) = bus() else { return };
    let mut c = Connection::open(&b.address).unwrap();
    let mut other = Connection::open(&b.address).unwrap();
    c.add_match("type='signal',sender='org.freedesktop.DBus',interface='org.freedesktop.DBus',member='NameOwnerChanged',arg0='org.dil.test.Watched'");
    // the match is in before the name moves: a call after it is answered after it
    daemon_call(&mut c, "GetId", Vec::new());
    assert_eq!(other.request_name("org.dil.test.Watched", 0), NAME_PRIMARY_OWNER);
    let got = signals(&mut c, 3000, |g| !g.is_empty());
    let m = got.iter().find(|m| m.member == "NameOwnerChanged").expect("NameOwnerChanged");
    assert_eq!(m.body[0].str(), Some("org.dil.test.Watched"));
    assert_eq!(m.body[2].str(), Some(other.unique_name()));
}

#[test]
fn an_exported_object_answers_gdbus_and_busctl() {
    let Some(b) = bus() else { return };
    let _s = Service::start(&b.address, "org.dil.test.Obj");
    let addr = b.address.as_str();
    let Some((ok, out)) = run("gdbus", &["call", "--address", addr, "--dest", "org.dil.test.Obj", "--object-path", OBJ, "--method", "org.dil.Test.Echo", "'hello'", "uint32 5", "[1, 2]", "{'k': <'v'>}"]) else {
        eprintln!("SKIPPED: gdbus is not installed");
        return;
    };
    assert!(ok, "{out}");
    for want in ["'hello'", "uint32 5", "[1, 2]", "{'k': <'v'>}"] {
        assert!(out.contains(want), "{want} in {out}");
    }
    let (ok, out) = run("gdbus", &["call", "--address", addr, "--dest", "org.dil.test.Obj", "--object-path", OBJ, "--method", "org.dil.Test.Fail"]).unwrap();
    assert!(!ok);
    assert!(out.contains("refused on purpose"), "{out}");

    let busctl = |args: &[&str]| {
        let a = format!("--address={addr}");
        let mut all = vec![a.as_str(), "call", "org.dil.test.Obj", OBJ];
        all.extend_from_slice(args);
        run("busctl", &all)
    };
    let Some((ok, out)) = busctl(&[IFACE, "Echo", "s", "hi"]) else {
        eprintln!("SKIPPED: busctl is not installed");
        return;
    };
    assert!(ok, "{out}");
    assert!(out.contains("s \"hi\""), "{out}");
    let (ok, out) = busctl(&[IFACE, "Echo", "a{sv}", "1", "k", "s", "v"]).unwrap();
    assert!(ok && out.contains("a{sv} 1 \"k\" s \"v\""), "{out}");
    // Peer.Ping, which the connection answers by itself
    let (ok, out) = busctl(&["org.freedesktop.DBus.Peer", "Ping"]).unwrap();
    assert!(ok, "{out}");
}

#[test]
fn our_marshalling_matches_busctl_on_the_wire() {
    let Some(b) = bus() else { return };
    let mut c = Connection::open(&b.address).unwrap();
    c.add_match("type='signal',interface='org.dil.Emitted'");
    daemon_call(&mut c, "GetId", Vec::new());
    let a = format!("--address={}", b.address);
    let Some((ok, out)) = run("busctl", &[a.as_str(), "emit", "--", "/org/dil/E", "org.dil.Emitted", "Sig", "a{sv}(ybd)", "2", "a", "u", "1", "b", "a(sx)", "1", "x", "-2", "7", "true", "1.5"]) else {
        eprintln!("SKIPPED: busctl is not installed");
        return;
    };
    assert!(ok, "{out}");
    let got = signals(&mut c, 3000, |g| !g.is_empty());
    let m = got.iter().find(|m| m.interface == "org.dil.Emitted").expect("the signal arrived");
    assert_eq!(m.body[0].get("a").and_then(Value::uint), Some(1));
    let inner = m.body[0].get("b").expect("b").items();
    assert_eq!(inner.len(), 1);
    assert_eq!((inner[0].items()[0].str(), inner[0].items()[1].sint()), (Some("x"), Some(-2)));
    let s = m.body[1].items();
    assert_eq!((s[0].uint(), s[1].bool(), s[2].real()), (Some(7), Some(true), Some(1.5)));
}

#[test]
fn calls_time_out() {
    let Some(b) = bus() else { return };
    let mut mute = Connection::open(&b.address).unwrap();
    let mut c = Connection::open(&b.address).unwrap();
    assert_eq!(mute.request_name("org.dil.test.Mute", 0), NAME_PRIMARY_OWNER); // owns it, never answers
    let t = Instant::now();
    let r = c.call(Message::call("org.dil.test.Mute", "/x", "a.B", "C", Vec::new()), 150);
    assert!(r.as_ref().is_err_and(|e| e.contains("timed out")), "{r:?}");
    assert!(t.elapsed() >= Duration::from_millis(150) && t.elapsed() < Duration::from_secs(3));
    assert!(c.connected());
    // and the connection still works
    assert!(!daemon_call(&mut c, "GetId", Vec::new()).is_error());
}

#[test]
fn a_big_message_goes_through() {
    let Some(b) = bus() else { return };
    let _s = Service::start(&b.address, "org.dil.test.Big");
    let mut c = Connection::open(&b.address).unwrap();
    let mut blob = vec![b'q'; 3 * 1024 * 1024];
    for i in (0..blob.len()).step_by(997) {
        blob[i] = i as u8;
    }
    let r = c.call(Message::call("org.dil.test.Big", OBJ, IFACE, "Echo", vec![Value::Bytes(blob.clone())]), 20_000).expect("answered");
    assert!(!r.is_error(), "{}", r.error_text());
    assert_eq!(r.body, vec![Value::Bytes(blob)]);
}

#[test]
fn addresses_are_parsed() {
    assert!(Connection::open("tcp:host=localhost,port=1").is_err());
    assert!(Connection::open("unix:guid=abc").is_err());
    let e = Connection::open("unix:path=/nonexistent/dil-bus").err().unwrap_or_default();
    assert!(!e.is_empty());
    let Some(b) = bus() else { return };
    // a list: the first fails, the second works; guid and escapes are tolerated
    let c = Connection::open(&format!("unix:path=/nonexistent/x;{}", b.address)).expect("the second address");
    assert!(c.connected());
}
