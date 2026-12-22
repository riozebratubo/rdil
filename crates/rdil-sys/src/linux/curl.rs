//! libcurl, loaded at run time (DIL's dil_net_curl_dl.h; libcurl.so.4 or the GnuTLS
//! build), behind a safe surface for rdil-net's Linux backend:
//!
//! - [`Easy`]: one transfer's options, set by number (`CURLOPT_*` below), its text and
//!   lists kept alive with it; [`Easy::perform`] drives it through a multi handle so another
//!   thread can stop it ([`Stopper`]), calling a [`Hop`] for the head, the body both ways
//!   and progress.
//! - [`TlsConn`]: TLS over a socket the caller already connected (a CONNECT tunnel's),
//!   through a connect-only handle, read and written with curl_easy_recv/send.
//!
//! The variadic setopt/getinfo are declared with one word-sized argument: pointers and
//! `long`s travel the same way in the 64-bit Linux ABIs rdil builds for.

#![allow(non_upper_case_globals)]

use super::dl::library;
use core::ffi::{c_char, c_int, c_long, c_void, CStr};
use std::ffi::CString;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

library! {
    pub struct Curl = ["libcurl.so.4", "libcurl-gnutls.so.4", "libcurl.so"] {
        fn curl_global_init(c_long) -> c_int;
        fn curl_version_info(c_int) -> *const VersionInfo;
        fn curl_easy_init() -> *mut c_void;
        fn curl_easy_cleanup(*mut c_void);
        fn curl_easy_setopt(*mut c_void, c_int, usize) -> c_int;
        fn curl_easy_getinfo(*mut c_void, c_int, *mut c_void) -> c_int;
        fn curl_easy_perform(*mut c_void) -> c_int;
        fn curl_easy_strerror(c_int) -> *const c_char;
        fn curl_easy_send(*mut c_void, *const c_void, usize, *mut usize) -> c_int;
        fn curl_easy_recv(*mut c_void, *mut c_void, usize, *mut usize) -> c_int;
        fn curl_slist_append(*mut Slist, *const c_char) -> *mut Slist;
        fn curl_slist_free_all(*mut Slist);
        fn curl_multi_init() -> *mut c_void;
        fn curl_multi_cleanup(*mut c_void) -> c_int;
        fn curl_multi_add_handle(*mut c_void, *mut c_void) -> c_int;
        fn curl_multi_remove_handle(*mut c_void, *mut c_void) -> c_int;
        fn curl_multi_perform(*mut c_void, *mut c_int) -> c_int;
        fn curl_multi_wait(*mut c_void, *mut c_void, u32, c_int, *mut c_int) -> c_int;
        fn curl_multi_info_read(*mut c_void, *mut c_int) -> *const Msg;
        fn curl_share_init() -> *mut c_void;
        fn curl_share_setopt(*mut c_void, c_int, usize) -> c_int;
    } optional {
        fn curl_multi_poll(*mut c_void, *mut c_void, u32, c_int, *mut c_int) -> c_int;
        fn curl_multi_wakeup(*mut c_void) -> c_int;
    }
}

#[repr(C)]
pub struct Slist {
    data: *mut c_char,
    next: *mut Slist,
}

#[repr(C)]
pub struct VersionInfo {
    age: c_int,
    version: *const c_char,
    version_num: u32,
    host: *const c_char,
    features: c_int,
}

#[repr(C)]
pub struct Msg {
    msg: c_int,
    easy: *mut c_void,
    result: usize, // a union: CURLcode in its low bits
}

#[repr(C)]
struct CertInfo {
    num_of_certs: c_int,
    certinfo: *mut *mut Slist,
}

// ---- the numbers (curl/curl.h) ----

pub const CURLOPT_URL: c_int = 10002;
pub const CURLOPT_NOSIGNAL: c_int = 99;
pub const CURLOPT_FOLLOWLOCATION: c_int = 52;
pub const CURLOPT_SUPPRESS_CONNECT_HEADERS: c_int = 265;
pub const CURLOPT_ACCEPT_ENCODING: c_int = 10102;
pub const CURLOPT_USERAGENT: c_int = 10018;
pub const CURLOPT_HTTP_VERSION: c_int = 84;
pub const CURLOPT_CUSTOMREQUEST: c_int = 10036;
pub const CURLOPT_NOBODY: c_int = 44;
pub const CURLOPT_UPLOAD: c_int = 46;
pub const CURLOPT_INFILESIZE_LARGE: c_int = 30115;
pub const CURLOPT_CONNECTTIMEOUT_MS: c_int = 156;
pub const CURLOPT_LOW_SPEED_LIMIT: c_int = 19;
pub const CURLOPT_LOW_SPEED_TIME: c_int = 20;
pub const CURLOPT_PROXY: c_int = 10004;
pub const CURLOPT_PROXYUSERNAME: c_int = 10175;
pub const CURLOPT_PROXYPASSWORD: c_int = 10176;
pub const CURLOPT_PROXYAUTH: c_int = 111;
pub const CURLOPT_SSL_VERIFYPEER: c_int = 64;
pub const CURLOPT_SSL_VERIFYHOST: c_int = 81;
pub const CURLOPT_CAINFO: c_int = 10065;
pub const CURLOPT_CAPATH: c_int = 10097;
pub const CURLOPT_CERTINFO: c_int = 172;
pub const CURLOPT_PINNEDPUBLICKEY: c_int = 10230;
pub const CURLOPT_FRESH_CONNECT: c_int = 74;
pub const CURLOPT_FORBID_REUSE: c_int = 75;
pub const CURLOPT_SSL_SESSIONID_CACHE: c_int = 150;
pub const CURLOPT_CONNECT_ONLY: c_int = 141;
const CURLOPT_ERRORBUFFER: c_int = 10010;
const CURLOPT_WRITEFUNCTION: c_int = 20011;
const CURLOPT_WRITEDATA: c_int = 10001;
const CURLOPT_READFUNCTION: c_int = 20012;
const CURLOPT_READDATA: c_int = 10009;
const CURLOPT_HEADERFUNCTION: c_int = 20079;
const CURLOPT_HEADERDATA: c_int = 10029;
const CURLOPT_NOPROGRESS: c_int = 43;
const CURLOPT_XFERINFOFUNCTION: c_int = 20219;
const CURLOPT_XFERINFODATA: c_int = 10057;
const CURLOPT_SHARE: c_int = 10100;
const CURLOPT_HTTPHEADER: c_int = 10023;
const CURLOPT_RESOLVE: c_int = 10203;
const CURLOPT_OPENSOCKETFUNCTION: c_int = 20163;
const CURLOPT_OPENSOCKETDATA: c_int = 10164;
const CURLOPT_SOCKOPTFUNCTION: c_int = 20148;

pub const CURLINFO_RESPONSE_CODE: c_int = 0x200002;
pub const CURLINFO_HTTP_CONNECTCODE: c_int = 0x200016;
pub const CURLINFO_PROXYAUTH_AVAIL: c_int = 0x200018;
const CURLINFO_CERTINFO: c_int = 0x400022;
const CURLINFO_ACTIVESOCKET: c_int = 0x50002C;

pub const HTTP_VERSION_1_1: i64 = 2;
pub const HTTP_VERSION_2TLS: i64 = 4;
pub const AUTH_BASIC: i64 = 1;
pub const AUTH_DIGEST: i64 = 2;
pub const AUTH_NEGOTIATE: i64 = 4;
pub const AUTH_NTLM: i64 = 8;
pub const AUTH_ANY: i64 = !(1 << 4);

pub const E_OK: i32 = 0;
pub const E_UNSUPPORTED_PROTOCOL: i32 = 1;
pub const E_FAILED_INIT: i32 = 2;
pub const E_URL_MALFORMAT: i32 = 3;
pub const E_COULDNT_RESOLVE_PROXY: i32 = 5;
pub const E_COULDNT_RESOLVE_HOST: i32 = 6;
pub const E_COULDNT_CONNECT: i32 = 7;
pub const E_WRITE_ERROR: i32 = 23;
pub const E_READ_ERROR: i32 = 26;
pub const E_OUT_OF_MEMORY: i32 = 27;
pub const E_OPERATION_TIMEDOUT: i32 = 28;
pub const E_SSL_CONNECT_ERROR: i32 = 35;
pub const E_ABORTED_BY_CALLBACK: i32 = 42;
pub const E_SSL_ENGINE_NOTFOUND: i32 = 53;
pub const E_SSL_ENGINE_SETFAILED: i32 = 54;
pub const E_RECV_ERROR: i32 = 56;
pub const E_SSL_CERTPROBLEM: i32 = 58;
pub const E_SSL_CIPHER: i32 = 59;
pub const E_PEER_FAILED_VERIFICATION: i32 = 60;
pub const E_SSL_CACERT_BADFILE: i32 = 77;
pub const E_SSL_SHUTDOWN_FAILED: i32 = 80;
const E_AGAIN: i32 = 81;
pub const E_SSL_CRL_BADFILE: i32 = 82;
pub const E_SSL_ISSUER_ERROR: i32 = 83;
pub const E_SSL_PINNEDPUBKEYNOTMATCH: i32 = 90;
pub const E_SSL_INVALIDCERTSTATUS: i32 = 91;

const READFUNC_ABORT: usize = 0x10000000;
const CURL_GLOBAL_DEFAULT: c_long = 3;
const CURLVERSION_FOURTH: c_int = 3;
const VERSION_HTTP2: c_int = 1 << 16;
const CURLMSG_DONE: c_int = 1;
const CURLM_CALL_MULTI_PERFORM: c_int = -1;
const CURLSHOPT_SHARE: c_int = 1;
const CURLSHOPT_LOCKFUNC: c_int = 3;
const CURLSHOPT_UNLOCKFUNC: c_int = 4;
const LOCK_DATA_DNS: usize = 3;
const LOCK_DATA_SSL_SESSION: usize = 4;
const LOCK_DATA_CONNECT: usize = 5;
const LOCK_DATA_LAST: usize = 7;
const SOCKOPT_ALREADY_CONNECTED: c_int = 2;
const ERROR_SIZE: usize = 256;

// ---- the library, once ----

struct Global {
    share: usize,
    http2: bool,
}

static GLOBAL: OnceLock<Option<Global>> = OnceLock::new();
static SHARE_LOCKS: [Mutex<()>; LOCK_DATA_LAST] = [const { Mutex::new(()) }; LOCK_DATA_LAST];

thread_local! {
    /// The share locks this thread holds, by data kind (curl locks and unlocks in pairs).
    static HELD: std::cell::RefCell<Vec<(usize, std::sync::MutexGuard<'static, ()>)>> = const { std::cell::RefCell::new(Vec::new()) };
}

extern "C" fn share_lock(_: *mut c_void, data: c_int, _: c_int, _: *mut c_void) {
    let d = (data as usize).min(LOCK_DATA_LAST - 1);
    let g = SHARE_LOCKS[d].lock().unwrap_or_else(|p| p.into_inner());
    HELD.with(|h| h.borrow_mut().push((d, g)));
}

extern "C" fn share_unlock(_: *mut c_void, data: c_int, _: *mut c_void) {
    let d = (data as usize).min(LOCK_DATA_LAST - 1);
    HELD.with(|h| {
        let mut h = h.borrow_mut();
        if let Some(i) = h.iter().rposition(|(k, _)| *k == d) {
            drop(h.remove(i)); // the guard goes: unlocked
        }
    });
}

/// Loads libcurl and initialises it once (SIGPIPE ignored, a share of DNS, TLS sessions
/// and connections); None when it is not installed.
pub fn lib() -> Option<&'static Curl> {
    let c = Curl::get()?;
    GLOBAL
        .get_or_init(|| {
            // SAFETY: the library's own functions, in the order its documentation asks: global
            // init first, from one thread (OnceLock); the share's callbacks are 'static fns.
            unsafe {
                (c.curl_global_init)(CURL_GLOBAL_DEFAULT);
                super::sys::ignore_sigpipe();
                let v = (c.curl_version_info)(CURLVERSION_FOURTH);
                let http2 = !v.is_null() && ((*v).features & VERSION_HTTP2) != 0;
                let share = (c.curl_share_init)();
                if !share.is_null() {
                    (c.curl_share_setopt)(share, CURLSHOPT_LOCKFUNC, share_lock as extern "C" fn(*mut c_void, c_int, c_int, *mut c_void) as usize);
                    (c.curl_share_setopt)(share, CURLSHOPT_UNLOCKFUNC, share_unlock as extern "C" fn(*mut c_void, c_int, *mut c_void) as usize);
                    for d in [LOCK_DATA_DNS, LOCK_DATA_SSL_SESSION, LOCK_DATA_CONNECT] {
                        (c.curl_share_setopt)(share, CURLSHOPT_SHARE, d);
                    }
                }
                Some(Global { share: share as usize, http2 })
            }
        })
        .as_ref()
        .map(|_| c)
}

/// Whether the loaded libcurl speaks HTTP/2.
pub fn http2() -> bool {
    GLOBAL.get().and_then(|g| g.as_ref()).is_some_and(|g| g.http2)
}

pub fn strerror(code: i32) -> String {
    let Some(c) = Curl::get() else { return format!("curl error {code}") };
    // SAFETY: a static string of the library's for any code.
    let p = unsafe { (c.curl_easy_strerror)(code) };
    if p.is_null() {
        return format!("curl error {code}");
    }
    // SAFETY: NUL-terminated, static.
    unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
}

// ---- a transfer ----

/// What a transfer hears, on the thread performing it.
pub trait Hop {
    /// One line of the head (the status line too), without its CR LF; false stops.
    fn header(&mut self, line: &[u8]) -> bool;
    /// Bytes of the body; false stops.
    fn write(&mut self, data: &[u8]) -> bool;
    /// Fills `buf` with the request body; None aborts the transfer.
    fn read(&mut self, buf: &mut [u8]) -> Option<usize>;
    /// Called while it runs; false stops.
    fn progress(&mut self) -> bool;
}

/// One easy handle and what it needs kept alive.
pub struct Easy {
    c: &'static Curl,
    h: *mut c_void,
    texts: Vec<CString>,
    lists: Vec<*mut Slist>,
    error: Box<[u8; ERROR_SIZE]>,
}

// SAFETY: an easy handle may move between threads while it is not in use; Easy is used
// from one thread at a time (it is not Sync).
unsafe impl Send for Easy {}

impl Easy {
    pub fn new() -> Option<Easy> {
        let c = lib()?;
        // SAFETY: a new handle, cleaned up by Drop.
        let h = unsafe { (c.curl_easy_init)() };
        if h.is_null() {
            return None;
        }
        let mut e = Easy { c, h, texts: Vec::new(), lists: Vec::new(), error: Box::new([0; ERROR_SIZE]) };
        let eb = e.error.as_mut_ptr() as usize;
        e.raw(CURLOPT_ERRORBUFFER, eb);
        e.long(CURLOPT_NOSIGNAL, 1);
        Some(e)
    }

    fn raw(&mut self, opt: c_int, v: usize) -> i32 {
        // SAFETY: an option of curl.h with a value of the kind it takes (the callers below
        // pass a long, a pointer that lives as long as the handle, or a callback).
        unsafe { (self.c.curl_easy_setopt)(self.h, opt, v) }
    }

    /// A `long` option (or a curl_off_t one: the same word here).
    pub fn long(&mut self, opt: c_int, v: i64) -> i32 {
        self.raw(opt, v as usize)
    }

    /// A text option, kept as long as the handle.
    pub fn text(&mut self, opt: c_int, v: &str) -> i32 {
        let s = CString::new(v.replace('\0', "")).unwrap_or_default();
        let p = s.as_ptr() as usize;
        self.texts.push(s);
        self.raw(opt, p)
    }

    fn list(&mut self, opt: c_int, lines: &[String]) -> i32 {
        let mut l: *mut Slist = core::ptr::null_mut();
        for line in lines {
            let s = CString::new(line.replace('\0', "")).unwrap_or_default();
            // SAFETY: the list grows from null; curl copies the text.
            l = unsafe { (self.c.curl_slist_append)(l, s.as_ptr()) };
        }
        self.lists.push(l);
        self.raw(opt, l as usize)
    }

    /// The request's header lines ("Name: value", or "Name;" for an empty one).
    pub fn headers(&mut self, lines: &[String]) -> i32 {
        self.list(CURLOPT_HTTPHEADER, lines)
    }

    /// The share of DNS, TLS sessions and connections every handle uses.
    pub fn shared(&mut self) {
        if let Some(g) = GLOBAL.get().and_then(|g| g.as_ref()).filter(|g| g.share != 0) {
            self.raw(CURLOPT_SHARE, g.share);
        }
    }

    pub fn info_long(&self, info: c_int) -> i64 {
        let mut v: c_long = 0;
        // SAFETY: a long-valued info, written into a long.
        unsafe { (self.c.curl_easy_getinfo)(self.h, info, (&mut v as *mut c_long).cast()) };
        v as i64
    }

    /// The leaf certificate as PEM (CURLOPT_CERTINFO must have been on).
    pub fn leaf_pem(&self) -> Option<String> {
        let mut ci: *const CertInfo = core::ptr::null();
        // SAFETY: CURLINFO_CERTINFO writes a pointer to the handle's own certinfo.
        if unsafe { (self.c.curl_easy_getinfo)(self.h, CURLINFO_CERTINFO, (&mut ci as *mut *const CertInfo).cast()) } != E_OK || ci.is_null() {
            return None;
        }
        // SAFETY: the certinfo lives with the handle; each list is NUL-terminated texts.
        unsafe {
            if (*ci).num_of_certs < 1 || (*ci).certinfo.is_null() {
                return None;
            }
            let mut sl = *(*ci).certinfo;
            while !sl.is_null() {
                if !(*sl).data.is_null() {
                    let s = CStr::from_ptr((*sl).data).to_bytes();
                    if let Some(rest) = s.strip_prefix(b"Cert:") {
                        return Some(String::from_utf8_lossy(rest).into_owned());
                    }
                }
                sl = (*sl).next;
            }
        }
        None
    }

    /// What curl said about the last failure, or its stock text.
    pub fn error_text(&self, code: i32) -> String {
        let n = self.error.iter().position(|&b| b == 0).unwrap_or(ERROR_SIZE);
        if n > 0 { String::from_utf8_lossy(&self.error[..n]).into_owned() } else { strerror(code) }
    }

    /// Runs the transfer to its end, or until a callback or the [`Stopper`] stops it.
    /// `upload`: the body is read through `hop.read`. Answers curl's code and whether the
    /// stopper stopped it.
    pub fn perform(&mut self, hop: &mut dyn Hop, upload: bool, stopper: &Stopper) -> (i32, bool) {
        let mut cb: &mut dyn Hop = hop;
        let data = (&mut cb as *mut &mut dyn Hop) as usize;
        self.raw(CURLOPT_HEADERFUNCTION, on_header as extern "C" fn(*mut c_char, usize, usize, *mut c_void) -> usize as usize);
        self.raw(CURLOPT_HEADERDATA, data);
        self.raw(CURLOPT_WRITEFUNCTION, on_write as extern "C" fn(*mut c_char, usize, usize, *mut c_void) -> usize as usize);
        self.raw(CURLOPT_WRITEDATA, data);
        self.long(CURLOPT_NOPROGRESS, 0);
        self.raw(CURLOPT_XFERINFOFUNCTION, on_progress as extern "C" fn(*mut c_void, i64, i64, i64, i64) -> c_int as usize);
        self.raw(CURLOPT_XFERINFODATA, data);
        if upload {
            self.long(CURLOPT_UPLOAD, 1);
            self.raw(CURLOPT_READFUNCTION, on_read as extern "C" fn(*mut c_char, usize, usize, *mut c_void) -> usize as usize);
            self.raw(CURLOPT_READDATA, data);
        }
        let c = self.c;
        // SAFETY: a multi handle around this one easy handle, taken apart before return;
        // `cb` (behind `data`) outlives every callback, which run inside multi_perform.
        unsafe {
            let m = (c.curl_multi_init)();
            if m.is_null() {
                return (E_OUT_OF_MEMORY, false);
            }
            stopper.arm(m as usize);
            (c.curl_multi_add_handle)(m, self.h);
            let mut res = E_OK;
            let mut stopped = false;
            loop {
                let mut running = 0;
                let mc = (c.curl_multi_perform)(m, &mut running);
                if mc != 0 && mc != CURLM_CALL_MULTI_PERFORM {
                    res = E_FAILED_INIT;
                    break;
                }
                let mut left = 0;
                let mut done = false;
                loop {
                    let msg = (c.curl_multi_info_read)(m, &mut left);
                    if msg.is_null() {
                        break;
                    }
                    if (*msg).msg == CURLMSG_DONE && (*msg).easy == self.h {
                        res = (*msg).result as u32 as i32;
                        done = true;
                    }
                }
                if done {
                    break;
                }
                if stopper.flag.load(Ordering::Acquire) {
                    stopped = true;
                    break;
                }
                let mut nfds = 0;
                match c.curl_multi_poll {
                    Some(poll) => poll(m, core::ptr::null_mut(), 0, 200, &mut nfds),
                    None => (c.curl_multi_wait)(m, core::ptr::null_mut(), 0, 100, &mut nfds),
                };
            }
            stopper.disarm();
            (c.curl_multi_remove_handle)(m, self.h);
            (c.curl_multi_cleanup)(m);
            (res, stopped)
        }
    }
}

impl Drop for Easy {
    fn drop(&mut self) {
        // SAFETY: the handle and the lists this value made; curl is done with them.
        unsafe {
            (self.c.curl_easy_cleanup)(self.h);
            for l in self.lists.drain(..) {
                (self.c.curl_slist_free_all)(l);
            }
        }
    }
}

/// Recovers the Hop behind a callback's user pointer.
///
/// # Safety
/// `u` is the `&mut &mut dyn Hop` perform() set, alive for the call.
unsafe fn hop<'a>(u: *mut c_void) -> &'a mut dyn Hop {
    // SAFETY: per the contract above.
    unsafe { &mut **(u as *mut &mut dyn Hop) }
}

extern "C" fn on_header(b: *mut c_char, sz: usize, n: usize, u: *mut c_void) -> usize {
    let size = sz * n;
    // SAFETY: curl hands `size` bytes and the user pointer perform() set.
    let (line, h) = unsafe { (core::slice::from_raw_parts(b as *const u8, size), hop(u)) };
    let mut end = line.len();
    while end > 0 && matches!(line[end - 1], b'\r' | b'\n') {
        end -= 1;
    }
    if h.header(&line[..end]) { size } else { 0 }
}

extern "C" fn on_write(p: *mut c_char, sz: usize, n: usize, u: *mut c_void) -> usize {
    let size = sz * n;
    // SAFETY: as on_header().
    let (data, h) = unsafe { (core::slice::from_raw_parts(p as *const u8, size), hop(u)) };
    if h.write(data) { size } else { 0 }
}

extern "C" fn on_read(b: *mut c_char, sz: usize, n: usize, u: *mut c_void) -> usize {
    let cap = sz * n;
    // SAFETY: curl hands `cap` bytes of room and the user pointer perform() set.
    let (buf, h) = unsafe { (core::slice::from_raw_parts_mut(b as *mut u8, cap), hop(u)) };
    h.read(buf).unwrap_or(READFUNC_ABORT)
}

extern "C" fn on_progress(u: *mut c_void, _: i64, _: i64, _: i64, _: i64) -> c_int {
    // SAFETY: the user pointer perform() set.
    if unsafe { hop(u) }.progress() { 0 } else { 1 }
}

/// What stops a transfer from another thread: a flag, and a wake of the multi handle it
/// is waiting in.
#[derive(Clone, Default)]
pub struct Stopper {
    flag: Arc<AtomicBool>,
    multi: Arc<Mutex<usize>>,
}

impl Stopper {
    fn arm(&self, m: usize) {
        *self.multi.lock().unwrap_or_else(|p| p.into_inner()) = m;
    }

    fn disarm(&self) {
        *self.multi.lock().unwrap_or_else(|p| p.into_inner()) = 0;
    }

    /// From any thread.
    pub fn stop(&self) {
        self.flag.store(true, Ordering::Release);
        let m = self.multi.lock().unwrap_or_else(|p| p.into_inner());
        if *m != 0 {
            if let Some(wake) = Curl::get().and_then(|c| c.curl_multi_wakeup) {
                // SAFETY: the multi handle is alive while armed (perform() disarms under
                // this lock before it cleans the handle up).
                unsafe { wake(*m as *mut c_void) };
            }
        }
    }
}

// ---- TLS over a socket of the caller's ----

extern "C" fn open_given_socket(clientp: *mut c_void, _: c_int, _: *mut c_void) -> c_int {
    // SAFETY: the pointer TlsConn::start set, to the socket's fd.
    unsafe { *(clientp as *const c_int) }
}

extern "C" fn already_connected(_: *mut c_void, _: c_int, _: c_int) -> c_int {
    SOCKOPT_ALREADY_CONNECTED
}

/// What TLS over a given socket checks.
#[derive(Clone, Debug, Default)]
pub struct TlsSetup {
    pub verify: bool,
    /// a CA file to trust alone (written by the caller), and an empty directory beside it
    pub ca_file: String,
    pub ca_dir: String,
    /// the system's bundle, when neither of the above
    pub bundle: String,
    pub certinfo: bool,
}

/// TLS through a connect-only handle over a connected socket; recv/send with a wake that
/// close() pokes from another thread.
pub struct TlsConn {
    easy: Mutex<Easy>,
    fd: c_int,
    wake: crate::netlink::WakePipe,
    closed: AtomicBool,
}

// SAFETY: the handle is used under its mutex only.
unsafe impl Sync for TlsConn {}

/// What a read or write came to.
#[derive(Debug, PartialEq, Eq)]
pub enum Io {
    Done(usize),
    TimedOut,
    Closed,
    Failed(String),
}

impl TlsConn {
    /// TLS to host:port over `fd` (handed over: the connection closes it). Err: curl's code
    /// and what it said.
    pub fn start(fd: std::os::fd::OwnedFd, host: &str, port: i32, setup: &TlsSetup) -> Result<TlsConn, (i32, String)> {
        use std::os::fd::IntoRawFd;
        let mut e = Easy::new().ok_or((E_FAILED_INIT, "libcurl would not make a handle".to_string()))?;
        let fd = fd.into_raw_fd();
        let bare = host.trim_start_matches('[').trim_end_matches(']');
        let literal6 = bare.contains(':');
        let host_port = if literal6 { format!("[{bare}]:{port}") } else { format!("{bare}:{port}") };
        e.text(CURLOPT_URL, &format!("https://{host_port}/"));
        e.long(CURLOPT_CONNECT_ONLY, 1);
        e.long(CURLOPT_HTTP_VERSION, HTTP_VERSION_1_1);
        if !literal6 {
            // the name resolves to anything at all: the socket is already connected
            e.list(CURLOPT_RESOLVE, &[format!("{host_port}:127.0.0.1")]);
        }
        let given = Box::new(fd);
        e.raw(CURLOPT_OPENSOCKETFUNCTION, open_given_socket as extern "C" fn(*mut c_void, c_int, *mut c_void) -> c_int as usize);
        e.raw(CURLOPT_OPENSOCKETDATA, (&*given as *const c_int) as usize);
        e.raw(CURLOPT_SOCKOPTFUNCTION, already_connected as extern "C" fn(*mut c_void, c_int, c_int) -> c_int as usize);
        e.long(CURLOPT_CONNECTTIMEOUT_MS, 15000);
        apply_tls(&mut e, setup);
        // SAFETY: a handle set up above; `given` outlives the perform.
        let rc = unsafe { (e.c.curl_easy_perform)(e.h) };
        drop(given);
        if rc != E_OK {
            return Err((rc, format!("TLS to {host_port}: {}", e.error_text(rc))));
        }
        let mut active: c_int = -1;
        // SAFETY: ACTIVESOCKET writes a curl_socket_t (an int here).
        unsafe { (e.c.curl_easy_getinfo)(e.h, CURLINFO_ACTIVESOCKET, (&mut active as *mut c_int).cast()) };
        let wake = crate::netlink::WakePipe::new().ok_or((E_FAILED_INIT, "no wake pipe".to_string()))?;
        Ok(TlsConn { easy: Mutex::new(e), fd: if active < 0 { fd } else { active }, wake, closed: AtomicBool::new(false) })
    }

    pub fn leaf_pem(&self) -> Option<String> {
        self.easy.lock().unwrap_or_else(|p| p.into_inner()).leaf_pem()
    }

    /// Waits for the socket (`write`: room to write) or the wake: 1 ready, 0 timed out, 2 closed.
    fn wait(&self, write: bool, timeout_ms: i32) -> i32 {
        crate::netlink::wait_fd(self.fd, write, &self.wake, if timeout_ms > 0 { timeout_ms } else { -1 })
    }

    pub fn recv(&self, buf: &mut [u8], timeout_ms: i32) -> Io {
        loop {
            if self.closed.load(Ordering::Acquire) {
                return Io::Closed;
            }
            let mut got = 0usize;
            let rc = {
                let e = self.easy.lock().unwrap_or_else(|p| p.into_inner());
                // SAFETY: a connect-only handle, `buf`'s own length.
                unsafe { (e.c.curl_easy_recv)(e.h, buf.as_mut_ptr().cast(), buf.len(), &mut got) }
            };
            match rc {
                E_OK => return Io::Done(got),
                E_AGAIN => match self.wait(false, timeout_ms) {
                    0 => return Io::TimedOut,
                    2 => return Io::Closed,
                    _ => continue,
                },
                _ => return if self.closed.load(Ordering::Acquire) { Io::Closed } else { Io::Failed(format!("TLS read failed: {}", strerror(rc))) },
            }
        }
    }

    pub fn send(&self, data: &[u8]) -> Io {
        let mut at = 0;
        while at < data.len() {
            if self.closed.load(Ordering::Acquire) {
                return Io::Closed;
            }
            let mut sent = 0usize;
            let rc = {
                let e = self.easy.lock().unwrap_or_else(|p| p.into_inner());
                // SAFETY: a connect-only handle, the rest of `data`.
                unsafe { (e.c.curl_easy_send)(e.h, data[at..].as_ptr().cast(), data.len() - at, &mut sent) }
            };
            match rc {
                E_OK => at += sent,
                E_AGAIN => {
                    if self.wait(true, 0) == 2 {
                        return Io::Closed;
                    }
                }
                _ => return Io::Failed(format!("TLS write failed: {}", strerror(rc))),
            }
        }
        Io::Done(at)
    }

    /// From any thread: wakes a blocked read or write, and shuts the socket.
    pub fn close(&self) {
        self.closed.store(true, Ordering::Release);
        self.wake.poke();
        crate::netlink::shutdown_fd(self.fd);
    }
}

/// The TLS options a transfer or a TlsConn takes.
pub fn apply_tls(e: &mut Easy, s: &TlsSetup) {
    if !s.verify {
        e.long(CURLOPT_SSL_VERIFYPEER, 0);
        e.long(CURLOPT_SSL_VERIFYHOST, 0);
    } else if !s.ca_file.is_empty() {
        e.text(CURLOPT_CAINFO, &s.ca_file);
        e.text(CURLOPT_CAPATH, if s.ca_dir.is_empty() { "/nonexistent/dil-no-ca" } else { &s.ca_dir });
    } else if !s.bundle.is_empty() {
        e.text(CURLOPT_CAINFO, &s.bundle);
    }
    if s.certinfo {
        e.long(CURLOPT_CERTINFO, 1);
    }
}
