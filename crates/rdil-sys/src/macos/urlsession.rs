//! NSURLSession for rdil-net's macOS backend (DIL's dil_net_apple.mm), behind a safe
//! surface: [`start`] makes a task from a [`Spec`], and the worker that performs the hop
//! takes its [`Event`]s with [`Task::next`], feeds a streamed body with [`Task::feed`],
//! and stops it with [`Task::cancel`] (from any thread too, through [`Task::canceller`]).
//!
//! One delegate class (RdilNetRouter) routes every callback to its task's queue by task
//! identifier. Redirects are refused (the core follows them). A TLS check of the app's
//! own (pins, a CA of its own, verification off, a pin to report) gets a session of its
//! own, as does a proxy; everything else shares one session. A data event waits while
//! the queue holds 4 MB: the delegate's queue is the one the worker drains.

#![allow(clippy::undocumented_unsafe_blocks)]

use super::cf::{CFArrayGetCount, CFArrayGetValueAtIndex, CFDataGetBytePtr, CFDataGetLength, CFRelease};
use super::objc::{self, class, msg, ns_string, string_of, Class, Id, Sel};
use core::ffi::c_void;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    fn SecTrustCopyCertificateChain(trust: *const c_void) -> *const c_void;
    fn SecCertificateCopyData(cert: *const c_void) -> *const c_void;
    fn SecCertificateCreateWithData(alloc: *const c_void, data: *const c_void) -> *const c_void;
    fn SecTrustSetAnchorCertificates(trust: *const c_void, anchors: *const c_void) -> i32;
    fn SecTrustSetAnchorCertificatesOnly(trust: *const c_void, only: u8) -> i32;
    fn SecPolicyCreateSSL(server: u8, host: *const c_void) -> *const c_void;
    fn SecTrustSetPolicies(trust: *const c_void, policies: *const c_void) -> i32;
    fn SecTrustEvaluateWithError(trust: *const c_void, error: *mut *const c_void) -> u8;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStreamCreateBoundPair(alloc: *const c_void, read: *mut *mut c_void, write: *mut *mut c_void, size: isize);
}

const MAX_QUEUED: usize = 4 << 20;
const RESPONSE_ALLOW: isize = 1;
const CHALLENGE_USE_CREDENTIAL: isize = 0;
const CHALLENGE_DEFAULT: isize = 1;
const CHALLENGE_CANCEL: isize = 2;
const CREDENTIAL_PERSISTENCE_NONE: isize = 0;
const RELOAD_IGNORING_CACHE: usize = 4;

/// What comes back from a task, in order.
#[derive(Debug)]
pub enum Event {
    /// the status, the headers (Set-Cookie split again), the expected length or -1
    Head(i32, Vec<(String, String)>, i64),
    Data(Vec<u8>),
    /// bytes sent, of how many (-1: unknown)
    Sent(i64, i64),
    /// None: it finished; Some: NSError's domain, code and text
    Done(Option<(String, i64, String)>),
}

/// What the app's TLS asks for: checked in the trust challenge.
pub struct TlsCheck {
    pub verify: bool,
    /// certificates to trust alone (DER)
    pub anchors: Vec<Vec<u8>>,
    /// the app's own check of the leaf (pins); Err says why it is refused
    pub leaf: Box<dyn Fn(&[u8]) -> Result<(), String> + Send + Sync>,
}

pub enum Body {
    None,
    /// sent with the request (an empty one for a POST with nothing)
    Whole(Vec<u8>),
    /// fed by the worker (Task::feed); the length when known
    Streamed(i64),
}

pub struct Spec {
    pub url: String,
    pub method: String,
    pub headers: Vec<(String, String)>,
    /// seconds of quiet before it gives up (0: the session's)
    pub timeout: f64,
    pub body: Body,
    pub proxy: Option<(String, i32)>,
    pub proxy_login: Option<(String, String)>,
    /// Some: a session of its own, the trust challenge answered by this
    pub tls: Option<TlsCheck>,
}

#[derive(Default)]
struct BodyState {
    chunks: VecDeque<Vec<u8>>,
    ended: bool,
    /// a second stream was asked for: the worker rewinds, then answers
    rewind_asked: bool,
    rewind_answer: Option<bool>,
    feeders: u32,
}

#[derive(Default)]
struct Queue {
    q: VecDeque<Event>,
    queued: usize,
}

struct Shared {
    q: Mutex<Queue>,
    cv: Condvar,
    space: Condvar,
    stopped: AtomicBool,
    body: Mutex<BodyState>,
    body_cv: Condvar,
    tls: Option<TlsCheck>,
    trust: Mutex<Option<(Vec<u8>, Result<(), String>)>>,
    proxy_login: Option<(String, String)>,
}

impl Shared {
    fn push(&self, e: Event) {
        let mut g = self.q.lock().unwrap_or_else(|p| p.into_inner());
        if let Event::Data(d) = &e {
            while g.queued >= MAX_QUEUED && !self.stopped.load(Ordering::Acquire) {
                g = self.space.wait(g).unwrap_or_else(|p| p.into_inner());
            }
            if self.stopped.load(Ordering::Acquire) {
                return;
            }
            g.queued += d.len();
        }
        g.q.push_back(e);
        self.cv.notify_one();
    }
}

/// The delegate's state: each task's shared half, by task identifier.
#[derive(Default)]
struct Router {
    hops: Mutex<HashMap<usize, Arc<Shared>>>,
}

impl Router {
    fn hop(&self, task: Id) -> Option<Arc<Shared>> {
        let id: usize = msg!(usize; task, "taskIdentifier");
        self.hops.lock().unwrap_or_else(|p| p.into_inner()).get(&id).cloned()
    }
}

/// A streamed body's source, on the worker.
pub trait Feed {
    /// Fills `buf`; 0 at the end.
    fn pull(&mut self, buf: &mut [u8]) -> usize;
    /// From its first byte again; false when it cannot be.
    fn rewind(&mut self) -> bool;
}

/// One task, from the worker's side.
pub struct Task {
    shared: Arc<Shared>,
    task: objc::Obj,
    router: Arc<Router>,
    /// a session of its own, invalidated when the task is done with
    own_session: Option<objc::Obj>,
}

// SAFETY: the task and session objects are NSURLSession's, safe to message from any thread;
// the rest is Arc/Mutex.
unsafe impl Send for Task {}

/// A Send handle that cancels a task.
struct TaskRef(Id);
// SAFETY: -[NSURLSessionTask cancel] is safe from any thread; the object is retained by
// the closure's owner (the Task) for as long as the closure may run (the core takes it away
// before the Task goes).
unsafe impl Send for TaskRef {}
// SAFETY: as above.
unsafe impl Sync for TaskRef {}

impl Task {
    /// The next event, waiting up to `ms`.
    pub fn next(&self, ms: u64) -> Option<Event> {
        let mut g = self.shared.q.lock().unwrap_or_else(|p| p.into_inner());
        if g.q.is_empty() {
            g = self.shared.cv.wait_timeout(g, Duration::from_millis(ms)).unwrap_or_else(|p| p.into_inner()).0;
        }
        let e = g.q.pop_front()?;
        if let Event::Data(d) = &e {
            g.queued -= d.len();
            self.shared.space.notify_all();
        }
        Some(e)
    }

    /// Keeps a streamed body flowing: called by the worker between events (the source is
    /// rewound when the system asks for the body a second time).
    pub fn feed(&self, src: &mut dyn Feed) {
        let mut b = self.shared.body.lock().unwrap_or_else(|p| p.into_inner());
        if b.rewind_asked {
            b.rewind_asked = false;
            let ok = src.rewind();
            if ok {
                b.chunks.clear();
                b.ended = false;
            }
            b.rewind_answer = Some(ok);
            self.shared.body_cv.notify_all();
        }
        while b.feeders > 0 && !b.ended && b.chunks.len() < 4 && !self.shared.stopped.load(Ordering::Acquire) {
            let mut buf = vec![0u8; 16384];
            let n = src.pull(&mut buf);
            if n == 0 {
                b.ended = true;
            } else {
                buf.truncate(n);
                b.chunks.push_back(buf);
            }
            self.shared.body_cv.notify_all();
        }
    }

    /// The trust check's outcome, when there was one: the leaf, and whether it was taken.
    pub fn trust(&self) -> Option<(Vec<u8>, Result<(), String>)> {
        self.shared.trust.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    pub fn cancel(&self) {
        self.stop();
        let _: () = msg!((); self.task.id(), "cancel");
    }

    /// No more data is wanted (a waiting delegate is let go).
    pub fn stop(&self) {
        self.shared.stopped.store(true, Ordering::Release);
        self.shared.space.notify_all();
        self.shared.body_cv.notify_all();
    }

    /// What cancels it from another thread (for as long as the Task lives).
    pub fn canceller(&self) -> Arc<dyn Fn() + Send + Sync> {
        let t = TaskRef(self.task.id());
        let shared = self.shared.clone();
        Arc::new(move || {
            let t = &t;
            shared.stopped.store(true, Ordering::Release);
            shared.space.notify_all();
            let _: () = msg!((); t.0, "cancel");
        })
    }
}

impl Drop for Task {
    fn drop(&mut self) {
        self.stop();
        let id: usize = msg!(usize; self.task.id(), "taskIdentifier");
        self.router.hops.lock().unwrap_or_else(|p| p.into_inner()).remove(&id);
        if let Some(s) = &self.own_session {
            let _: () = msg!((); s.id(), "finishTasksAndInvalidate");
        }
    }
}

// ---- blocks the delegate is handed ----

#[repr(C)]
struct BlockLayout {
    isa: *const c_void,
    flags: i32,
    reserved: i32,
    invoke: *const c_void,
}

/// Calls a completion handler block with `(NSInteger, id)`.
///
/// # Safety
/// `block` is a live block of that signature.
unsafe fn call_disposition(block: Id, a: isize, b: Id) {
    // SAFETY: per the contract; a block's invoke takes the block first.
    unsafe {
        let l = block as *const BlockLayout;
        let f: extern "C" fn(Id, isize, Id) = core::mem::transmute((*l).invoke);
        f(block, a, b);
    }
}

/// Calls a completion handler block with `(id)`.
///
/// # Safety
/// As above.
unsafe fn call_with_object(block: Id, a: Id) {
    // SAFETY: per the contract.
    unsafe {
        let l = block as *const BlockLayout;
        let f: extern "C" fn(Id, Id) = core::mem::transmute((*l).invoke);
        f(block, a);
    }
}

/// Calls a completion handler block with `(NSInteger)`.
///
/// # Safety
/// As above.
unsafe fn call_with_int(block: Id, a: isize) {
    // SAFETY: per the contract.
    unsafe {
        let l = block as *const BlockLayout;
        let f: extern "C" fn(Id, isize) = core::mem::transmute((*l).invoke);
        f(block, a);
    }
}

// ---- the delegate ----

static ROUTER_SLOT: OnceLock<isize> = OnceLock::new();

fn router_of(this: Id) -> Option<&'static Router> {
    let off = *ROUTER_SLOT.get()?;
    let p = objc::slot_get(this, off) as *const Router;
    // SAFETY: the slot holds an Arc<Router> leaked for the delegate's life (routers are
    // never freed: one shared, one per special session, small).
    (!p.is_null()).then(|| unsafe { &*p })
}

fn nsdata_bytes(d: Id) -> Vec<u8> {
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

/// "a=1; Path=/, b=2" back into its Set-Cookie lines (Foundation folds them with commas).
fn split_set_cookies(folded: &str, out: &mut Vec<(String, String)>) {
    let b = folded.as_bytes();
    let mut start = 0;
    for i in 0..b.len() {
        if b[i] != b',' {
            continue;
        }
        let mut j = i + 1;
        while j < b.len() && b[j] == b' ' {
            j += 1;
        }
        let mut k = j;
        while k < b.len() && !matches!(b[k], b'=' | b';' | b',' | b' ') {
            k += 1;
        }
        if k > j && k < b.len() && b[k] == b'=' {
            out.push(("Set-Cookie".into(), folded[start..i].to_string()));
            start = j;
        }
    }
    out.push(("Set-Cookie".into(), folded[start..].to_string()));
}

extern "C" fn will_redirect(_: Id, _: Sel, _: Id, _: Id, _: Id, _: Id, done: Id) {
    // SAFETY: AppKit's completion handler of (NSURLRequest*).
    unsafe { call_with_object(done, core::ptr::null_mut()) };
}

extern "C" fn did_receive_response(this: Id, _: Sel, _: Id, task: Id, resp: Id, done: Id) {
    if let Some(h) = router_of(this).and_then(|r| r.hop(task)) {
        if objc::is_kind(resp, c"NSHTTPURLResponse") {
            let status: isize = msg!(isize; resp, "statusCode");
            let fields: Id = msg!(Id; resp, "allHeaderFields");
            let keys: Id = msg!(Id; fields, "allKeys");
            let mut headers = Vec::new();
            for k in objc::array_items(keys) {
                let v: Id = msg!(Id; fields, "objectForKey:", k => Id);
                let (name, value) = (string_of(k), string_of(msg!(Id; v, "description")));
                if name.eq_ignore_ascii_case("Set-Cookie") {
                    split_set_cookies(&value, &mut headers);
                } else {
                    headers.push((name, value));
                }
            }
            let expected: i64 = msg!(i64; resp, "expectedContentLength");
            h.push(Event::Head(status as i32, headers, expected));
        }
    }
    // SAFETY: the completion handler of (NSURLSessionResponseDisposition).
    unsafe { call_with_int(done, RESPONSE_ALLOW) };
}

extern "C" fn did_receive_data(this: Id, _: Sel, _: Id, task: Id, data: Id) {
    if let Some(h) = router_of(this).and_then(|r| r.hop(task)) {
        h.push(Event::Data(nsdata_bytes(data)));
    }
}

extern "C" fn did_send_body(this: Id, _: Sel, _: Id, task: Id, _: i64, sent: i64, total: i64) {
    if let Some(h) = router_of(this).and_then(|r| r.hop(task)) {
        h.push(Event::Sent(sent, if total > 0 { total } else { -1 }));
    }
}

/// The streamed body: a bound pair, its writing end fed on a thread of its own from the
/// chunks the worker pulls.
extern "C" fn need_body_stream(this: Id, _: Sel, _: Id, task: Id, done: Id) {
    let Some(h) = router_of(this).and_then(|r| r.hop(task)) else {
        // SAFETY: the completion handler of (NSInputStream*).
        unsafe { call_with_object(done, core::ptr::null_mut()) };
        return;
    };
    {
        let mut b = h.body.lock().unwrap_or_else(|p| p.into_inner());
        if h.stopped.load(Ordering::Acquire) {
            drop(b);
            // SAFETY: as above.
            unsafe { call_with_object(done, core::ptr::null_mut()) };
            return;
        }
        if b.feeders > 0 {
            // a second stream: the worker rewinds the body first, or says it cannot
            b.rewind_asked = true;
            b.rewind_answer = None;
            let (g, _) = h.body_cv.wait_timeout_while(b, Duration::from_secs(30), |b| b.rewind_answer.is_none() && !h.stopped.load(Ordering::Acquire)).unwrap_or_else(|p| p.into_inner());
            b = g;
            if b.rewind_answer != Some(true) {
                drop(b);
                // SAFETY: as above.
                unsafe { call_with_object(done, core::ptr::null_mut()) };
                return;
            }
        }
        b.feeders += 1;
    }
    let (mut rs, mut ws): (*mut c_void, *mut c_void) = (core::ptr::null_mut(), core::ptr::null_mut());
    // SAFETY: two out-pointers; the pair is released by the streams' owners below.
    unsafe { CFStreamCreateBoundPair(core::ptr::null(), &mut rs, &mut ws, 65536) };
    if rs.is_null() || ws.is_null() {
        // SAFETY: as above.
        unsafe { call_with_object(done, core::ptr::null_mut()) };
        return;
    }
    let out = WriteEnd(ws as Id);
    std::thread::spawn(move || {
        let _pool = objc::Pool::new();
        let out = out;
        let _: () = msg!((); out.0, "open");
        'feed: loop {
            let chunk = {
                let b = h.body.lock().unwrap_or_else(|p| p.into_inner());
                let (mut b, _) = h.body_cv.wait_timeout_while(b, Duration::from_millis(200), |b| b.chunks.is_empty() && !b.ended && !h.stopped.load(Ordering::Acquire)).unwrap_or_else(|p| p.into_inner());
                if h.stopped.load(Ordering::Acquire) {
                    break;
                }
                match b.chunks.pop_front() {
                    Some(c) => {
                        h.body_cv.notify_all();
                        c
                    }
                    None if b.ended => break,
                    None => continue,
                }
            };
            let mut at = 0;
            while at < chunk.len() {
                if h.stopped.load(Ordering::Acquire) {
                    break 'feed;
                }
                let w: isize = msg!(isize; out.0, "write:maxLength:", chunk[at..].as_ptr() => *const u8, chunk.len() - at => usize);
                if w <= 0 {
                    break 'feed;
                }
                at += w as usize;
            }
        }
        let _: () = msg!((); out.0, "close");
        objc::release(out.0);
    });
    // SAFETY: the reading end, handed over (autoreleased: the session retains it).
    unsafe { call_with_object(done, objc::autorelease(rs as Id)) };
}

struct WriteEnd(Id);
// SAFETY: an NSOutputStream used from the one thread it is moved to.
unsafe impl Send for WriteEnd {}

extern "C" fn did_complete(this: Id, _: Sel, _: Id, task: Id, error: Id) {
    if let Some(h) = router_of(this).and_then(|r| r.hop(task)) {
        let e = (!error.is_null()).then(|| {
            let code: isize = msg!(isize; error, "code");
            (string_of(msg!(Id; error, "domain")), code as i64, string_of(msg!(Id; error, "localizedDescription")))
        });
        h.push(Event::Done(e));
    }
}

fn credential(user: &str, password: &str) -> Id {
    msg!(Id; class(c"NSURLCredential"), "credentialWithUser:password:persistence:", ns_string(user) => Id, ns_string(password) => Id, CREDENTIAL_PERSISTENCE_NONE => isize)
}

/// The server's trust, when the request's TLS is its own (pins, a CA of its own,
/// verification off): checked, and the handshake ended here when it does not hold.
fn answer_trust(h: Option<Arc<Shared>>, ps: Id, done: Id) {
    let Some(h) = h.filter(|h| h.tls.is_some()) else {
        // SAFETY: the completion handler of (disposition, NSURLCredential*).
        unsafe { call_disposition(done, CHALLENGE_DEFAULT, core::ptr::null_mut()) };
        return;
    };
    let trust: *const c_void = msg!(*const c_void; ps, "serverTrust");
    let host = string_of(msg!(Id; ps, "host"));
    let tls = h.tls.as_ref().expect("filtered");
    let (leaf, verdict) = check_trust(trust, &host, tls);
    let ok = verdict.is_ok();
    *h.trust.lock().unwrap_or_else(|p| p.into_inner()) = Some((leaf, verdict));
    if !ok {
        // nothing has been sent: the handshake ends here
        // SAFETY: as above.
        unsafe { call_disposition(done, CHALLENGE_CANCEL, core::ptr::null_mut()) };
        return;
    }
    let cred: Id = msg!(Id; class(c"NSURLCredential"), "credentialForTrust:", trust => *const c_void);
    // SAFETY: as above.
    unsafe { call_disposition(done, CHALLENGE_USE_CREDENTIAL, cred) };
}

/// The session-level challenge: the server's trust, and a proxy's login, for the session's
/// one task. A delegate that has this method may get session-wide challenges here -- the
/// server's trust among them -- rather than at the task's (Apple's rule). This one, made at
/// run time, did: a wrong pin connected (tests/req-live on the Mac, 2026-12-15). DIL's
/// delegate, of the same shape, hears the trust at the task and needs nothing. A request
/// whose TLS is its own has a session of its own, so the one task is that request.
extern "C" fn session_challenge(this: Id, _: Sel, _: Id, ch: Id, done: Id) {
    let one = router_of(this).and_then(|r| {
        let h = r.hops.lock().unwrap_or_else(|p| p.into_inner());
        if h.len() == 1 { h.values().next().cloned() } else { None }
    });
    let ps: Id = msg!(Id; ch, "protectionSpace");
    if string_of(msg!(Id; ps, "authenticationMethod")) == "NSURLAuthenticationMethodServerTrust" {
        return answer_trust(one, ps, done);
    }
    let is_proxy: objc::Bool = msg!(objc::Bool; ps, "isProxy");
    let failures: isize = msg!(isize; ch, "previousFailureCount");
    if let Some((u, p)) = one.and_then(|h| h.proxy_login.clone()).filter(|_| objc::is(is_proxy) && failures == 0) {
        // SAFETY: the completion handler of (disposition, NSURLCredential*).
        unsafe { call_disposition(done, CHALLENGE_USE_CREDENTIAL, credential(&u, &p)) };
        return;
    }
    // SAFETY: as above.
    unsafe { call_disposition(done, CHALLENGE_DEFAULT, core::ptr::null_mut()) };
}

/// A task's challenge: the server's trust (when the app's TLS is its own) or a proxy's.
extern "C" fn task_challenge(this: Id, _: Sel, _: Id, task: Id, ch: Id, done: Id) {
    let h = router_of(this).and_then(|r| r.hop(task));
    let ps: Id = msg!(Id; ch, "protectionSpace");
    let method = string_of(msg!(Id; ps, "authenticationMethod"));
    if method == "NSURLAuthenticationMethodServerTrust" {
        return answer_trust(h, ps, done);
    }
    let is_proxy: objc::Bool = msg!(objc::Bool; ps, "isProxy");
    let failures: isize = msg!(isize; ch, "previousFailureCount");
    if let Some((u, p)) = h.and_then(|h| h.proxy_login.clone()).filter(|_| objc::is(is_proxy) && failures == 0) {
        // SAFETY: as above.
        unsafe { call_disposition(done, CHALLENGE_USE_CREDENTIAL, credential(&u, &p)) };
        return;
    }
    // SAFETY: as above.
    unsafe { call_disposition(done, CHALLENGE_DEFAULT, core::ptr::null_mut()) };
}

/// The leaf's DER, and whether the trust (anchors of the app's, the SSL policy for the
/// host, then the app's own leaf check) holds. `trust` is a challenge's SecTrustRef.
pub(crate) fn check_trust_for(trust: *const c_void, host: &str, tls: &TlsCheck) -> (Vec<u8>, Result<(), String>) {
    check_trust(trust, host, tls)
}

fn check_trust(trust: *const c_void, host: &str, tls: &TlsCheck) -> (Vec<u8>, Result<(), String>) {
    let mut leaf = Vec::new();
    // SAFETY: a live SecTrustRef from the challenge; every Copy/Create result released once.
    unsafe {
        let chain = SecTrustCopyCertificateChain(trust);
        if !chain.is_null() {
            if CFArrayGetCount(chain.cast()) > 0 {
                let d = SecCertificateCopyData(CFArrayGetValueAtIndex(chain.cast(), 0));
                if !d.is_null() {
                    let n = CFDataGetLength(d.cast()).max(0) as usize;
                    leaf = core::slice::from_raw_parts(CFDataGetBytePtr(d.cast()), n).to_vec();
                    CFRelease(d);
                }
            }
            CFRelease(chain);
        }
        if !tls.anchors.is_empty() {
            let mut certs: Vec<Id> = Vec::new();
            for der in &tls.anchors {
                let c = SecCertificateCreateWithData(core::ptr::null(), ns_data(der) as *const c_void);
                if !c.is_null() {
                    certs.push(objc::autorelease(c as Id));
                }
            }
            if certs.is_empty() {
                return (leaf, Err("the CA certificate could not be read".into()));
            }
            SecTrustSetAnchorCertificates(trust, objc::ns_array(&certs) as *const c_void);
            SecTrustSetAnchorCertificatesOnly(trust, 1);
        }
        if tls.verify || !tls.anchors.is_empty() {
            let policy = SecPolicyCreateSSL(1, ns_string(host) as *const c_void);
            SecTrustSetPolicies(trust, policy);
            CFRelease(policy);
            let mut err: *const c_void = core::ptr::null();
            if SecTrustEvaluateWithError(trust, &mut err) == 0 {
                let why = if err.is_null() { "unknown".to_string() } else { description(err as Id) };
                if !err.is_null() {
                    CFRelease(err);
                }
                return (leaf, Err(format!("the certificate is not trusted: {why}")));
            }
        }
    }
    let verdict = (tls.leaf)(&leaf);
    (leaf, verdict)
}

fn ns_data(b: &[u8]) -> Id {
    msg!(Id; class(c"NSData"), "dataWithBytes:length:", b.as_ptr() => *const u8, b.len() => usize)
}

fn description(err: Id) -> String {
    string_of(msg!(Id; err, "localizedDescription"))
}

/// The delegate class, made once.
fn router_class() -> Class {
    static CLS: OnceLock<usize> = OnceLock::new();
    *CLS.get_or_init(|| {
        let name = c"RdilNetRouter";
        let existing = class(name);
        let cls = if !existing.is_null() {
            existing
        } else {
            let Some(mut b) = objc::ClassBuilder::new(name, c"NSObject") else { return 0 };
            b.add_slot(c"rdilRouter");
            b.add_protocol(c"NSURLSessionDataDelegate");
            // SAFETY: each imp's signature is the one its type string encodes, as the
            // NSURLSession delegate protocols declare them.
            unsafe {
                b.add(objc::sel!("URLSession:task:willPerformHTTPRedirection:newRequest:completionHandler:"), core::mem::transmute(will_redirect as extern "C" fn(Id, Sel, Id, Id, Id, Id, Id)), c"v@:@@@@@?");
                b.add(objc::sel!("URLSession:dataTask:didReceiveResponse:completionHandler:"), core::mem::transmute(did_receive_response as extern "C" fn(Id, Sel, Id, Id, Id, Id)), c"v@:@@@@?");
                b.add(objc::sel!("URLSession:dataTask:didReceiveData:"), core::mem::transmute(did_receive_data as extern "C" fn(Id, Sel, Id, Id, Id)), c"v@:@@@");
                b.add(objc::sel!("URLSession:task:didSendBodyData:totalBytesSent:totalBytesExpectedToSend:"), core::mem::transmute(did_send_body as extern "C" fn(Id, Sel, Id, Id, i64, i64, i64)), c"v@:@@qqq");
                b.add(objc::sel!("URLSession:task:needNewBodyStream:"), core::mem::transmute(need_body_stream as extern "C" fn(Id, Sel, Id, Id, Id)), c"v@:@@@?");
                b.add(objc::sel!("URLSession:task:didCompleteWithError:"), core::mem::transmute(did_complete as extern "C" fn(Id, Sel, Id, Id, Id)), c"v@:@@@");
                b.add(objc::sel!("URLSession:didReceiveChallenge:completionHandler:"), core::mem::transmute(session_challenge as extern "C" fn(Id, Sel, Id, Id, Id)), c"v@:@@@?");
                b.add(objc::sel!("URLSession:task:didReceiveChallenge:completionHandler:"), core::mem::transmute(task_challenge as extern "C" fn(Id, Sel, Id, Id, Id, Id)), c"v@:@@@@?");
            }
            b.register()
        };
        let _ = ROUTER_SLOT.set(objc::slot_offset(cls, c"rdilRouter"));
        cls as usize
    }) as Class
}

/// A delegate object and the router it routes through (leaked: it lives with its session).
fn new_delegate() -> Option<(Id, Arc<Router>)> {
    let cls = router_class();
    if cls.is_null() {
        return None;
    }
    let a: Id = msg!(Id; cls as Id, "alloc");
    let obj: Id = msg!(Id; a, "init");
    let router = Arc::new(Router::default());
    let leaked = Arc::into_raw(router.clone());
    objc::slot_set(obj, *ROUTER_SLOT.get()?, leaked as usize);
    Some((obj, router))
}

fn number(v: i64) -> Id {
    msg!(Id; class(c"NSNumber"), "numberWithLongLong:", v => i64)
}

fn dictionary(pairs: &[(&str, Id)]) -> Id {
    let keys: Vec<Id> = pairs.iter().map(|(k, _)| ns_string(k)).collect();
    let vals: Vec<Id> = pairs.iter().map(|(_, v)| *v).collect();
    msg!(Id; class(c"NSDictionary"), "dictionaryWithObjects:forKeys:count:", vals.as_ptr() => *const Id, keys.as_ptr() => *const Id, keys.len() => usize)
}

fn config(proxy: Option<&(String, i32)>) -> Id {
    let c: Id = msg!(Id; class(c"NSURLSessionConfiguration"), "ephemeralSessionConfiguration");
    let nil: Id = core::ptr::null_mut();
    let _: () = msg!((); c, "setHTTPCookieStorage:", nil => Id);
    let _: () = msg!((); c, "setHTTPShouldSetCookies:", objc::yes(false) => objc::Bool);
    let _: () = msg!((); c, "setURLCache:", nil => Id);
    let _: () = msg!((); c, "setRequestCachePolicy:", RELOAD_IGNORING_CACHE => usize);
    let _: () = msg!((); c, "setTimeoutIntervalForRequest:", 3600.0 => f64);
    let _: () = msg!((); c, "setTimeoutIntervalForResource:", 7.0 * 24.0 * 3600.0 => f64);
    let _: () = msg!((); c, "setWaitsForConnectivity:", objc::yes(false) => objc::Bool);
    let _: () = msg!((); c, "setHTTPMaximumConnectionsPerHost:", 8isize => isize);
    if let Some((host, port)) = proxy {
        let d = dictionary(&[("HTTPEnable", number(1)), ("HTTPProxy", ns_string(host)), ("HTTPPort", number(*port as i64)), ("HTTPSEnable", number(1)), ("HTTPSProxy", ns_string(host)), ("HTTPSPort", number(*port as i64))]);
        let _: () = msg!((); c, "setConnectionProxyDictionary:", d => Id);
    }
    c
}

fn session_with(delegate: Id, proxy: Option<&(String, i32)>) -> Id {
    let a: Id = msg!(Id; class(c"NSOperationQueue"), "alloc");
    let q: Id = msg!(Id; a, "init");
    let _: () = msg!((); q, "setMaxConcurrentOperationCount:", 1isize => isize);
    let s: Id = msg!(Id; class(c"NSURLSession"), "sessionWithConfiguration:delegate:delegateQueue:", config(proxy) => Id, delegate => Id, q => Id);
    objc::release(q);
    s
}

struct Shared0(Id, Arc<Router>);
// SAFETY: NSURLSession is safe to use from any thread; the router is Arc/Mutex.
unsafe impl Send for Shared0 {}
// SAFETY: as above.
unsafe impl Sync for Shared0 {}

/// The session every ordinary request shares.
fn shared_session() -> Option<&'static Shared0> {
    static S: OnceLock<Option<Shared0>> = OnceLock::new();
    S.get_or_init(|| {
        let _pool = objc::Pool::new();
        let (d, r) = new_delegate()?;
        let s = objc::retain(session_with(d, None));
        Some(Shared0(s, r))
    })
    .as_ref()
}

/// Starts a task; Err says why it could not be made.
pub fn start(spec: Spec) -> Result<Task, String> {
    let _pool = objc::Pool::new();
    let nsurl: Id = msg!(Id; class(c"NSURL"), "URLWithString:", ns_string(&spec.url) => Id);
    if nsurl.is_null() {
        return Err(format!("not a URL: {}", spec.url));
    }
    let own = spec.tls.is_some() || spec.proxy.is_some();
    let (session, router, own_session) = if own {
        let (d, r) = new_delegate().ok_or("the session's delegate could not be made")?;
        let s = objc::Obj::retain(session_with(d, spec.proxy.as_ref()));
        (s.id(), r, Some(s))
    } else {
        let s = shared_session().ok_or("the shared session could not be made")?;
        (s.0, s.1.clone(), None)
    };
    let req: Id = msg!(Id; class(c"NSMutableURLRequest"), "requestWithURL:cachePolicy:timeoutInterval:", nsurl => Id, RELOAD_IGNORING_CACHE => usize, 3600.0 => f64);
    if spec.timeout > 0.0 {
        let _: () = msg!((); req, "setTimeoutInterval:", spec.timeout => f64);
    }
    let _: () = msg!((); req, "setHTTPMethod:", ns_string(&spec.method) => Id);
    let _: () = msg!((); req, "setHTTPShouldHandleCookies:", objc::yes(false) => objc::Bool);
    let mut agent = false;
    for (n, v) in &spec.headers {
        agent |= n.eq_ignore_ascii_case("User-Agent");
        let _: () = msg!((); req, "addValue:forHTTPHeaderField:", ns_string(v) => Id, ns_string(n) => Id);
    }
    if !agent {
        let _: () = msg!((); req, "setValue:forHTTPHeaderField:", ns_string("DIL/1.0") => Id, ns_string("User-Agent") => Id);
    }
    let task: Id = match &spec.body {
        Body::Streamed(length) => {
            if *length >= 0 {
                let _: () = msg!((); req, "setValue:forHTTPHeaderField:", ns_string(&length.to_string()) => Id, ns_string("Content-Length") => Id);
            }
            msg!(Id; session, "uploadTaskWithStreamedRequest:", req => Id)
        }
        Body::Whole(b) if !b.is_empty() => {
            msg!(Id; session, "uploadTaskWithRequest:fromData:", req => Id, ns_data(b) => Id)
        }
        Body::Whole(_) => {
            let d: Id = msg!(Id; class(c"NSData"), "data");
            let _: () = msg!((); req, "setHTTPBody:", d => Id);
            msg!(Id; session, "dataTaskWithRequest:", req => Id)
        }
        Body::None => msg!(Id; session, "dataTaskWithRequest:", req => Id),
    };
    if task.is_null() {
        return Err("NSURLSession made no task".into());
    }
    let shared = Arc::new(Shared { q: Default::default(), cv: Condvar::new(), space: Condvar::new(), stopped: AtomicBool::new(false), body: Default::default(), body_cv: Condvar::new(), tls: spec.tls, trust: Mutex::new(None), proxy_login: spec.proxy_login });
    let id: usize = msg!(usize; task, "taskIdentifier");
    router.hops.lock().unwrap_or_else(|p| p.into_inner()).insert(id, shared.clone());
    let task = objc::Obj::retain(task);
    let _: () = msg!((); task.id(), "resume");
    Ok(Task { shared, task, router, own_session })
}
