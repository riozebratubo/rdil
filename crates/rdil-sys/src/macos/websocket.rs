//! NSURLSessionWebSocketTask for rdil-net's macOS WebSocket (DIL's dil_net_ws_apple.mm),
//! behind a safe surface: [`open`] connects and waits for the handshake; a [`WsTask`]
//! sends, pings and receives one message at a time, each call waiting for its completion
//! handler.
//!
//! A completion handler is a block of our own: a literal with one captured word, a
//! pointer to an `Arc` of the waiter, released by the block's function when it runs (once,
//! as NSURLSession calls each handler once). The system copies the block to the heap;
//! a plain pointer needs no copy helper.

#![allow(clippy::undocumented_unsafe_blocks)]

use super::objc::{self, class, msg, ns_string, string_of, Class, Id, Sel};
use super::urlsession::{check_trust_for, TlsCheck};
use core::ffi::c_void;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

use super::oneshot::{Descriptor, Literal, Waiter, block_for, take_waiter};
const CHALLENGE_USE_CREDENTIAL: isize = 0;
const CHALLENGE_DEFAULT: isize = 1;
const CHALLENGE_CANCEL: isize = 2;
const CLOSE_CODE_INVALID: isize = 0;
const NSURL_ERROR_CANCELLED: isize = -999;

static ERROR_DESC: Descriptor = Descriptor { reserved: 0, size: size_of::<Literal>(), signature: c"v@?@".as_ptr() };
static MESSAGE_DESC: Descriptor = Descriptor { reserved: 0, size: size_of::<Literal>(), signature: c"v@?@@".as_ptr() };

/// `^(NSError*)`: whether it went.
extern "C" fn on_error_only(block: *const Literal, error: Id) {
    // SAFETY: a literal of block_for with a Waiter<bool>.
    let w = unsafe { take_waiter::<bool>(block) };
    w.set(error.is_null());
}

/// What a receive came to.
#[derive(Debug)]
pub enum Received {
    Text(String),
    Binary(Vec<u8>),
    /// the connection is closed: the code and reason, when the other side sent one
    Closed(i32, String),
    Failed(String),
}

struct Got {
    kind: isize,
    text: String,
    data: Vec<u8>,
    error: Option<(isize, String)>,
}

/// `^(NSURLSessionWebSocketMessage*, NSError*)`.
extern "C" fn on_message(block: *const Literal, m: Id, error: Id) {
    // SAFETY: a literal of block_for with a Waiter<Got>.
    let w = unsafe { take_waiter::<Got>(block) };
    let mut g = Got { kind: -1, text: String::new(), data: Vec::new(), error: None };
    if !m.is_null() {
        g.kind = msg!(isize; m, "type");
        if g.kind == 1 {
            g.text = string_of(msg!(Id; m, "string"));
        } else {
            g.data = bytes_of(msg!(Id; m, "data"));
        }
    }
    if !error.is_null() {
        let code: isize = msg!(isize; error, "code");
        g.error = Some((code, string_of(msg!(Id; error, "localizedDescription"))));
    }
    w.set(g);
}

fn bytes_of(d: Id) -> Vec<u8> {
    if d.is_null() {
        return Vec::new();
    }
    let n: usize = msg!(usize; d, "length");
    let p: *const u8 = msg!(*const u8; d, "bytes");
    if p.is_null() || n == 0 {
        return Vec::new();
    }
    // SAFETY: an NSData's own bytes and length.
    unsafe { core::slice::from_raw_parts(p, n) }.to_vec()
}

fn ns_data(b: &[u8]) -> Id {
    msg!(Id; class(c"NSData"), "dataWithBytes:length:", b.as_ptr() => *const u8, b.len() => usize)
}

// ---- the delegate ----

#[derive(Default)]
struct DelegateState {
    opened: bool,
    finished: bool,
    protocol: String,
    error: Option<(String, isize, String)>,
    trust: Option<Result<(), String>>,
}

struct Shared {
    st: Mutex<DelegateState>,
    cv: Condvar,
    tls: Option<TlsCheck>,
}

static SLOT: OnceLock<isize> = OnceLock::new();

fn shared_of(this: Id) -> Option<&'static Shared> {
    let p = objc::slot_get(this, *SLOT.get()?) as *const Shared;
    // SAFETY: the slot holds an Arc<Shared> leaked for the delegate's life.
    (!p.is_null()).then(|| unsafe { &*p })
}

extern "C" fn did_open(this: Id, _: Sel, _: Id, _: Id, protocol: Id) {
    if let Some(s) = shared_of(this) {
        let mut st = s.st.lock().unwrap_or_else(|p| p.into_inner());
        st.opened = true;
        st.protocol = string_of(protocol);
        s.cv.notify_all();
    }
}

extern "C" fn did_close(this: Id, _: Sel, _: Id, _: Id, _: isize, _: Id) {
    if let Some(s) = shared_of(this) {
        s.st.lock().unwrap_or_else(|p| p.into_inner()).finished = true;
        s.cv.notify_all();
    }
}

extern "C" fn did_complete(this: Id, _: Sel, _: Id, _: Id, error: Id) {
    if let Some(s) = shared_of(this) {
        let mut st = s.st.lock().unwrap_or_else(|p| p.into_inner());
        if !error.is_null() {
            let code: isize = msg!(isize; error, "code");
            st.error = Some((string_of(msg!(Id; error, "domain")), code, string_of(msg!(Id; error, "localizedDescription"))));
        }
        st.finished = true;
        s.cv.notify_all();
    }
}

/// Calls a completion handler block with `(NSInteger, id)`.
///
/// # Safety
/// `block` is a live block of that signature.
unsafe fn call_disposition(block: Id, a: isize, b: Id) {
    // SAFETY: per the contract; a block's invoke takes the block first.
    unsafe {
        let l = block as *const Literal;
        let f: extern "C" fn(Id, isize, Id) = core::mem::transmute((*l).invoke);
        f(block, a, b);
    }
}

extern "C" fn did_challenge(this: Id, _: Sel, _: Id, _: Id, ch: Id, done: Id) {
    let ps: Id = msg!(Id; ch, "protectionSpace");
    let method = string_of(msg!(Id; ps, "authenticationMethod"));
    let s = shared_of(this);
    if let (true, Some(s)) = (method == "NSURLAuthenticationMethodServerTrust", s.filter(|s| s.tls.is_some())) {
        let trust: *const c_void = msg!(*const c_void; ps, "serverTrust");
        let host = string_of(msg!(Id; ps, "host"));
        let (_, verdict) = check_trust_for(trust, &host, s.tls.as_ref().expect("filtered"));
        let ok = verdict.is_ok();
        s.st.lock().unwrap_or_else(|p| p.into_inner()).trust = Some(verdict);
        if ok {
            let cred: Id = msg!(Id; class(c"NSURLCredential"), "credentialForTrust:", trust => *const c_void);
            // SAFETY: the completion handler of (disposition, NSURLCredential*).
            unsafe { call_disposition(done, CHALLENGE_USE_CREDENTIAL, cred) };
        } else {
            // SAFETY: as above.
            unsafe { call_disposition(done, CHALLENGE_CANCEL, core::ptr::null_mut()) };
        }
        return;
    }
    // SAFETY: as above.
    unsafe { call_disposition(done, CHALLENGE_DEFAULT, core::ptr::null_mut()) };
}

fn delegate_class() -> Class {
    static CLS: OnceLock<usize> = OnceLock::new();
    *CLS.get_or_init(|| {
        let name = c"RdilWsDelegate";
        let existing = class(name);
        let cls = if !existing.is_null() {
            existing
        } else {
            let Some(mut b) = objc::ClassBuilder::new(name, c"NSObject") else { return 0 };
            b.add_slot(c"rdilWs");
            b.add_protocol(c"NSURLSessionWebSocketDelegate");
            // SAFETY: each imp's signature is the one its type string encodes, as the
            // delegate protocols declare them.
            unsafe {
                b.add(objc::sel!("URLSession:webSocketTask:didOpenWithProtocol:"), core::mem::transmute(did_open as extern "C" fn(Id, Sel, Id, Id, Id)), c"v@:@@@");
                b.add(objc::sel!("URLSession:webSocketTask:didCloseWithCode:reason:"), core::mem::transmute(did_close as extern "C" fn(Id, Sel, Id, Id, isize, Id)), c"v@:@@q@");
                b.add(objc::sel!("URLSession:task:didCompleteWithError:"), core::mem::transmute(did_complete as extern "C" fn(Id, Sel, Id, Id, Id)), c"v@:@@@");
                b.add(objc::sel!("URLSession:task:didReceiveChallenge:completionHandler:"), core::mem::transmute(did_challenge as extern "C" fn(Id, Sel, Id, Id, Id, Id)), c"v@:@@@@?");
            }
            b.register()
        };
        let _ = SLOT.set(objc::slot_offset(cls, c"rdilWs"));
        cls as usize
    }) as Class
}

// ---- the connection ----

pub struct OpenSpec {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub timeout: f64,
    pub max_message: usize,
    pub tls: Option<TlsCheck>,
}

/// Why a handshake did not end in an open connection.
pub struct OpenFailed {
    /// NSError's domain and code, when there was one
    pub error: Option<(String, isize, String)>,
    /// the app's own TLS check refused it
    pub tls: Option<String>,
    pub status: i32,
    pub headers: Vec<(String, String)>,
}

pub struct WsTask {
    session: objc::Obj,
    task: objc::Obj,
    shared: Arc<Shared>,
    pub protocol: String,
    pub headers: Vec<(String, String)>,
}

// SAFETY: NSURLSession's objects are safe to message from any thread; the rest is
// Arc/Mutex.
unsafe impl Send for WsTask {}
// SAFETY: as above.
unsafe impl Sync for WsTask {}

/// What cancels a task from another thread (while it is being opened).
pub struct Canceller(Id);
// SAFETY: -[NSURLSessionTask cancel] is safe from any thread; the task is retained by the
// session for as long as it runs.
unsafe impl Send for Canceller {}
// SAFETY: as above.
unsafe impl Sync for Canceller {}

impl Canceller {
    pub fn cancel(&self) {
        let _: () = msg!((); self.0, "cancel");
    }
}

fn response_headers(task: Id) -> (i32, Vec<(String, String)>) {
    let resp: Id = msg!(Id; task, "response");
    if resp.is_null() || !objc::is_kind(resp, c"NSHTTPURLResponse") {
        return (0, Vec::new());
    }
    let status: isize = msg!(isize; resp, "statusCode");
    let fields: Id = msg!(Id; resp, "allHeaderFields");
    let keys: Id = msg!(Id; fields, "allKeys");
    let mut out = Vec::new();
    for k in objc::array_items(keys) {
        let v: Id = msg!(Id; fields, "objectForKey:", k => Id);
        out.push((string_of(k), string_of(msg!(Id; v, "description"))));
    }
    (status as i32, out)
}

/// Connects; `on_task` is handed what cancels it while the handshake runs.
pub fn open(spec: OpenSpec, on_task: &mut dyn FnMut(Option<Arc<Canceller>>)) -> Result<WsTask, OpenFailed> {
    let _pool = objc::Pool::new();
    let fail = |error, tls, status, headers| OpenFailed { error, tls, status, headers };
    let url: Id = msg!(Id; class(c"NSURL"), "URLWithString:", ns_string(&spec.url) => Id);
    if url.is_null() {
        return Err(fail(Some(("NSURLErrorDomain".into(), -1000, format!("not a URL: {}", spec.url))), None, 0, Vec::new()));
    }
    let req: Id = msg!(Id; class(c"NSMutableURLRequest"), "requestWithURL:", url => Id);
    let _: () = msg!((); req, "setTimeoutInterval:", spec.timeout => f64);
    let _: () = msg!((); req, "setHTTPShouldHandleCookies:", objc::yes(false) => objc::Bool);
    for (n, v) in &spec.headers {
        let _: () = msg!((); req, "setValue:forHTTPHeaderField:", ns_string(v) => Id, ns_string(n) => Id);
    }
    let cls = delegate_class();
    let shared = Arc::new(Shared { st: Mutex::new(DelegateState::default()), cv: Condvar::new(), tls: spec.tls });
    let a: Id = msg!(Id; cls as Id, "alloc");
    let d: Id = msg!(Id; a, "init");
    if let Some(off) = SLOT.get() {
        objc::slot_set(d, *off, Arc::into_raw(shared.clone()) as usize);
    }
    let c: Id = msg!(Id; class(c"NSURLSessionConfiguration"), "ephemeralSessionConfiguration");
    let nil: Id = core::ptr::null_mut();
    let _: () = msg!((); c, "setHTTPCookieStorage:", nil => Id);
    let _: () = msg!((); c, "setHTTPShouldSetCookies:", objc::yes(false) => objc::Bool);
    let _: () = msg!((); c, "setURLCache:", nil => Id);
    let qa: Id = msg!(Id; class(c"NSOperationQueue"), "alloc");
    let q: Id = msg!(Id; qa, "init");
    let _: () = msg!((); q, "setMaxConcurrentOperationCount:", 1isize => isize);
    let session: Id = msg!(Id; class(c"NSURLSession"), "sessionWithConfiguration:delegate:delegateQueue:", c => Id, d => Id, q => Id);
    objc::release(q);
    objc::release(d);
    let session = objc::Obj::retain(session);
    let task: Id = msg!(Id; session.id(), "webSocketTaskWithRequest:", req => Id);
    let _: () = msg!((); task, "setMaximumMessageSize:", spec.max_message as isize => isize);
    let task = objc::Obj::retain(task);
    on_task(Some(Arc::new(Canceller(task.id()))));
    let _: () = msg!((); task.id(), "resume");
    let opened = {
        let st = shared.st.lock().unwrap_or_else(|p| p.into_inner());
        let st = shared.cv.wait_while(st, |s| !s.opened && !s.finished).unwrap_or_else(|p| p.into_inner());
        st.opened
    };
    on_task(None);
    let (status, headers) = response_headers(task.id());
    if !opened {
        let st = shared.st.lock().unwrap_or_else(|p| p.into_inner());
        let tls = match &st.trust {
            Some(Err(w)) => Some(w.clone()),
            _ => None,
        };
        let error = st.error.clone();
        drop(st);
        let _: () = msg!((); session.id(), "invalidateAndCancel");
        return Err(fail(error, tls, status, headers));
    }
    let protocol = shared.st.lock().unwrap_or_else(|p| p.into_inner()).protocol.clone();
    Ok(WsTask { session, task, shared, protocol, headers })
}

impl WsTask {
    /// Waits for the message to go.
    pub fn send(&self, binary: bool, data: &[u8]) -> bool {
        let a: Id = msg!(Id; class(c"NSURLSessionWebSocketMessage"), "alloc");
        let m: Id = if binary {
            msg!(Id; a, "initWithData:", ns_data(data) => Id)
        } else {
            msg!(Id; a, "initWithString:", ns_string(&String::from_utf8_lossy(data)) => Id)
        };
        let w: Arc<Waiter<bool>> = Arc::default();
        let block = block_for(on_error_only as *const c_void, &ERROR_DESC, &w);
        let _: () = msg!((); self.task.id(), "sendMessage:completionHandler:", m => Id, (&block as *const Literal) as Id => Id);
        objc::release(m);
        w.wait(None).unwrap_or(false)
    }

    /// A ping, and its pong (30 s at most).
    pub fn ping(&self) -> bool {
        let w: Arc<Waiter<bool>> = Arc::default();
        let block = block_for(on_error_only as *const c_void, &ERROR_DESC, &w);
        let _: () = msg!((); self.task.id(), "sendPingWithPongReceiveHandler:", (&block as *const Literal) as Id => Id);
        w.wait(Some(Duration::from_secs(30))).unwrap_or(false)
    }

    pub fn close(&self, code: i32, reason: &str) {
        let r: Id = if reason.is_empty() { core::ptr::null_mut() } else { ns_data(reason.as_bytes()) };
        let _: () = msg!((); self.task.id(), "cancelWithCloseCode:reason:", (if code != 0 { code } else { 1000 }) as isize => isize, r => Id);
    }

    pub fn abort(&self) {
        let _: () = msg!((); self.task.id(), "cancel");
    }

    /// The next message, waiting for it.
    pub fn receive(&self) -> Received {
        let w: Arc<Waiter<Got>> = Arc::default();
        let block = block_for(on_message as *const c_void, &MESSAGE_DESC, &w);
        let _: () = msg!((); self.task.id(), "receiveMessageWithCompletionHandler:", (&block as *const Literal) as Id => Id);
        let Some(g) = w.wait(None) else { return Received::Failed("no answer".into()) };
        match g.kind {
            1 => return Received::Text(g.text),
            0 => return Received::Binary(g.data),
            _ => {}
        }
        // the close or the failure: the delegate says which (a moment later)
        {
            let st = self.shared.st.lock().unwrap_or_else(|p| p.into_inner());
            let _ = self.shared.cv.wait_timeout_while(st, Duration::from_millis(200), |s| !s.finished);
        }
        let code: isize = msg!(isize; self.task.id(), "closeCode");
        let cancelled = g.error.as_ref().is_some_and(|(c, _)| *c == NSURL_ERROR_CANCELLED);
        if code != CLOSE_CODE_INVALID && !(cancelled && code == 0) {
            let reason = bytes_of(msg!(Id; self.task.id(), "closeReason"));
            return Received::Closed(code as i32, String::from_utf8_lossy(&reason).into_owned());
        }
        Received::Failed(g.error.map_or_else(|| "the connection closed".to_string(), |(_, t)| t))
    }
}

impl Drop for WsTask {
    fn drop(&mut self) {
        let _: () = msg!((); self.task.id(), "cancel");
        let _: () = msg!((); self.session.id(), "invalidateAndCancel");
    }
}
