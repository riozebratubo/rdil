//! WinHTTP and the certificate calls rdil-net's Windows backend makes (DIL's
//! dil_net_win32.cpp and dil_net_ws_win32.cpp), wrapped safe.
//!
//! Every call is WinHTTP's asynchronous one, waited for at once: its synchronous mode has
//! no way to stop a request blocked on a socket, and the asynchronous one stops when its
//! handle is closed from another thread ([`Aborter`]). One [`Op`] per request handle holds
//! the two events (a completion; the handle closing) and what the status callback said.
//!
//! The TLS check rdil-net asks for runs in the SENDING_REQUEST callback: the handshake is
//! done and not one byte of the request has been written. A check that refuses closes the
//! handle from the callback, and the send comes back cancelled.

use core::ffi::c_void;
use core::ptr::{null, null_mut};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

type Hinternet = *mut c_void;
type Handle = *mut c_void;
type Bool = i32;

pub const ERROR_BASE: u32 = 12000;
pub const ERROR_TIMEOUT: u32 = ERROR_BASE + 2;
pub const ERROR_INTERNAL_ERROR: u32 = ERROR_BASE + 4;
pub const ERROR_INVALID_URL: u32 = ERROR_BASE + 5;
pub const ERROR_UNRECOGNIZED_SCHEME: u32 = ERROR_BASE + 6;
pub const ERROR_NAME_NOT_RESOLVED: u32 = ERROR_BASE + 7;
pub const ERROR_OPERATION_CANCELLED: u32 = ERROR_BASE + 17;
pub const ERROR_CANNOT_CONNECT: u32 = ERROR_BASE + 29;
pub const ERROR_CONNECTION_ERROR: u32 = ERROR_BASE + 30;
pub const ERROR_RESEND_REQUEST: u32 = ERROR_BASE + 32;
pub const ERROR_CLIENT_AUTH_CERT_NEEDED: u32 = ERROR_BASE + 44;
pub const ERROR_INVALID_SERVER_RESPONSE: u32 = ERROR_BASE + 152;
pub const ERROR_REDIRECT_FAILED: u32 = ERROR_BASE + 156;
pub const ERROR_SECURE_FAILURE: u32 = ERROR_BASE + 175;
pub const ERROR_NOT_ENOUGH_MEMORY: u32 = 8;

pub const FLAG_CERT_REV_FAILED: u32 = 0x1;
pub const FLAG_INVALID_CERT: u32 = 0x2;
pub const FLAG_CERT_REVOKED: u32 = 0x4;
pub const FLAG_INVALID_CA: u32 = 0x8;
pub const FLAG_CERT_CN_INVALID: u32 = 0x10;
pub const FLAG_CERT_DATE_INVALID: u32 = 0x20;
pub const FLAG_SECURITY_CHANNEL_ERROR: u32 = 0x8000_0000;

pub const AUTH_SCHEME_BASIC: u32 = 1;
pub const AUTH_SCHEME_NTLM: u32 = 2;
pub const AUTH_SCHEME_DIGEST: u32 = 8;
pub const AUTH_SCHEME_NEGOTIATE: u32 = 0x10;
pub const AUTH_TARGET_PROXY: u32 = 1;

pub const QUERY_STATUS_TEXT: u32 = 20;
pub const QUERY_RAW_HEADERS_CRLF: u32 = 22;
const QUERY_STATUS_CODE: u32 = 19;
const QUERY_FLAG_NUMBER: u32 = 0x2000_0000;

const ACCESS_TYPE_DEFAULT_PROXY: u32 = 0;
const ACCESS_TYPE_NAMED_PROXY: u32 = 3;
const ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;
const FLAG_ASYNC: u32 = 0x1000_0000;
const FLAG_SECURE: u32 = 0x0080_0000;
const FLAG_ESCAPE_DISABLE: u32 = 0x40;
const FLAG_ESCAPE_DISABLE_QUERY: u32 = 0x80;

const STATUS_SENDING_REQUEST: u32 = 0x10;
const STATUS_REQUEST_SENT: u32 = 0x20;
const STATUS_HANDLE_CREATED: u32 = 0x400;
const STATUS_HANDLE_CLOSING: u32 = 0x800;
const STATUS_SECURE_FAILURE: u32 = 0x10000;
const STATUS_HEADERS_AVAILABLE: u32 = 0x20000;
const STATUS_READ_COMPLETE: u32 = 0x80000;
const STATUS_WRITE_COMPLETE: u32 = 0x100000;
const STATUS_REQUEST_ERROR: u32 = 0x200000;
const STATUS_SENDREQUEST_COMPLETE: u32 = 0x400000;
const STATUS_CLOSE_COMPLETE: u32 = 0x0200_0000;
const STATUS_SHUTDOWN_COMPLETE: u32 = 0x0400_0000;
const FLAG_ALL_COMPLETIONS: u32 = 0x097E_0000;

const OPTION_RECEIVE_RESPONSE_TIMEOUT: u32 = 7;
const OPTION_SECURITY_FLAGS: u32 = 31;
const OPTION_CONTEXT_VALUE: u32 = 45;
const OPTION_DISABLE_FEATURE: u32 = 63;
const OPTION_AUTOLOGON_POLICY: u32 = 77;
const OPTION_SERVER_CERT_CONTEXT: u32 = 78;
const OPTION_UPGRADE_TO_WEB_SOCKET: u32 = 114;
const OPTION_WEB_SOCKET_KEEPALIVE_INTERVAL: u32 = 116;
const OPTION_DECOMPRESSION: u32 = 118;
const DISABLE_COOKIES: u32 = 1;
const DISABLE_REDIRECTS: u32 = 2;
const DECOMPRESSION_FLAG_ALL: u32 = 3;
const AUTOLOGON_SECURITY_LEVEL_LOW: u32 = 1;

pub const SECURITY_FLAG_IGNORE_UNKNOWN_CA: u32 = 0x100;
pub const SECURITY_FLAG_IGNORE_CERT_WRONG_USAGE: u32 = 0x200;
pub const SECURITY_FLAG_IGNORE_CERT_CN_INVALID: u32 = 0x1000;
pub const SECURITY_FLAG_IGNORE_CERT_DATE_INVALID: u32 = 0x2000;

const INFINITE: u32 = 0xFFFF_FFFF;
const WAIT_OBJECT_0: u32 = 0;

#[repr(C)]
struct AsyncResult {
    result: usize,
    error: u32,
}

type Callback = unsafe extern "system" fn(Hinternet, usize, u32, *mut c_void, u32);

#[link(name = "winhttp")]
unsafe extern "system" {
    fn WinHttpOpen(agent: *const u16, access: u32, proxy: *const u16, bypass: *const u16, flags: u32) -> Hinternet;
    fn WinHttpConnect(session: Hinternet, server: *const u16, port: u16, reserved: u32) -> Hinternet;
    fn WinHttpOpenRequest(connect: Hinternet, verb: *const u16, object: *const u16, version: *const u16, referrer: *const u16, accept: *const *const u16, flags: u32) -> Hinternet;
    fn WinHttpCloseHandle(h: Hinternet) -> Bool;
    fn WinHttpSetStatusCallback(h: Hinternet, cb: Option<Callback>, flags: u32, reserved: usize) -> *mut c_void;
    fn WinHttpSetOption(h: Hinternet, option: u32, buffer: *const c_void, len: u32) -> Bool;
    fn WinHttpQueryOption(h: Hinternet, option: u32, buffer: *mut c_void, len: *mut u32) -> Bool;
    fn WinHttpSetTimeouts(h: Hinternet, resolve: i32, connect: i32, send: i32, receive: i32) -> Bool;
    fn WinHttpSendRequest(h: Hinternet, headers: *const u16, headers_len: u32, optional: *const c_void, optional_len: u32, total: u32, context: usize) -> Bool;
    fn WinHttpWriteData(h: Hinternet, buffer: *const c_void, len: u32, written: *mut u32) -> Bool;
    fn WinHttpReceiveResponse(h: Hinternet, reserved: *mut c_void) -> Bool;
    fn WinHttpQueryHeaders(h: Hinternet, level: u32, name: *const u16, buffer: *mut c_void, len: *mut u32, index: *mut u32) -> Bool;
    fn WinHttpReadData(h: Hinternet, buffer: *mut c_void, len: u32, read: *mut u32) -> Bool;
    fn WinHttpQueryAuthSchemes(h: Hinternet, supported: *mut u32, first: *mut u32, target: *mut u32) -> Bool;
    fn WinHttpSetCredentials(h: Hinternet, target: u32, scheme: u32, user: *const u16, password: *const u16, params: *mut c_void) -> Bool;
    fn WinHttpWebSocketCompleteUpgrade(h: Hinternet, context: usize) -> Hinternet;
    fn WinHttpWebSocketSend(ws: Hinternet, kind: i32, buffer: *const c_void, len: u32) -> u32;
    fn WinHttpWebSocketReceive(ws: Hinternet, buffer: *mut c_void, len: u32, read: *mut u32, kind: *mut i32) -> u32;
    fn WinHttpWebSocketShutdown(ws: Hinternet, status: u16, reason: *const c_void, len: u32) -> u32;
    fn WinHttpWebSocketQueryCloseStatus(ws: Hinternet, status: *mut u16, reason: *mut c_void, len: u32, consumed: *mut u32) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateEventW(attrs: *mut c_void, manual: Bool, initial: Bool, name: *const u16) -> Handle;
    fn SetEvent(h: Handle) -> Bool;
    fn CloseHandle(h: Handle) -> Bool;
    fn WaitForMultipleObjects(n: u32, handles: *const Handle, all: Bool, ms: u32) -> u32;
    fn WaitForSingleObject(h: Handle, ms: u32) -> u32;
    fn GetLastError() -> u32;
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn narrow(w: &[u16]) -> String {
    String::from_utf16_lossy(w)
}

fn last_error() -> u32 {
    // SAFETY: reads the calling thread's error code.
    unsafe { GetLastError() }
}

//-----------------------------------------------------------------------------
// The session
//-----------------------------------------------------------------------------

/// A WinHTTP session: one for the process, plus one per named proxy (a request-level proxy
/// is ignored by a session that looks the proxy up itself).
#[derive(Clone, Copy, Debug)]
pub struct Session(usize);

struct Sessions {
    default: usize,
    by_proxy: HashMap<String, usize>,
}

static SESSIONS: Mutex<Option<Sessions>> = Mutex::new(None);

/// The session for `proxy` ("" is the machine's own configuration, WPAD included). None
/// when WinHTTP would not start (the error is the thread's).
pub fn session(proxy: &str) -> Option<Session> {
    let mut g = SESSIONS.lock().unwrap_or_else(|p| p.into_inner());
    let s = g.get_or_insert_with(|| Sessions { default: 0, by_proxy: HashMap::new() });
    let agent = wide("DIL/1.0");
    if !proxy.is_empty() {
        if let Some(&h) = s.by_proxy.get(proxy) {
            return Some(Session(h));
        }
        let spec = proxy.split_once("://").map_or(proxy, |(_, r)| r);
        let w = wide(spec);
        // SAFETY: the strings are NUL-terminated and live across the call.
        let h = unsafe { WinHttpOpen(agent.as_ptr(), ACCESS_TYPE_NAMED_PROXY, w.as_ptr(), null(), FLAG_ASYNC) };
        if h.is_null() {
            return None; // not cached: a later request may succeed
        }
        s.by_proxy.insert(proxy.to_string(), h as usize);
        return Some(Session(h as usize));
    }
    if s.default == 0 {
        // SAFETY: as above.
        let mut h = unsafe { WinHttpOpen(agent.as_ptr(), ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), FLAG_ASYNC) };
        if h.is_null() {
            // SAFETY: as above.
            h = unsafe { WinHttpOpen(agent.as_ptr(), ACCESS_TYPE_DEFAULT_PROXY, null(), null(), FLAG_ASYNC) };
        }
        s.default = h as usize;
    }
    (s.default != 0).then_some(Session(s.default))
}

//-----------------------------------------------------------------------------
// The server's certificate
//-----------------------------------------------------------------------------

#[repr(C)]
struct CertContext {
    encoding: u32,
    encoded: *const u8,
    encoded_len: u32,
    info: *mut c_void,
    store: *mut c_void,
}

#[repr(C)]
struct ChainEngineConfig {
    size: u32,
    restricted_root: *mut c_void,
    restricted_trust: *mut c_void,
    restricted_other: *mut c_void,
    additional_count: u32,
    additional: *mut c_void,
    flags: u32,
    url_timeout: u32,
    max_cached: u32,
    cycle_modulus: u32,
    exclusive_root: *mut c_void,
    exclusive_people: *mut c_void,
    exclusive_flags: u32,
}

#[repr(C)]
struct ChainPara {
    size: u32,
    usage_type: u32,
    usage_count: u32,
    usage_ids: *mut c_void,
}

#[repr(C)]
struct TrustStatus {
    error: u32,
    info: u32,
}

#[repr(C)]
struct ChainContext {
    size: u32,
    trust: TrustStatus,
    chains: u32,
    chain: *const *const SimpleChain,
}

#[repr(C)]
struct SimpleChain {
    size: u32,
    trust: TrustStatus,
    elements: u32,
    element: *const *const ChainElement,
}

#[repr(C)]
struct ChainElement {
    size: u32,
    cert: *const CertContext,
}

const X509_ASN_ENCODING: u32 = 1;
const CERT_STORE_PROV_MEMORY: usize = 2;
const CERT_STORE_CREATE_NEW_FLAG: u32 = 0x2000;
const CRYPT_STRING_BASE64HEADER: u32 = 0;
const CERT_STORE_ADD_ALWAYS: u32 = 4;
const CERT_CHAIN_DISABLE_AUTH_ROOT_AUTO_UPDATE: u32 = 0x100;
const CERT_TRUST_IS_UNTRUSTED_ROOT: u32 = 0x20;
const CERT_FIND_EXISTING: u32 = 13 << 16;

#[link(name = "crypt32")]
unsafe extern "system" {
    fn CertFreeCertificateContext(c: *const CertContext) -> Bool;
    fn CertOpenStore(provider: usize, encoding: u32, prov: usize, flags: u32, para: *const c_void) -> *mut c_void;
    fn CertCloseStore(store: *mut c_void, flags: u32) -> Bool;
    fn CryptStringToBinaryA(s: *const u8, len: u32, flags: u32, out: *mut u8, out_len: *mut u32, skip: *mut u32, used: *mut u32) -> Bool;
    fn CertAddEncodedCertificateToStore(store: *mut c_void, encoding: u32, der: *const u8, len: u32, disposition: u32, out: *mut *const CertContext) -> Bool;
    fn CertCreateCertificateChainEngine(config: *const ChainEngineConfig, engine: *mut *mut c_void) -> Bool;
    fn CertFreeCertificateChainEngine(engine: *mut c_void);
    fn CertGetCertificateChain(engine: *mut c_void, cert: *const CertContext, time: *const c_void, extra: *mut c_void, para: *const ChainPara, flags: u32, reserved: *mut c_void, out: *mut *const ChainContext) -> Bool;
    fn CertFreeCertificateChain(chain: *const ChainContext);
    fn CertFindCertificateInStore(store: *mut c_void, encoding: u32, find_flags: u32, find_type: u32, para: *const c_void, prev: *const CertContext) -> *const CertContext;
}

/// The server's leaf certificate, as WinHTTP holds it after the handshake.
pub struct ServerCert(*const CertContext);

impl Drop for ServerCert {
    fn drop(&mut self) {
        // SAFETY: WinHttpQueryOption handed us one reference to it.
        unsafe { CertFreeCertificateContext(self.0) };
    }
}

/// A store of the certificates a PEM holds.
struct Store(*mut c_void);

impl Drop for Store {
    fn drop(&mut self) {
        // SAFETY: opened by CertOpenStore.
        unsafe { CertCloseStore(self.0, 0) };
    }
}

fn store_from_pem(pem: &str) -> Option<Store> {
    // SAFETY: a new memory store.
    let store = unsafe { CertOpenStore(CERT_STORE_PROV_MEMORY, X509_ASN_ENCODING, 0, CERT_STORE_CREATE_NEW_FLAG, null()) };
    if store.is_null() {
        return None;
    }
    let store = Store(store);
    let mut at = 0;
    let mut added = 0;
    while let Some(b) = pem[at..].find("-----BEGIN").map(|i| i + at) {
        let Some(e) = pem[b..].find("-----END").map(|i| i + b) else { break };
        let stop = pem[e..].find('\n').map_or(pem.len(), |i| e + i + 1);
        let one = &pem.as_bytes()[b..stop];
        at = stop;
        let mut size = 0u32;
        // SAFETY: the text and the out-length are valid; no output buffer asks the size.
        if unsafe { CryptStringToBinaryA(one.as_ptr(), one.len() as u32, CRYPT_STRING_BASE64HEADER, null_mut(), &mut size, null_mut(), null_mut()) } == 0 || size == 0 {
            continue;
        }
        let mut der = vec![0u8; size as usize];
        // SAFETY: `der` is `size` bytes.
        if unsafe { CryptStringToBinaryA(one.as_ptr(), one.len() as u32, CRYPT_STRING_BASE64HEADER, der.as_mut_ptr(), &mut size, null_mut(), null_mut()) } == 0 {
            continue;
        }
        // SAFETY: the store is open and `der` holds `size` bytes.
        if unsafe { CertAddEncodedCertificateToStore(store.0, X509_ASN_ENCODING, der.as_ptr(), size, CERT_STORE_ADD_ALWAYS, null_mut()) } != 0 {
            added += 1;
        }
    }
    (added > 0).then_some(store)
}

impl ServerCert {
    /// The certificate's DER bytes.
    pub fn der(&self) -> &[u8] {
        // SAFETY: the context is alive while self is; its encoded bytes with it.
        unsafe { std::slice::from_raw_parts((*self.0).encoded, (*self.0).encoded_len as usize) }
    }

    fn chain_ends_in(&self, engine: *mut c_void, trusted: &Store) -> Result<(), String> {
        let para = ChainPara { size: std::mem::size_of::<ChainPara>() as u32, usage_type: 0, usage_count: 0, usage_ids: null_mut() };
        let mut chain: *const ChainContext = null();
        // SAFETY: every pointer is valid or null as the call allows.
        if unsafe { CertGetCertificateChain(engine, self.0, null(), trusted.0, &para, CERT_CHAIN_DISABLE_AUTH_ROOT_AUTO_UPDATE, null_mut(), &mut chain) } == 0 || chain.is_null() {
            return Err("the certificate chain could not be built".to_string());
        }
        // SAFETY: the chain context is valid until freed below.
        let r = unsafe {
            let c = &*chain;
            let status = c.trust.error & !CERT_TRUST_IS_UNTRUSTED_ROOT;
            if status != 0 {
                Err(format!("the certificate chain is not good (0x{status:08x})"))
            } else if c.chains == 0 || (**c.chain).elements == 0 {
                Err("the certificate chain came back empty".to_string())
            } else {
                let simple = &**c.chain;
                let top = (**simple.element.add(simple.elements as usize - 1)).cert;
                let found = CertFindCertificateInStore(trusted.0, X509_ASN_ENCODING, 0, CERT_FIND_EXISTING, top as *const c_void, null());
                if found.is_null() {
                    Err("the certificate does not chain to the CA this request trusts".to_string())
                } else {
                    CertFreeCertificateContext(found);
                    Ok(())
                }
            }
        };
        // SAFETY: from CertGetCertificateChain.
        unsafe { CertFreeCertificateChain(chain) };
        r
    }

    /// Does this certificate chain to one of the PEM's certificates, and to nothing else?
    /// (WinHTTP has checked the host name and the dates.)
    pub fn chains_to_pem(&self, pem: &str) -> Result<(), String> {
        let Some(trusted) = store_from_pem(pem) else { return Err("no certificate could be read out of tls.ca_pem".to_string()) };
        // first through an engine whose only roots are the supplied ones
        let cfg = ChainEngineConfig {
            size: std::mem::size_of::<ChainEngineConfig>() as u32,
            restricted_root: null_mut(),
            restricted_trust: null_mut(),
            restricted_other: null_mut(),
            additional_count: 0,
            additional: null_mut(),
            flags: 0,
            url_timeout: 0,
            max_cached: 0,
            cycle_modulus: 0,
            exclusive_root: trusted.0,
            exclusive_people: null_mut(),
            exclusive_flags: 0,
        };
        let mut engine = null_mut();
        // SAFETY: cfg is a valid config; engine receives the result.
        if unsafe { CertCreateCertificateChainEngine(&cfg, &mut engine) } != 0 && !engine.is_null() {
            let ok = self.chain_ends_in(engine, &trusted);
            // SAFETY: made above.
            unsafe { CertFreeCertificateChainEngine(engine) };
            if ok.is_ok() {
                return Ok(());
            }
        }
        self.chain_ends_in(null_mut(), &trusted)
    }
}

fn server_cert(h: Hinternet) -> Option<ServerCert> {
    let mut cert: *const CertContext = null();
    let mut size = std::mem::size_of::<*const CertContext>() as u32;
    // SAFETY: the option writes one pointer.
    let ok = unsafe { WinHttpQueryOption(h, OPTION_SERVER_CERT_CONTEXT, &mut cert as *mut _ as *mut c_void, &mut size) };
    (ok != 0 && !cert.is_null()).then_some(ServerCert(cert))
}

//-----------------------------------------------------------------------------
// One request
//-----------------------------------------------------------------------------

/// What runs in the SENDING_REQUEST callback: the certificate (None when it could not be
/// read) in, Err(why) to refuse the server.
pub type TlsCheck = Box<dyn FnMut(Option<&ServerCert>) -> Result<(), String> + Send>;

/// The state the status callback writes: one outstanding call at a time on the request
/// handle; on a WebSocket, one read and one write at a time.
pub struct Op {
    done: usize,
    closed: usize,
    read_done: usize,
    write_done: usize,
    ws_closed: usize,
    error: AtomicU32,
    bytes: AtomicU32,
    secure: AtomicU32,
    read_err: AtomicU32,
    read_n: AtomicU32,
    read_type: AtomicU32,
    write_err: AtomicU32,
    aborted: AtomicBool,
    /// the request handle, until whoever closes it first takes it
    handle: AtomicPtr<c_void>,
    /// the WebSocket handle, the same way, and what it was (to tell its callbacks apart)
    socket: AtomicPtr<c_void>,
    sock_h: std::sync::atomic::AtomicUsize,
    tls: Mutex<Option<TlsCheck>>,
    tls_checked: AtomicBool,
    tls_bad: Mutex<Option<String>>,
}

// SAFETY: the events are kernel handles (usable from any thread); the rest is atomics and
// mutexes.
unsafe impl Send for Op {}
// SAFETY: as Send's: every field is shared through atomics, mutexes or kernel handles.
unsafe impl Sync for Op {}

impl Drop for Op {
    fn drop(&mut self) {
        // SAFETY: made by CreateEventW, each once.
        unsafe {
            for h in [self.done, self.closed, self.read_done, self.write_done, self.ws_closed] {
                CloseHandle(h as Handle);
            }
        }
    }
}

impl Op {
    fn new() -> Option<Arc<Op>> {
        // SAFETY: plain event objects: four auto-reset, the two "closing" ones manual.
        let ev = unsafe { [CreateEventW(null_mut(), 0, 0, null()), CreateEventW(null_mut(), 1, 0, null()), CreateEventW(null_mut(), 0, 0, null()), CreateEventW(null_mut(), 0, 0, null()), CreateEventW(null_mut(), 1, 0, null())] };
        if ev.iter().any(|h| h.is_null()) {
            for h in ev {
                if !h.is_null() {
                    // SAFETY: made above.
                    unsafe { CloseHandle(h) };
                }
            }
            return None;
        }
        Some(Arc::new(Op {
            done: ev[0] as usize,
            closed: ev[1] as usize,
            read_done: ev[2] as usize,
            write_done: ev[3] as usize,
            ws_closed: ev[4] as usize,
            error: AtomicU32::new(0),
            bytes: AtomicU32::new(0),
            secure: AtomicU32::new(0),
            read_err: AtomicU32::new(0),
            read_n: AtomicU32::new(0),
            read_type: AtomicU32::new(0),
            write_err: AtomicU32::new(0),
            aborted: AtomicBool::new(false),
            handle: AtomicPtr::new(null_mut()),
            socket: AtomicPtr::new(null_mut()),
            sock_h: std::sync::atomic::AtomicUsize::new(0),
            tls: Mutex::new(None),
            tls_checked: AtomicBool::new(false),
            tls_bad: Mutex::new(None),
        }))
    }

    fn signal(h: usize) {
        // SAFETY: a live event.
        unsafe { SetEvent(h as Handle) };
    }

    /// Closes the handle if nobody has yet; true if this call did.
    fn close_claimed(&self, aborting: bool) -> bool {
        let h = self.handle.swap(null_mut(), Ordering::AcqRel);
        if h.is_null() {
            return false;
        }
        if aborting {
            self.aborted.store(true, Ordering::Release);
        }
        // SAFETY: the handle was ours to close, once.
        unsafe { WinHttpCloseHandle(h) };
        true
    }

    fn run_tls(&self, h: Hinternet) {
        let mut g = self.tls.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(check) = g.as_mut() {
            let cert = server_cert(h);
            if let Err(why) = check(cert.as_ref()) {
                *self.tls_bad.lock().unwrap_or_else(|p| p.into_inner()) = Some(why);
                drop(g);
                self.close_claimed(false); // the send comes back cancelled
            }
        }
    }

    /// Waits for the call just started. Err(error) when it failed or the handle closed.
    fn wait(&self) -> Result<(), u32> {
        wait_pair(self.done, self.closed, &self.error)
    }
}

#[repr(C)]
struct WsStatus {
    bytes: u32,
    kind: u32,
}

#[repr(C)]
struct WsAsyncResult {
    result: AsyncResult,
    operation: u32,
}

const WS_RECEIVE_OPERATION: u32 = 1;

unsafe extern "system" fn status_callback(handle: Hinternet, context: usize, status: u32, info: *mut c_void, len: u32) {
    if context == 0 {
        return;
    }
    // SAFETY: the context is the Op the request was given, alive until HANDLE_CLOSING has
    // been seen for each handle (the owners' drops wait for it, and leak it if it never
    // comes).
    let op = unsafe { &*(context as *const Op) };
    let on_socket = handle as usize == op.sock_h.load(Ordering::Acquire) && !handle.is_null();
    match status {
        STATUS_SENDING_REQUEST => {
            if !op.tls_checked.swap(true, Ordering::AcqRel) {
                op.run_tls(handle);
            }
        }
        STATUS_SENDREQUEST_COMPLETE | STATUS_HEADERS_AVAILABLE => {
            op.error.store(0, Ordering::Release);
            Op::signal(op.done);
        }
        STATUS_WRITE_COMPLETE if !on_socket => {
            // SAFETY: WRITE_COMPLETE's info is the count written (a DWORD).
            let n = if info.is_null() { 0 } else { unsafe { *(info as *const u32) } };
            op.bytes.store(n, Ordering::Release);
            op.error.store(0, Ordering::Release);
            Op::signal(op.done);
        }
        STATUS_WRITE_COMPLETE | STATUS_CLOSE_COMPLETE | STATUS_SHUTDOWN_COMPLETE => {
            op.write_err.store(0, Ordering::Release);
            Op::signal(op.write_done);
        }
        STATUS_READ_COMPLETE if on_socket => {
            if !info.is_null() {
                // SAFETY: a WebSocket's READ_COMPLETE info is a WINHTTP_WEB_SOCKET_STATUS.
                let st = unsafe { &*(info as *const WsStatus) };
                op.read_n.store(st.bytes, Ordering::Release);
                op.read_type.store(st.kind, Ordering::Release);
                op.read_err.store(0, Ordering::Release);
                Op::signal(op.read_done);
            }
        }
        STATUS_READ_COMPLETE => {
            op.bytes.store(len, Ordering::Release);
            op.error.store(0, Ordering::Release);
            Op::signal(op.done);
        }
        STATUS_SECURE_FAILURE => {
            // SAFETY: SECURE_FAILURE's info is a DWORD of flags.
            let f = if info.is_null() { 0 } else { unsafe { *(info as *const u32) } };
            op.secure.store(f, Ordering::Release);
        }
        STATUS_REQUEST_ERROR if on_socket => {
            if !info.is_null() {
                // SAFETY: a WebSocket's REQUEST_ERROR info is a WINHTTP_WEB_SOCKET_ASYNC_RESULT.
                let r = unsafe { &*(info as *const WsAsyncResult) };
                if r.operation == WS_RECEIVE_OPERATION {
                    op.read_err.store(r.result.error, Ordering::Release);
                    Op::signal(op.read_done);
                } else {
                    op.write_err.store(r.result.error, Ordering::Release);
                    Op::signal(op.write_done);
                }
            }
        }
        STATUS_REQUEST_ERROR => {
            // SAFETY: REQUEST_ERROR's info is a WINHTTP_ASYNC_RESULT.
            let e = if info.is_null() { ERROR_INTERNAL_ERROR } else { unsafe { (*(info as *const AsyncResult)).error } };
            op.error.store(e, Ordering::Release);
            Op::signal(op.done);
        }
        STATUS_HANDLE_CLOSING => Op::signal(if on_socket { op.ws_closed } else { op.closed }),
        _ => {}
    }
}

fn wait_pair(done: usize, closed: usize, err: &AtomicU32) -> Result<(), u32> {
    let w = [done as Handle, closed as Handle];
    // SAFETY: two live events.
    let which = unsafe { WaitForMultipleObjects(2, w.as_ptr(), 0, INFINITE) };
    if which == WAIT_OBJECT_0 {
        let e = err.load(Ordering::Acquire);
        return if e == 0 { Ok(()) } else { Err(e) };
    }
    err.store(ERROR_OPERATION_CANCELLED, Ordering::Release);
    Err(ERROR_OPERATION_CANCELLED)
}

/// Breaks a request out of whatever it waits in, from another thread: closes its handle if
/// the worker has not. Clone and send it anywhere; the Op it holds stays alive with it.
#[derive(Clone)]
pub struct Aborter(Arc<Op>);

impl Aborter {
    pub fn abort(&self) {
        self.0.close_claimed(true);
    }
}

/// One HTTP request on a connection.
pub struct Request {
    conn: usize,
    op: Arc<Op>,
}

// SAFETY: WinHTTP handles may be used from any thread; the Op is Sync.
unsafe impl Send for Request {}

impl Request {
    /// Connects and opens the request. Err(error) on failure.
    pub fn open(s: Session, host: &str, port: u16, method: &str, target: &str, secure: bool) -> Result<Request, u32> {
        let Some(op) = Op::new() else { return Err(ERROR_NOT_ENOUGH_MEMORY) };
        let h = wide(host);
        // SAFETY: a live session and NUL-terminated strings.
        let conn = unsafe { WinHttpConnect(s.0 as Hinternet, h.as_ptr(), port, 0) };
        if conn.is_null() {
            return Err(last_error());
        }
        let flags = if secure { FLAG_SECURE } else { 0 } | FLAG_ESCAPE_DISABLE | FLAG_ESCAPE_DISABLE_QUERY;
        let (m, t) = (wide(method), wide(target));
        // SAFETY: as above; WINHTTP_DEFAULT_ACCEPT_TYPES is null.
        let req = unsafe { WinHttpOpenRequest(conn, m.as_ptr(), t.as_ptr(), null(), null(), null(), flags) };
        if req.is_null() {
            let e = last_error();
            // SAFETY: opened above.
            unsafe { WinHttpCloseHandle(conn) };
            return Err(e);
        }
        op.handle.store(req, Ordering::Release);
        let ctx = Arc::as_ptr(&op) as usize;
        // SAFETY: the callback and its context outlive the handle (drop waits for
        // HANDLE_CLOSING); the option takes a pointer-sized value.
        unsafe {
            WinHttpSetStatusCallback(req, Some(status_callback), FLAG_ALL_COMPLETIONS | STATUS_SECURE_FAILURE | STATUS_HANDLE_CREATED | STATUS_HANDLE_CLOSING | STATUS_SENDING_REQUEST | STATUS_REQUEST_SENT, 0);
            WinHttpSetOption(req, OPTION_CONTEXT_VALUE, &ctx as *const usize as *const c_void, std::mem::size_of::<usize>() as u32);
        }
        Ok(Request { conn: conn as usize, op })
    }

    fn h(&self) -> Hinternet {
        self.op.handle.load(Ordering::Acquire)
    }

    fn set_u32(&self, option: u32, v: u32) {
        // SAFETY: a DWORD option on the request handle (a closed one fails harmlessly).
        unsafe { WinHttpSetOption(self.h(), option, &v as *const u32 as *const c_void, 4) };
    }

    /// No redirects, no cookies (rdil-net does both), decompression on.
    pub fn plain_features(&self) {
        self.set_u32(OPTION_DISABLE_FEATURE, DISABLE_REDIRECTS | DISABLE_COOKIES);
        self.set_u32(OPTION_DECOMPRESSION, DECOMPRESSION_FLAG_ALL);
    }

    /// Connect and read timeouts in ms (0: none); the read one also covers waiting for the
    /// status line.
    pub fn timeouts(&self, connect_ms: i32, read_ms: i32) {
        // SAFETY: a live handle.
        unsafe { WinHttpSetTimeouts(self.h(), connect_ms, connect_ms, read_ms, read_ms) };
        if read_ms > 0 {
            self.set_u32(OPTION_RECEIVE_RESPONSE_TIMEOUT, read_ms as u32);
        }
    }

    pub fn security_flags(&self, flags: u32) {
        self.set_u32(OPTION_SECURITY_FLAGS, flags);
    }

    /// Answer a proxy's NTLM / Negotiate with the signed-in user.
    pub fn autologon_low(&self) {
        self.set_u32(OPTION_AUTOLOGON_POLICY, AUTOLOGON_SECURITY_LEVEL_LOW);
    }

    /// WinHTTP's own pings on a quiet WebSocket, every `ms` (at least 15 s).
    pub fn websocket_keepalive(&self, ms: u32) {
        self.set_u32(OPTION_WEB_SOCKET_KEEPALIVE_INTERVAL, ms.max(15000));
    }

    /// Every timeout the same (the WebSocket handshake's).
    pub fn all_timeouts(&self, ms: i32) {
        // SAFETY: a live handle.
        unsafe { WinHttpSetTimeouts(self.h(), ms, ms, ms, ms) };
    }

    /// Redirects and cookies off, decompression left alone (the handshake).
    pub fn no_redirects_or_cookies(&self) {
        self.set_u32(OPTION_DISABLE_FEATURE, DISABLE_REDIRECTS | DISABLE_COOKIES);
    }

    pub fn upgrade_to_websocket(&self) {
        // SAFETY: the option takes no value.
        unsafe { WinHttpSetOption(self.h(), OPTION_UPGRADE_TO_WEB_SOCKET, null(), 0) };
    }

    /// What runs before the headers go out (see the module's notes).
    pub fn set_tls_check(&self, f: TlsCheck) {
        *self.op.tls.lock().unwrap_or_else(|p| p.into_inner()) = Some(f);
    }

    /// A new round of the send (a proxy's): the check runs again.
    pub fn tls_recheck(&self) {
        self.op.tls_checked.store(false, Ordering::Release);
    }

    /// The backstop for a WinHTTP that did not say SENDING_REQUEST: the check, now.
    pub fn tls_check_now(&self) -> Result<(), String> {
        if self.op.tls_checked.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        let mut g = self.op.tls.lock().unwrap_or_else(|p| p.into_inner());
        match g.as_mut() {
            Some(check) => {
                let cert = server_cert(self.h());
                check(cert.as_ref())
            }
            None => Ok(()),
        }
    }

    /// Why the check in the callback refused the server, if it did.
    pub fn tls_refused(&self) -> Option<String> {
        self.op.tls_bad.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    /// What SECURE_FAILURE said.
    pub fn secure_flags(&self) -> u32 {
        self.op.secure.load(Ordering::Acquire)
    }

    pub fn aborter(&self) -> Aborter {
        Aborter(self.op.clone())
    }

    /// Whether a cancel closed the handle under the worker.
    pub fn aborted(&self) -> bool {
        self.op.aborted.load(Ordering::Acquire)
    }

    /// Sends the headers (`headers`: "Name: value\r\n" lines); `total` is the body's
    /// length, or 0 for none / chunked. Waits.
    pub fn send(&self, headers: &str, total: u32) -> Result<(), u32> {
        let w: Vec<u16> = headers.encode_utf16().collect();
        let (p, n) = if w.is_empty() { (null(), 0) } else { (w.as_ptr(), w.len() as u32) };
        let ctx = Arc::as_ptr(&self.op) as usize;
        // SAFETY: the headers live until the call returns (WinHTTP copies them).
        if unsafe { WinHttpSendRequest(self.h(), p, n, null(), 0, total, ctx) } == 0 {
            return Err(last_error());
        }
        self.op.wait()
    }

    pub fn write(&self, data: &[u8]) -> Result<(), u32> {
        // SAFETY: the buffer outlives the wait below, which is where the call completes.
        if unsafe { WinHttpWriteData(self.h(), data.as_ptr() as *const c_void, data.len() as u32, null_mut()) } == 0 {
            return Err(last_error());
        }
        self.op.wait()
    }

    pub fn receive(&self) -> Result<(), u32> {
        // SAFETY: a live handle.
        if unsafe { WinHttpReceiveResponse(self.h(), null_mut()) } == 0 {
            return Err(last_error());
        }
        self.op.wait()
    }

    /// The status code, 0 when none.
    pub fn status_code(&self) -> i32 {
        let (mut code, mut size) = (0u32, 4u32);
        // SAFETY: a DWORD out.
        let ok = unsafe { WinHttpQueryHeaders(self.h(), QUERY_STATUS_CODE | QUERY_FLAG_NUMBER, null(), &mut code as *mut u32 as *mut c_void, &mut size, null_mut()) };
        if ok != 0 { code as i32 } else { 0 }
    }

    /// A header WinHTTP holds as text (QUERY_STATUS_TEXT, QUERY_RAW_HEADERS_CRLF), "" when
    /// none.
    pub fn query_text(&self, what: u32) -> String {
        let mut size = 0u32;
        // SAFETY: asks the size only.
        unsafe { WinHttpQueryHeaders(self.h(), what, null(), null_mut(), &mut size, null_mut()) };
        if size == 0 {
            return String::new();
        }
        let mut buf = vec![0u16; size as usize / 2 + 1];
        // SAFETY: `buf` holds `size` bytes.
        if unsafe { WinHttpQueryHeaders(self.h(), what, null(), buf.as_mut_ptr() as *mut c_void, &mut size, null_mut()) } == 0 {
            return String::new();
        }
        narrow(&buf[..size as usize / 2])
    }

    /// Up to `buf.len()` bytes of the body; 0 at its end.
    pub fn read(&self, buf: &mut [u8]) -> Result<usize, u32> {
        // SAFETY: the buffer outlives the wait, where the read completes.
        if unsafe { WinHttpReadData(self.h(), buf.as_mut_ptr() as *mut c_void, buf.len() as u32, null_mut()) } == 0 {
            return Err(last_error());
        }
        self.op.wait()?;
        Ok(self.op.bytes.load(Ordering::Acquire) as usize)
    }

    /// (supported, first, target) of a 401/407.
    pub fn auth_schemes(&self) -> Option<(u32, u32, u32)> {
        let (mut s, mut f, mut t) = (0, 0, 0);
        // SAFETY: three DWORD outs.
        (unsafe { WinHttpQueryAuthSchemes(self.h(), &mut s, &mut f, &mut t) } != 0).then_some((s, f, t))
    }

    /// Credentials for the proxy (None: the signed-in user's).
    pub fn set_proxy_credentials(&self, scheme: u32, user: Option<(&str, &str)>) -> bool {
        // SAFETY: NUL-terminated strings, or nulls for the logged-on user.
        unsafe {
            match user {
                Some((u, p)) => {
                    let (u, p) = (wide(u), wide(p));
                    WinHttpSetCredentials(self.h(), AUTH_TARGET_PROXY, scheme, u.as_ptr(), p.as_ptr(), null_mut()) != 0
                }
                None => WinHttpSetCredentials(self.h(), AUTH_TARGET_PROXY, scheme, null(), null(), null_mut()) != 0,
            }
        }
    }

    /// After a 101: the request becomes a WebSocket (the request handle and the
    /// connection are closed, as WinHTTP's samples do). Err(error) when it would not.
    pub fn complete_upgrade(self) -> Result<WebSocket, u32> {
        let ctx = Arc::as_ptr(&self.op) as usize;
        // SAFETY: a request that answered 101; its context is the Op.
        let ws = unsafe { WinHttpWebSocketCompleteUpgrade(self.h(), ctx) };
        if ws.is_null() {
            return Err(last_error());
        }
        self.op.sock_h.store(ws as usize, Ordering::Release);
        self.op.socket.store(ws, Ordering::Release);
        // SAFETY: the new handle gets the same callback, whose context it inherits.
        unsafe { WinHttpSetStatusCallback(ws, Some(status_callback), FLAG_ALL_COMPLETIONS | STATUS_HANDLE_CREATED | STATUS_HANDLE_CLOSING, 0) };
        let op = self.op.clone();
        drop(self); // the request handle and the connection go
        Ok(WebSocket { op })
    }
}

/// A WebSocket made from an upgraded request.
pub struct WebSocket {
    op: Arc<Op>,
}

// SAFETY: WinHTTP handles may be used from any thread; the Op is Sync.
unsafe impl Send for WebSocket {}
// SAFETY: as Send's; one read and one write may be outstanding at once, from two threads.
unsafe impl Sync for WebSocket {}

impl WebSocket {
    fn s(&self) -> Hinternet {
        self.op.socket.load(Ordering::Acquire)
    }

    /// Sends one message: binary or UTF-8.
    pub fn send(&self, binary: bool, data: &[u8]) -> Result<(), u32> {
        let s = self.s();
        if s.is_null() {
            return Err(ERROR_OPERATION_CANCELLED);
        }
        let p = if data.is_empty() { null() } else { data.as_ptr() as *const c_void };
        // SAFETY: the buffer outlives the wait, where the send completes.
        let r = unsafe { WinHttpWebSocketSend(s, if binary { 0 } else { 2 }, p, data.len() as u32) };
        if r != 0 {
            return Err(r);
        }
        wait_pair(self.op.write_done, self.op.ws_closed, &self.op.write_err)
    }

    /// Receives into `buf`: (bytes, buffer type) -- 0 binary message, 1 binary fragment,
    /// 2 UTF-8 message, 3 UTF-8 fragment, 4 close.
    pub fn receive(&self, buf: &mut [u8]) -> Result<(usize, u32), u32> {
        let s = self.s();
        if s.is_null() {
            return Err(ERROR_OPERATION_CANCELLED);
        }
        // SAFETY: the buffer outlives the wait, where the read completes.
        let r = unsafe { WinHttpWebSocketReceive(s, buf.as_mut_ptr() as *mut c_void, buf.len() as u32, null_mut(), null_mut()) };
        if r != 0 && r != 997 {
            return Err(r);
        }
        wait_pair(self.op.read_done, self.op.ws_closed, &self.op.read_err)?;
        Ok((self.op.read_n.load(Ordering::Acquire) as usize, self.op.read_type.load(Ordering::Acquire)))
    }

    /// Our close frame, without waiting for theirs (WinHttpWebSocketShutdown).
    pub fn shutdown(&self, status: u16, reason: &[u8]) -> Result<(), u32> {
        let s = self.s();
        if s.is_null() {
            return Err(ERROR_OPERATION_CANCELLED);
        }
        let p = if reason.is_empty() { null() } else { reason.as_ptr() as *const c_void };
        // SAFETY: the reason outlives the wait.
        let r = unsafe { WinHttpWebSocketShutdown(s, status, p, reason.len() as u32) };
        if r != 0 && r != 997 {
            return Err(r);
        }
        wait_pair(self.op.write_done, self.op.ws_closed, &self.op.write_err)
    }

    /// The close status and reason the server sent.
    pub fn close_status(&self) -> Option<(u16, Vec<u8>)> {
        let (mut st, mut used) = (0u16, 0u32);
        let mut buf = [0u8; 123];
        // SAFETY: the buffer is the most a close reason can be.
        let r = unsafe { WinHttpWebSocketQueryCloseStatus(self.s(), &mut st, buf.as_mut_ptr() as *mut c_void, 123, &mut used) };
        (r == 0).then(|| (st, buf[..used as usize].to_vec()))
    }

    /// What closes the socket from another thread (once).
    pub fn aborter(&self) -> WsAborter {
        WsAborter(self.op.clone())
    }
}

/// Closes a WebSocket's handle from another thread, once.
#[derive(Clone)]
pub struct WsAborter(Arc<Op>);

impl WsAborter {
    pub fn abort(&self) {
        let h = self.0.socket.swap(null_mut(), Ordering::AcqRel);
        if !h.is_null() {
            // SAFETY: taken from the slot: closed once.
            unsafe { WinHttpCloseHandle(h) };
        }
    }
}

impl Drop for WebSocket {
    fn drop(&mut self) {
        let h = self.op.socket.swap(null_mut(), Ordering::AcqRel);
        if !h.is_null() {
            // SAFETY: taken from the slot: closed once.
            unsafe { WinHttpCloseHandle(h) };
        }
        // SAFETY: a live event.
        if unsafe { WaitForSingleObject(self.op.ws_closed as Handle, 5000) } != WAIT_OBJECT_0 {
            std::mem::forget(self.op.clone());
        }
    }
}

impl Drop for Request {
    fn drop(&mut self) {
        self.op.close_claimed(false);
        // SAFETY: a live event.
        let got = unsafe { WaitForSingleObject(self.op.closed as Handle, 5000) };
        if got != WAIT_OBJECT_0 {
            // HANDLE_CLOSING never came: the callback may still look at the Op
            std::mem::forget(self.op.clone());
        }
        // SAFETY: the connection handle, ours, closed once.
        unsafe { WinHttpCloseHandle(self.conn as Hinternet) };
    }
}
