//! `WebSocket { }`, the declarative face of [`crate::ws`] (DIL's dil_ws_object.h/.cpp).
//!
//! controls/common/web_socket.dil declares it as a `native object` over this class, so a
//! .dil writes
//!
//! ```text
//! WebSocket {
//!     id: live
//!     url: "wss://echo.example.org"
//!     active: true
//!     onTextMessageReceived: { log.text += message }
//! }
//! Button { onClicked: live.sendTextMessage("hi") }
//! ```
//!
//! and rdilc keeps one in an `Rc` beside the component that holds it, reads its properties
//! through the getters, writes them through the setters (with the frame's `Cx`, as every
//! rdil native object's setters and functions take it), and connects its handlers to the
//! signals. Everything runs on the frame thread: the signals are raised from the socket's
//! handlers, which run there.
//!
//! A WebSocket: `status` reads 0 connecting, 1 open, 2 closing,
//! 3 closed, 4 error; a binary message is base64, DIL having no byte type; plain ws:// is
//! refused unless `cleartext` says otherwise. The names are the .dil's (getUrl, setUrl,
//! sendTextMessage), as the declaration gives them.

#![allow(non_snake_case)]

use crate::ws::{self, Options, Socket};
use crate::{base64_decode, base64_encode, Headers};
use rdil_ui::Cx;
use std::cell::RefCell;
use std::rc::{Rc, Weak};

pub const CONNECTING: i32 = 0;
pub const OPEN: i32 = 1;
pub const CLOSING: i32 = 2;
pub const CLOSED: i32 = 3;
pub const ERROR: i32 = 4;

type Slots<A> = RefCell<Vec<Box<dyn Fn(A)>>>;

#[derive(Default)]
struct Signals {
    opened: Slots<String>,
    text: Slots<String>,
    binary: Slots<String>,
    closed: Slots<(i32, String)>,
    error: Slots<String>,
    status: Slots<i32>,
}

fn raise<A: Clone>(s: &Slots<A>, a: A) {
    for f in s.borrow().iter() {
        f(a.clone());
    }
}

struct State {
    sock: Socket,
    url: String,
    active: bool,
    protocols: String,
    origin: String,
    cleartext: bool,
    ping_ms: i32,
    proxy: String,
    headers: Headers,
    status: i32,
    error: String,
    protocol: String,
    close_code: i32,
    close_reason: String,
    /// which socket the handlers belong to
    generation: u32,
}

impl Default for State {
    fn default() -> Self {
        State { sock: Socket::default(), url: String::new(), active: false, protocols: String::new(), origin: String::new(), cleartext: false, ping_ms: 0, proxy: String::new(), headers: Headers::default(), status: CLOSED, error: String::new(), protocol: String::new(), close_code: 0, close_reason: String::new(), generation: 0 }
    }
}

struct Inner {
    st: RefCell<State>,
    sig: Signals,
}

/// The class web_socket.dil names. Closed (1001, going away) when the component holding it
/// goes.
pub struct WebSocketClient {
    inner: Rc<Inner>,
}

impl Default for WebSocketClient {
    fn default() -> Self {
        WebSocketClient { inner: Rc::new(Inner { st: RefCell::new(State::default()), sig: Signals::default() }) }
    }
}

impl Drop for WebSocketClient {
    fn drop(&mut self) {
        let st = self.inner.st.borrow();
        if st.sock.valid() && matches!(st.status, CONNECTING | OPEN) {
            st.sock.close(ws::GOING_AWAY, "");
        }
    }
}

fn set_status(inner: &Inner, s: i32) {
    {
        let mut st = inner.st.borrow_mut();
        if st.status == s {
            return;
        }
        st.status = s;
    }
    raise(&inner.sig.status, s);
}

impl WebSocketClient {
    // ---- properties the .dil writes ----

    pub fn getUrl(&self) -> String {
        self.inner.st.borrow().url.clone()
    }

    /// Changed while active: the old connection closes and the new one opens.
    pub fn setUrl(&self, cx: &mut Cx, url: String) {
        let active = {
            let mut st = self.inner.st.borrow_mut();
            if st.url == url {
                return;
            }
            st.url = url;
            st.active
        };
        if active {
            self.stop(ws::GOING_AWAY, "");
            self.start(cx);
        }
    }

    pub fn getActive(&self) -> bool {
        self.inner.st.borrow().active
    }

    /// true opens (once there is a url), false closes. Starts false.
    pub fn setActive(&self, cx: &mut Cx, on: bool) {
        {
            let mut st = self.inner.st.borrow_mut();
            if st.active == on {
                return;
            }
            st.active = on;
        }
        if on {
            self.start(cx);
        } else {
            self.stop(ws::NORMAL, "");
        }
    }

    pub fn getRequestedProtocols(&self) -> String {
        self.inner.st.borrow().protocols.clone()
    }
    pub fn setRequestedProtocols(&self, _cx: &mut Cx, list: String) {
        self.inner.st.borrow_mut().protocols = list;
    }
    pub fn getOrigin(&self) -> String {
        self.inner.st.borrow().origin.clone()
    }
    pub fn setOrigin(&self, _cx: &mut Cx, origin: String) {
        self.inner.st.borrow_mut().origin = origin;
    }
    pub fn getCleartext(&self) -> bool {
        self.inner.st.borrow().cleartext
    }
    pub fn setCleartext(&self, _cx: &mut Cx, on: bool) {
        self.inner.st.borrow_mut().cleartext = on;
    }
    pub fn getPingInterval(&self) -> i32 {
        self.inner.st.borrow().ping_ms
    }
    pub fn setPingInterval(&self, _cx: &mut Cx, ms: i32) {
        self.inner.st.borrow_mut().ping_ms = ms;
    }
    pub fn getProxy(&self) -> String {
        self.inner.st.borrow().proxy.clone()
    }
    pub fn setProxy(&self, _cx: &mut Cx, proxy: String) {
        self.inner.st.borrow_mut().proxy = proxy;
    }

    // ---- what it reports ----

    pub fn getStatus(&self) -> i32 {
        self.inner.st.borrow().status
    }
    pub fn getStatusText(&self) -> String {
        match self.getStatus() {
            CONNECTING => "connecting",
            OPEN => "open",
            CLOSING => "closing",
            CLOSED => "closed",
            ERROR => "error",
            _ => "?",
        }
        .to_string()
    }
    pub fn getErrorString(&self) -> String {
        self.inner.st.borrow().error.clone()
    }
    pub fn getProtocol(&self) -> String {
        self.inner.st.borrow().protocol.clone()
    }
    pub fn getCloseCode(&self) -> i32 {
        self.inner.st.borrow().close_code
    }
    pub fn getCloseReason(&self) -> String {
        self.inner.st.borrow().close_reason.clone()
    }
    pub fn getBufferedAmount(&self) -> i32 {
        self.inner.st.borrow().sock.buffered() as i32
    }
    pub fn getHandshakeStatus(&self) -> i32 {
        let st = self.inner.st.borrow();
        if st.sock.valid() { st.sock.handshake_status() } else { 0 }
    }

    // ---- what a handler calls ----

    /// Open now (with the current url), whatever `active` says.
    pub fn open(&self, cx: &mut Cx) {
        self.stop(ws::GOING_AWAY, "");
        self.start(cx);
    }

    pub fn close(&self, _cx: &mut Cx) {
        self.stop(ws::NORMAL, "");
    }

    pub fn closeWith(&self, _cx: &mut Cx, code: i32, reason: String) {
        self.stop(code, &reason);
    }

    /// Refused (false) while not open.
    pub fn sendTextMessage(&self, _cx: &mut Cx, text: String) -> bool {
        let st = self.inner.st.borrow();
        st.sock.valid() && st.status == OPEN && st.sock.send_text(&text)
    }

    pub fn sendBinaryMessage(&self, _cx: &mut Cx, b64: String) -> bool {
        let Some(bytes) = base64_decode(&b64) else { return false };
        let st = self.inner.st.borrow();
        st.sock.valid() && st.status == OPEN && st.sock.send_binary(&bytes)
    }

    /// A header for the next handshake ("" removes it).
    pub fn setHeader(&self, _cx: &mut Cx, name: String, value: String) {
        let mut st = self.inner.st.borrow_mut();
        if value.is_empty() {
            st.headers.remove(&name);
        } else {
            st.headers.set(&name, &value);
        }
    }

    // ---- signals ----

    pub fn on_opened(&self, f: Box<dyn Fn(String)>) {
        self.inner.sig.opened.borrow_mut().push(f);
    }
    pub fn on_text_message_received(&self, f: Box<dyn Fn(String)>) {
        self.inner.sig.text.borrow_mut().push(f);
    }
    pub fn on_binary_message_received(&self, f: Box<dyn Fn(String)>) {
        self.inner.sig.binary.borrow_mut().push(f);
    }
    pub fn on_closed(&self, f: Box<dyn Fn(i32, String)>) {
        self.inner.sig.closed.borrow_mut().push(Box::new(move |(c, r)| f(c, r)));
    }
    pub fn on_error_occurred(&self, f: Box<dyn Fn(String)>) {
        self.inner.sig.error.borrow_mut().push(f);
    }
    pub fn on_status_changed(&self, f: Box<dyn Fn(i32)>) {
        self.inner.sig.status.borrow_mut().push(f);
    }

    // ---- the socket ----

    fn start(&self, cx: &mut Cx) {
        let (url, o, made) = {
            let mut st = self.inner.st.borrow_mut();
            if st.url.is_empty() {
                return;
            }
            let mut o = Options { headers: st.headers.clone(), origin: st.origin.clone(), ping_interval_ms: st.ping_ms, proxy: st.proxy.clone(), ..Options::default() };
            o.tls.allow_cleartext = st.cleartext;
            o.protocols = st.protocols.split(',').map(|p| p.trim_matches(' ').to_string()).filter(|p| !p.is_empty()).collect();
            st.error.clear();
            st.protocol.clear();
            st.close_code = 0;
            st.close_reason.clear();
            st.generation = st.generation.wrapping_add(1);
            (st.url.clone(), o, st.generation)
        };
        let sock = Socket::open(cx, &url, o);
        self.inner.st.borrow_mut().sock = sock.clone();
        set_status(&self.inner, CONNECTING);
        let mine = move |w: &Weak<Inner>| w.upgrade().filter(|i| i.st.borrow().generation == made);
        let w = Rc::downgrade(&self.inner);
        sock.on_open(cx, move |_, protocol| {
            let Some(i) = mine(&w) else { return };
            i.st.borrow_mut().protocol = protocol.to_string();
            set_status(&i, OPEN);
            raise(&i.sig.opened, protocol.to_string());
        });
        let w = Rc::downgrade(&self.inner);
        sock.on_message(cx, move |_, m| {
            let Some(i) = mine(&w) else { return };
            if m.binary {
                raise(&i.sig.binary, base64_encode(&m.data));
            } else {
                raise(&i.sig.text, m.text());
            }
        });
        let w = Rc::downgrade(&self.inner);
        sock.on_error(cx, move |_, _, message| {
            let Some(i) = mine(&w) else { return };
            i.st.borrow_mut().error = message.to_string();
            raise(&i.sig.error, message.to_string());
        });
        let w = Rc::downgrade(&self.inner);
        sock.on_close(cx, move |_, code, reason| {
            let Some(i) = mine(&w) else { return };
            let failed = {
                let mut st = i.st.borrow_mut();
                st.close_code = code;
                st.close_reason = reason.to_string();
                !st.error.is_empty()
            };
            set_status(&i, if failed { ERROR } else { CLOSED });
            raise(&i.sig.closed, (code, reason.to_string()));
        });
    }

    fn stop(&self, code: i32, reason: &str) {
        let closing = {
            let st = self.inner.st.borrow();
            if !st.sock.valid() {
                return;
            }
            let live = matches!(st.status, CONNECTING | OPEN);
            if live {
                st.sock.close(code, reason);
            }
            live
        };
        if closing {
            set_status(&self.inner, CLOSING);
        }
    }
}
