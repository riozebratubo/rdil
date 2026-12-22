//! rdbg's side of the live inspector (DIL's dil/debugger/src/dildbg_inspect.cpp, D88): a
//! connection to the server a debug build runs (rdil_ui::inspect), JSON lines each way.
//! Everything it calls back is called on the frame thread: the reader thread posts each line.

use rdil_core::post::PostHost;
use rdil_json::Value;
use rdil_ui::Cx;
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// What a request's answer is handed to (with "ok"), or {ok:false, error:"not connected"}.
pub type Done = Box<dyn FnOnce(&mut Cx, &Value)>;

#[derive(Default)]
struct Conn {
    writer: Option<TcpStream>,
    next_id: i64,
    waiting: HashMap<i64, Done>,
    event: Option<fn(&mut Cx, &Value)>,
    closed: Option<fn(&mut Cx)>,
    /// the reader's, cleared on disconnect
    alive: Option<Arc<AtomicBool>>,
    /// the app connect() wants (its pid), 0 any
    want_pid: i64,
}

thread_local! {
    static C: RefCell<Conn> = RefCell::new(Conn { next_id: 1, ..Conn::default() });
}

fn with<R>(f: impl FnOnce(&mut Conn) -> R) -> R {
    C.with(|c| f(&mut c.borrow_mut()))
}

fn gone() -> Value {
    let mut g = rdil_json::object();
    g.set("ok", false.into());
    g.set("error", "not connected".into());
    g
}

/// On the frame thread: an answer to one of its requests, or an event.
fn deliver(cx: &mut Cx, line: &str) {
    let Ok(j) = rdil_json::parse(line) else { return };
    if !j.is_object() {
        return;
    }
    if j.has("ev") {
        if let Some(f) = with(|c| c.event) {
            f(cx, &j);
        }
        return;
    }
    let id = j.get("id").to_int(0);
    if let Some(done) = with(|c| c.waiting.remove(&id)) {
        done(cx, &j);
    }
}

fn dropped(cx: &mut Cx) {
    let left: Vec<Done> = with(|c| c.waiting.drain().map(|(_, d)| d).collect());
    let g = gone();
    for d in left {
        d(cx, &g);
    }
    if let Some(f) = with(|c| c.closed) {
        f(cx);
    }
}

/// The socket is the reader's to read until it ends: disconnect() only shuts it down,
/// which wakes the read.
fn reader(stream: TcpStream, alive: Arc<AtomicBool>, poster: rdil_core::post::Poster<Cx>) {
    for line in BufReader::new(stream).lines() {
        let Ok(line) = line else { break };
        if !alive.load(Ordering::Acquire) {
            break;
        }
        let a = alive.clone();
        poster.post(move |cx| {
            if a.load(Ordering::Acquire) {
                deliver(cx, &line);
            }
        });
    }
    // `alive` again on the frame thread: a disconnect() and a new connection can come
    // between this post and its turn, and this socket's end must not fail that one's
    if alive.load(Ordering::Acquire) {
        poster.post(move |cx| {
            if alive.swap(false, Ordering::AcqRel) {
                with(|c| c.writer = None);
                dropped(cx);
            }
        });
    }
}

fn try_port(cx: &mut Cx, port: i32, last: i32, done: fn(&mut Cx, bool)) {
    if port > last {
        done(cx, false);
        return;
    }
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port as u16));
    let Ok(stream) = TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(500)) else {
        try_port(cx, port + 1, last, done);
        return;
    };
    let Ok(read) = stream.try_clone() else {
        try_port(cx, port + 1, last, done);
        return;
    };
    let alive = Arc::new(AtomicBool::new(true));
    with(|c| {
        c.writer = Some(stream);
        c.alive = Some(alive.clone());
    });
    let poster = cx.posted().poster();
    let a = alive.clone();
    std::thread::spawn(move || reader(read, a, poster));
    // Whichever comes first: the answer, or 2 s of silence -- something else listening on
    // the port that accepts and never says a word must not keep connect() waiting.
    let answered = std::rc::Rc::new(std::cell::Cell::new(false));
    let ans = answered.clone();
    let mut hello = rdil_json::object();
    hello.set("op", "hello".into());
    request(
        cx,
        hello,
        Some(Box::new(move |cx: &mut Cx, r: &Value| {
            if ans.replace(true) {
                return;
            }
            let want = with(|c| c.want_pid);
            let theirs = want > 0 && r.get("pid").to_int(0) != want;
            if r.get("ok").to_bool(false) && !theirs {
                done(cx, true);
            } else {
                disconnect();
                try_port(cx, port + 1, last, done);
            }
        })),
    );
    rdil_core::timer::after(cx, 2000.0, move |cx| {
        if answered.replace(true) || !alive.load(Ordering::Acquire) {
            return; // answered, or this connection is already gone
        }
        disconnect();
        try_port(cx, port + 1, last, done);
    });
}

/// Connects to 127.0.0.1 on the first port from `first` (up to ten) whose server answers
/// hello; `done(true)` once connected, `done(false)` when none did. `pid` > 0: only an app
/// with that process id (hello's "pid") -- another app built with the inspector may hold the
/// first port.
pub fn connect(cx: &mut Cx, first: i32, pid: i64, done: fn(&mut Cx, bool)) {
    disconnect();
    with(|c| c.want_pid = pid);
    try_port(cx, first, first + 9, done);
}

pub fn disconnect() {
    with(|c| {
        if let Some(a) = c.alive.take() {
            a.store(false, Ordering::Release);
        }
        if let Some(w) = c.writer.take() {
            let _ = w.shutdown(Shutdown::Both); // the reader ends
        }
        c.waiting.clear();
    });
}

pub fn connected() -> bool {
    with(|c| c.writer.is_some())
}

/// A request ({"op": ...}); `done` gets the answer, or {ok:false, error:"not connected"} at
/// once when there is no connection.
pub fn request(cx: &mut Cx, mut req: Value, done: Option<Done>) {
    let id = with(|c| {
        let id = c.next_id;
        c.next_id += 1;
        id
    });
    req.set("id", id.into());
    let mut line = req.dump();
    line.push('\n');
    let sent = with(|c| c.writer.as_mut().is_some_and(|w| w.write_all(line.as_bytes()).is_ok()));
    // (an answer is posted to this thread, so it cannot come before the entry is made)
    match (sent, done) {
        (true, Some(d)) => {
            with(|c| c.waiting.insert(id, d));
        }
        (false, Some(d)) => d(cx, &gone()),
        _ => {}
    }
}

/// What the app says unasked ({"ev": "picked", ...}).
pub fn on_event(f: fn(&mut Cx, &Value)) {
    with(|c| c.event = Some(f));
}

/// Called when the connection drops.
pub fn on_closed(f: fn(&mut Cx)) {
    with(|c| c.closed = Some(f));
}
