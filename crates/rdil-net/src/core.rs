//! The part of rdil-net that is the same everywhere (DIL's dil_net.cpp): one exchange's
//! bytes, the redirect rule, the retry rule, the worker pool, and the queue that hands a
//! chunk, a step of progress and the answer back to the frame thread in order.

use crate::backend::{self, Abort, Transfer};
use crate::detail::{self, CacheVerdict, Watch};
use crate::{error_name, log_line, logging, AuthScheme, CacheMode, Error, Headers, Method, Progress, Request, Response, Url, BODY_FAILED};
use rdil_core::post::Poster;
use rdil_core::PostHost;
use rdil_ui::Cx;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

fn lock<T: ?Sized>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

fn now_ms() -> f64 {
    static T0: LazyLock<Instant> = LazyLock::new(Instant::now);
    T0.elapsed().as_secs_f64() * 1000.0
}

/// 16 KB in, 16 KB out.
const BLOCK: usize = 16 * 1024;
/// How much of a redirect's own body is kept.
const REDIRECT_BODY_CAP: usize = 64 * 1024;

//-----------------------------------------------------------------------------
// What can be aborted, and the two-phase clock's verdict
//-----------------------------------------------------------------------------

/// Where a backend registers what can break its hop out of a read: on the call for an
/// async request (a cancel reaches it), on the exchange for a synchronous one (only the
/// watchdog does).
#[derive(Default)]
pub(crate) struct AbortSlot {
    abort: Mutex<Option<Abort>>,
    /// 0, or the phase that ran out plus one (written by the watchdog's thread)
    timed_out: AtomicI32,
    /// the call's cancel (always false for a synchronous send)
    cancel: AtomicBool,
}

impl AbortSlot {
    fn fire(&self) {
        let g = lock(&self.abort);
        if let Some(a) = g.as_ref() {
            a();
        }
    }
}

//-----------------------------------------------------------------------------
// One exchange
//-----------------------------------------------------------------------------

struct Exchange<'h> {
    call: Option<Arc<Call>>,
    slot: Arc<AbortSlot>,

    file: Option<File>,
    file_path: String,

    /// where the request's body comes from
    mem: Vec<u8>,
    mem_at: usize,
    up: Option<File>,
    source: Option<crate::BodySource>,

    prog: Progress,
    to_chunks: bool,
    to_file: bool,
    chunks_delivered: bool,
    /// the request had a chunk handler but no frame thread (a synchronous send)
    sync: SyncHooks<'h>,
    on_progress: bool,

    recv_first: f64,
    recv_last: f64,

    watch: Option<Arc<dyn Watch>>,
    poll_saw_timeout: bool,
    first_ms: i32,
    stall_ms: i32,

    auth_may_answer: bool,
    follow_redirects: bool,

    tee: Option<Vec<u8>>,
    tee_cap: usize,
    tee_over: bool,

    stopped: bool,
    stop_error: Error,
    stop_message: String,
}

impl Exchange<'_> {
    fn cancelled(&self) -> bool {
        self.slot.cancel.load(Ordering::Relaxed)
    }

    fn stop(&mut self, why: String) {
        self.stopped = true;
        self.stop_error = Error::Io;
        self.stop_message = why;
    }

    /// The upload side, from the start.
    fn open_body(&mut self, r: &Request) -> bool {
        self.up = None;
        self.mem.clear();
        self.mem_at = 0;
        self.source = None;
        if !r.upload_from.is_empty() {
            match File::open(&r.upload_from) {
                Ok(f) => self.up = Some(f),
                Err(_) => {
                    self.stop(format!("cannot read {}", r.upload_from));
                    return false;
                }
            }
            return true;
        }
        if let Some(open) = &r.body_open {
            match open() {
                Some(s) => self.source = Some(s),
                None => {
                    self.stop("the request body cannot be read again".to_string());
                    return false;
                }
            }
            return true;
        }
        if let Some(s) = &r.body_source {
            self.source = Some(s.clone());
            return true;
        }
        self.mem = r.body.clone();
        true
    }

    fn give(&mut self, upload_from: &str, buf: &mut [u8]) -> usize {
        if self.stopped {
            return 0;
        }
        if let Some(f) = self.up.as_mut() {
            return match f.read(buf) {
                Ok(n) => n,
                Err(_) => {
                    self.stop(format!("cannot read {upload_from}"));
                    0
                }
            };
        }
        if let Some(s) = self.source.clone() {
            let n = (lock(&s))(buf);
            if n == BODY_FAILED {
                self.stop("the request's body could not be read (a file it sends is missing or changed)".to_string());
                return 0;
            }
            return n.min(buf.len());
        }
        let n = (self.mem.len() - self.mem_at).min(buf.len());
        buf[..n].copy_from_slice(&self.mem[self.mem_at..self.mem_at + n]);
        self.mem_at += n;
        n
    }

    fn open_file(&mut self, to: &str) -> bool {
        if self.file.is_some() {
            return true;
        }
        match File::create(to) {
            Ok(f) => {
                self.file = Some(f);
                self.file_path = to.to_string();
                true
            }
            Err(_) => {
                self.stop(format!("cannot write {to}"));
                false
            }
        }
    }

    fn finish_file(&mut self, keep: bool, out: Option<&mut Response>) {
        let Some(f) = self.file.take() else { return };
        drop(f);
        if keep {
            if let Some(o) = out {
                o.saved_to = self.file_path.clone();
            }
        } else if !self.file_path.is_empty() {
            detail::remove_file(&self.file_path); // a part of a file is worse than none
        }
    }

    fn reset_counts(&mut self) {
        self.prog.sent = 0;
        self.prog.to_send = -1;
        self.prog.received = 0;
        self.prog.to_receive = -1;
        self.prog.status = 0;
        self.finish_file(false, None);
    }

    fn note_bytes(&mut self) {
        let t = now_ms();
        if self.recv_first < 0.0 {
            self.recv_first = t;
        }
        self.recv_last = t;
        if let Some(w) = &self.watch {
            w.touch();
        }
    }

    fn report_progress(&mut self) {
        if !self.on_progress {
            return;
        }
        if let Some(c) = &self.call {
            queue_progress(c);
        } else if let Some(p) = self.sync.progress.as_mut() {
            p(&self.prog);
        }
    }

    fn note_sent(&mut self, out: &mut Response, n: i64, total: i64) {
        self.prog.sent = n;
        self.prog.to_send = total;
        out.uploaded = n;
        if let Some(w) = &self.watch {
            w.touch();
        }
        record_progress(self.call.as_deref(), &self.prog);
        self.report_progress();
    }

    fn note_received(&mut self, out: &mut Response, n: i64, total: i64) {
        if n > 0 {
            self.note_bytes();
        }
        self.prog.received = n;
        self.prog.to_receive = total;
        self.prog.status = out.status;
        out.downloaded = n;
        record_progress(self.call.as_deref(), &self.prog);
        self.report_progress();
    }

    fn take(&mut self, out: &mut Response, download_to: &str, data: &[u8]) -> bool {
        if !data.is_empty() {
            self.note_bytes();
        }
        if !self.tee_over {
            if let Some(t) = self.tee.as_mut() {
                if t.len() + data.len() > self.tee_cap {
                    self.tee_over = true;
                    *t = Vec::new();
                } else {
                    t.extend_from_slice(data);
                }
            }
        }
        // a redirect's own body, or a challenge about to be answered: not the app's
        let redirecting = self.follow_redirects && (300..400).contains(&out.status) && out.headers.has("Location");
        let challenged = self.auth_may_answer && out.status == 401 && out.headers.has("WWW-Authenticate");
        if redirecting || challenged {
            if out.body.len() < REDIRECT_BODY_CAP {
                out.body.extend_from_slice(data);
            }
            return true;
        }
        if self.to_file {
            if !self.open_file(download_to) {
                return false;
            }
            if self.file.as_mut().is_some_and(|f| f.write_all(data).is_err()) {
                self.stop(format!("the download could not be written to {}", self.file_path));
                return false;
            }
            return true;
        }
        if self.to_chunks && self.call.is_none() {
            if !data.is_empty() {
                if let Some(c) = self.sync.chunk.as_mut() {
                    c(data);
                    self.chunks_delivered = true;
                }
            }
            return true;
        }
        if self.to_chunks {
            let c = self.call.clone().expect("checked");
            if !wait_for_room(&c) {
                return false;
            }
            queue_event(&c, Event::Chunk(data.to_vec()));
            if !data.is_empty() {
                self.chunks_delivered = true;
            }
            return true;
        }
        out.body.extend_from_slice(data);
        true
    }
}

/// What the backend is handed: the exchange, the hop and the answer being filled.
struct Tx<'a, 'h> {
    x: &'a mut Exchange<'h>,
    hop: &'a Request,
    out: &'a mut Response,
    length: i64,
}

impl Transfer for Tx<'_, '_> {
    fn out(&mut self) -> &mut Response {
        self.out
    }
    fn length(&self) -> i64 {
        self.length
    }
    fn pull(&mut self, buf: &mut [u8]) -> usize {
        self.x.give(&self.hop.upload_from, buf)
    }
    fn push(&mut self, data: &[u8]) -> bool {
        self.x.take(self.out, &self.hop.download_to, data)
    }
    fn sent(&mut self, n: i64, total: i64) {
        self.x.note_sent(self.out, n, total)
    }
    fn received(&mut self, n: i64, total: i64) {
        self.x.note_received(self.out, n, total)
    }
    fn cancelled(&mut self) -> bool {
        if self.x.cancelled() || self.x.stopped {
            return true;
        }
        if self.x.slot.timed_out.load(Ordering::Acquire) != 0 {
            self.x.poll_saw_timeout = true;
            return true;
        }
        false
    }
    fn answering(&mut self) {
        if let Some(w) = &self.x.watch {
            w.answering();
        }
    }
    fn abortable(&mut self, abort: Option<Abort>) {
        let slot = &self.x.slot;
        let mut g = lock(&slot.abort);
        *g = abort;
        // cancelled or timed out between the top of the hop and here: abort now
        let already = slot.cancel.load(Ordering::Relaxed) || slot.timed_out.load(Ordering::Acquire) != 0;
        if already {
            if let Some(a) = g.as_ref() {
                a();
            }
        }
    }
    fn rewind(&mut self) -> bool {
        if self.hop.body_source.is_some() && self.hop.body_open.is_none() {
            return false;
        }
        if !self.x.open_body(self.hop) {
            return false;
        }
        self.x.prog.sent = 0;
        self.out.uploaded = 0;
        true
    }
}

/// An answer that did not come from the network (the cache's), handed on as a backend
/// would hand one.
fn deliver_stored(x: &mut Exchange<'_>, out: &mut Response, download_to: &str, stored: &Response) {
    out.status = stored.status;
    out.status_text = stored.status_text.clone();
    out.headers = stored.headers.clone();
    out.body.clear();
    let b = &stored.body;
    let total = b.len() as i64;
    x.note_received(out, 0, total);
    let mut at = 0;
    while at < b.len() {
        let n = (b.len() - at).min(BLOCK);
        if !x.take(out, download_to, &b[at..at + n]) {
            break;
        }
        at += n;
        x.note_received(out, at as i64, total);
    }
}

fn printable(s: &str) -> String {
    s.chars().take(60).map(|c| if (c as u32) < 0x20 || c as u32 == 0x7f { '?' } else { c }).collect()
}

/// One request's hops: redirects followed here, one rule for every backend.
fn perform_hops(original: &Request, out: &mut Response, x: &mut Exchange<'_>) {
    let Some(mut url) = Url::parse(&original.url) else {
        out.error = Error::BadUrl;
        out.message = format!("not an absolute URL: {}", original.url);
        out.url = original.url.clone();
        return;
    };
    detail::escape_wire_url(&mut url);

    for e in &original.headers {
        if !detail::header_fits(&e.name, &e.value) {
            out.error = Error::Unsupported;
            out.message = format!("the header \"{}\" has a line break or a character no header may carry", printable(&e.name));
            out.url = original.url.clone();
            return;
        }
    }

    let mut hop = original.clone();
    hop.url = url.str();

    let carried = original.headers.find("Cookie").map(str::to_string);
    let first = url.clone();
    let mut left_first = false;

    let hooks = detail::hooks();
    let (cookie, auth, watch_start, cache, proxy) = (hooks.cookie, hooks.auth, hooks.watch, hooks.cache, hooks.proxy);
    drop(hooks);

    let phased = original.first_byte_timeout_ms > 0 || original.stall_timeout_ms > 0;
    x.first_ms = if original.first_byte_timeout_ms > 0 { original.first_byte_timeout_ms } else { original.read_timeout_ms };
    x.stall_ms = if original.stall_timeout_ms > 0 { original.stall_timeout_ms } else { original.read_timeout_ms };
    if phased {
        hop.read_timeout_ms = if watch_start.is_some() { 0 } else { x.first_ms };
    }

    let wants_auth = auth.is_some() && original.auth_scheme != AuthScheme::None && !original.headers.has("Authorization");
    let mut auth_added = false;
    let mut resend = false;
    let mut auth_tries = 0;
    let mut redirects = 0;

    loop {
        if url.scheme != "http" && url.scheme != "https" {
            out.error = Error::BadUrl;
            out.message = format!("no backend for {}://", url.scheme);
            out.url = hop.url.clone();
            return;
        }
        if url.scheme == "http" && !original.tls.allow_cleartext {
            out.error = Error::Unsupported;
            out.message = format!("plain http is off for this request; set tls.allow_cleartext for {}", url.host);
            out.url = hop.url.clone();
            return;
        }
        if x.cancelled() {
            out.error = Error::Cancelled;
            out.message = "cancelled".to_string();
            out.url = hop.url.clone();
            return;
        }

        if let (Some((apply, _)), true) = (cookie, original.use_cookies) {
            hop.headers.remove("Cookie");
            if let (Some(c), false) = (&carried, left_first) {
                hop.headers.set("Cookie", c);
            }
            apply(&hop.url.clone(), &mut hop.headers, original.cookie_jar.as_ref());
        }

        let mut preauthorized = false;
        if wants_auth {
            let (pre, _) = auth.expect("wants_auth");
            if !resend {
                if auth_added {
                    hop.headers.remove("Authorization");
                }
                auth_tries = 0;
                auth_added = pre(original, &mut hop);
                preauthorized = auth_added;
            }
        }
        resend = false;
        x.auth_may_answer = wants_auth && auth_tries < 3;
        x.follow_redirects = hop.follow_redirects;

        let attempt = out.attempts;
        *out = Response { url: hop.url.clone(), attempts: attempt, ..Response::default() };
        x.prog.received = 0;
        x.prog.to_receive = -1;
        x.prog.status = 0;
        x.recv_first = -1.0;
        x.recv_last = -1.0;

        if !x.open_body(&hop) {
            out.error = x.stop_error;
            out.message = x.stop_message.clone();
            return;
        }

        let cacheable = cache.is_some() && hop.method == Method::Get && original.cache_mode != CacheMode::NoStore;
        let mut stored = Response::new();
        let mut served = false;
        let mut revalidating = false;
        let mut conditional = Headers::default();
        x.tee = None;
        x.tee_over = false;
        if let (Some(c), true) = (cache, cacheable) {
            match (c.lookup)(&hop, &mut stored, &mut conditional) {
                CacheVerdict::Unavailable => {
                    out.error = Error::Offline;
                    out.message = "not in the cache, and the request said not to use the network (CacheOnly)".to_string();
                    x.up = None;
                    return;
                }
                CacheVerdict::Fresh => served = true,
                CacheVerdict::Revalidate => {
                    revalidating = true;
                    for h in &conditional {
                        hop.headers.set(&h.name, &h.value);
                    }
                }
                CacheVerdict::Miss => {}
            }
            if !served {
                x.tee = Some(Vec::new());
                x.tee_cap = (c.max_entry)();
            }
        }

        if served {
            deliver_stored(x, out, &hop.download_to, &stored);
            out.from_cache = true;
            x.up = None;
            if logging() {
                log_line(&format!("-> {}, from the cache", hop.url));
            }
        } else {
            let length = if !hop.upload_from.is_empty() && x.up.is_some() {
                x.up.as_ref().and_then(|f| f.metadata().ok()).map_or(-1, |m| m.len() as i64)
            } else if hop.body_source.is_some() {
                hop.body_length
            } else {
                hop.body.len() as i64
            };
            x.prog.to_send = length;
            out.uploaded = 0;

            x.slot.timed_out.store(0, Ordering::Release);
            x.poll_saw_timeout = false;
            if let (true, Some(start)) = (phased, watch_start) {
                let slot = x.slot.clone();
                x.watch = Some(start(
                    x.first_ms,
                    x.stall_ms,
                    Arc::new(move |phase| {
                        slot.timed_out.store(phase + 1, Ordering::Release);
                        slot.fire();
                    }),
                ));
            }

            if let (Some(p), true) = (proxy, hop.proxy_user.is_empty() && !hop.proxy_system_credentials) {
                (p.fill)(&mut hop);
            }

            {
                let mut t = Tx { x: &mut *x, hop: &hop, out: &mut *out, length };
                backend::perform(&hop, &mut t);
            }

            if let (Some(p), true) = (proxy, out.error == Error::None && out.status == 407) {
                (p.refused)(&hop, out);
            }
            if let Some(w) = x.watch.take() {
                w.stop();
            }
            x.up = None;
            *lock(&x.slot.abort) = None;
            let kept = x.tee.take();

            if revalidating {
                for h in &conditional {
                    hop.headers.remove(&h.name);
                }
            }
            if let (Some((_, store)), true) = (cookie, original.use_cookies && out.error == Error::None) {
                let at = if out.url.is_empty() { hop.url.clone() } else { out.url.clone() };
                store(&at, &out.headers, original.cookie_jar.as_ref());
            }
            let whole = out.error == Error::None && !x.stopped && !x.cancelled() && x.slot.timed_out.load(Ordering::Acquire) == 0;
            if let (Some(c), true) = (cache, cacheable && whole) {
                if revalidating && out.status == 304 {
                    (c.refresh)(&hop, out, &mut stored);
                    let at = out.url.clone();
                    deliver_stored(x, out, &hop.download_to, &stored);
                    out.url = at;
                    out.from_cache = true;
                    out.revalidated = true;
                    if logging() {
                        log_line("-> 304, the cached answer is still good");
                    }
                } else {
                    (c.store)(&hop, out, kept.as_deref().unwrap_or(&[]), !x.tee_over);
                }
            }
            if let (Some(c), true) = (cache, whole && out.status < 400 && matches!(hop.method, Method::Post | Method::Put | Method::Patch | Method::Delete)) {
                (c.invalidate)(&hop, out);
            }
        }

        if x.stopped {
            out.error = x.stop_error;
            out.message = x.stop_message.clone();
        }
        if x.cancelled() {
            out.error = Error::Cancelled;
            out.message = "cancelled".to_string();
        } else {
            let phase = x.slot.timed_out.load(Ordering::Acquire);
            if phase != 0 && (out.error != Error::None || x.poll_saw_timeout) {
                *out = Response { url: hop.url.clone(), attempts: attempt, error: Error::Timeout, ..Response::default() };
                out.message = if phase == 1 { format!("no answer within {} ms", x.first_ms) } else { format!("the answer stalled for {} ms", x.stall_ms) };
            }
        }

        if wants_auth && out.error == Error::None && out.status == 401 && auth_tries < 3 {
            let (_, answer) = auth.expect("wants_auth");
            if answer(original, &mut hop, out, preauthorized, auth_tries) {
                auth_tries += 1;
                auth_added = true;
                resend = true;
                if logging() {
                    log_line(&format!("-> 401, answering the challenge ({auth_tries})"));
                }
                continue;
            }
        }

        let is_redirect = out.error == Error::None && matches!(out.status, 301 | 302 | 303 | 307 | 308);
        if !is_redirect || !original.follow_redirects {
            break;
        }
        let Some(location) = out.headers.find("Location").filter(|l| !l.is_empty()).map(str::to_string) else { break };

        if redirects >= original.max_redirects {
            let last = out.url.clone();
            *out = Response { url: last, attempts: attempt, error: Error::TooManyRedirects, ..Response::default() };
            out.message = format!("more than {} redirects starting at {}", original.max_redirects, original.url);
            break;
        }
        if matches!(out.status, 307 | 308) && hop.body_source.is_some() && hop.body_open.is_none() {
            out.message = format!("not followed: a {} redirect needs the body again, and a streamed body cannot be sent twice", out.status);
            if logging() {
                log_line(&format!("-> {}, {}", out.status, out.message));
            }
            break;
        }
        let Some(mut next) = Url::resolve(&url, &location) else {
            out.error = Error::BadUrl;
            out.message = format!("a redirect to something that is not a URL: {location}");
            break;
        };
        detail::escape_wire_url(&mut next);
        url = next;
        hop.url = url.str();

        if !left_first && (url.scheme != first.scheme || url.host != first.host || url.effective_port() != first.effective_port()) {
            left_first = true;
            if original.headers.has("Authorization") {
                hop.headers.remove("Authorization");
            }
            if carried.is_some() {
                hop.headers.remove("Cookie");
            }
            if logging() {
                log_line(&format!("-> leaving {}: the request's own credentials stay behind", first.origin()));
            }
        }
        if (out.status == 303 && hop.method != Method::Head) || (matches!(out.status, 301 | 302) && hop.method == Method::Post) {
            hop.method = Method::Get;
            hop.body.clear();
            hop.upload_from.clear();
            hop.body_source = None;
            hop.body_open = None;
            hop.headers.remove("Content-Type");
            hop.headers.remove("Content-Length");
        }
        if logging() {
            log_line(&format!("-> {} {}, following to {}", out.status, out.status_text, hop.url));
        }
        redirects += 1;
    }
}

fn worth_retrying(r: &Request, out: &Response) -> bool {
    if out.error == Error::Cancelled {
        return false;
    }
    if r.retry.idempotent_only && !r.method.is_idempotent() {
        return false;
    }
    if r.body_source.is_some() && r.body_open.is_none() {
        return false;
    }
    match out.error {
        Error::Connect | Error::Timeout | Error::Io | Error::Offline => return true,
        Error::None => {}
        _ => return false,
    }
    matches!(out.status, 408 | 425 | 429 | 502 | 503 | 504)
}

/// Retry-After, when it is a count of seconds.
fn retry_after_ms(out: &Response) -> i32 {
    let Some(v) = out.headers.find("Retry-After").filter(|v| !v.is_empty()) else { return -1 };
    let (mut seconds, mut digits) = (0i32, false);
    for c in v.bytes() {
        if c == b' ' {
            continue;
        }
        if !c.is_ascii_digit() {
            return -1;
        }
        digits = true;
        seconds = seconds * 10 + (c - b'0') as i32;
        if seconds > 3600 {
            return 3600 * 1000;
        }
    }
    if digits { seconds * 1000 } else { -1 }
}

fn next_random() -> u32 {
    static SEED: AtomicU32 = AtomicU32::new(0x9e37_79b9);
    let mut s = SEED.load(Ordering::Relaxed);
    if s == 0x9e37_79b9 {
        s ^= now_ms() as u64 as u32;
    }
    s ^= s << 13;
    s ^= s >> 17;
    s ^= s << 5;
    SEED.store(s, Ordering::Relaxed);
    s
}

fn backoff_sleep(ms: i32, x: &Exchange<'_>) -> bool {
    let until = now_ms() + ms as f64;
    while now_ms() < until {
        if x.cancelled() {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

fn perform_request(given: &Request, out: &mut Response, call: Option<Arc<Call>>, slot: Arc<AbortSlot>, sync: SyncHooks<'_>) {
    let started = now_ms();
    let split;
    let r = if given.proxy.contains('@') {
        let mut s = given.clone();
        detail::split_proxy_credentials(&mut s);
        split = s;
        &split
    } else {
        given
    };

    // a synchronous send with no hook of its own for them drops chunks and progress
    let to_chunks = r.on_chunk.is_some() || sync.chunk.is_some();
    let on_progress = if call.is_some() { r.on_progress.is_some() } else { sync.progress.is_some() };

    let mut x = Exchange {
        call,
        slot,
        file: None,
        file_path: String::new(),
        mem: Vec::new(),
        mem_at: 0,
        up: None,
        source: None,
        prog: Progress::default(),
        to_chunks,
        to_file: !r.download_to.is_empty(),
        chunks_delivered: false,
        sync,
        on_progress,
        recv_first: -1.0,
        recv_last: -1.0,
        watch: None,
        poll_saw_timeout: false,
        first_ms: 0,
        stall_ms: 0,
        auth_may_answer: false,
        follow_redirects: r.follow_redirects,
        tee: None,
        tee_cap: 0,
        tee_over: false,
        stopped: false,
        stop_error: Error::None,
        stop_message: String::new(),
    };

    let log = logging();
    if log {
        let with = if r.body.is_empty() && r.upload_from.is_empty() && r.body_source.is_none() { "" } else { " (with a body)" };
        log_line(&format!("-> {} {}{}", r.method.name(), r.url, with));
    }

    let mut attempt = 1;
    loop {
        out.attempts = attempt;
        x.prog.attempt = attempt;
        perform_hops(r, out, &mut x);
        out.attempts = attempt;

        if attempt > r.retry.attempts || !worth_retrying(r, out) {
            break;
        }
        if x.chunks_delivered {
            if log {
                log_line(&format!("-> {}, not retried: part of the body already reached on_chunk", out.summary()));
            }
            break;
        }
        let mut wait = retry_after_ms(out);
        if wait < 0 || !r.retry.respect_retry_after {
            let mut ms = r.retry.initial_backoff_ms as f64;
            for _ in 1..attempt {
                ms *= r.retry.multiplier;
            }
            if ms > r.retry.max_backoff_ms as f64 {
                ms = r.retry.max_backoff_ms as f64;
            }
            if r.retry.jitter && ms > 0.0 {
                ms = ms * 0.5 + (next_random() % 1000) as f64 / 1000.0 * (ms * 0.5);
            }
            wait = ms as i32;
        }
        if log {
            log_line(&format!("-> {}, trying again in {} ms (attempt {} of {})", out.summary(), wait, attempt + 1, r.retry.attempts + 1));
        }
        if !backoff_sleep(wait, &x) {
            *out = Response { url: r.url.clone(), attempts: attempt, error: Error::Cancelled, message: "cancelled".to_string(), ..Response::default() };
            break;
        }
        x.reset_counts();
        x.stopped = false;
        x.stop_error = Error::None;
        x.stop_message.clear();
        attempt += 1;
    }

    x.up = None;
    let ok = out.ok();
    x.finish_file(ok, Some(out));
    out.elapsed_ms = now_ms() - started;
    out.receiving_ms = if x.recv_first >= 0.0 { x.recv_last - x.recv_first } else { 0.0 };

    if log {
        if out.failed() {
            log_line(&format!("<- {}: {} ({}, {:.0} ms)", error_name(out.error), out.message, out.url, out.elapsed_ms));
        } else {
            let n = if out.downloaded != 0 { out.downloaded } else { out.body.len() as i64 };
            log_line(&format!("<- {} {}, {} bytes ({}, {:.0} ms{})", out.status, out.status_text, n, out.url, out.elapsed_ms, if out.attempts > 1 { ", after trying again" } else { "" }));
        }
    }
}

/// What a synchronous send runs inline, on the calling thread, as the bytes move: a
/// synchronous request has no frame thread to wait for.
#[derive(Default)]
pub struct SyncHooks<'a> {
    pub chunk: Option<&'a mut dyn FnMut(&[u8])>,
    pub progress: Option<&'a mut dyn FnMut(&Progress)>,
}

/// Synchronous, on the calling thread: for code already off the frame thread. The
/// request's on_chunk / on_progress (frame-thread handlers) are not called; `hooks` are.
pub fn send_blocking(r: &Request, hooks: SyncHooks<'_>) -> Response {
    let mut out = Response::new();
    perform_request(r, &mut out, None, Arc::new(AbortSlot::default()), hooks);
    if let Some(t) = &r.on_worker {
        t(&mut out);
    }
    out
}

/// A synchronous send's cancel switch, for code that runs its requests on threads of its
/// own (an app's core without a window, an app's calibre client): what Handle::cancel
/// is to an asynchronous send. Cancelling ends the exchange with Error::Cancelled at the
/// next block, or at once when it is waiting.
#[derive(Clone, Default)]
pub struct Cancel(Arc<AbortSlot>);

impl std::fmt::Debug for Cancel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Cancel({})", self.is_cancelled())
    }
}

impl Cancel {
    pub fn new() -> Cancel {
        Cancel::default()
    }

    /// Idempotent; harmless after the answer has landed.
    pub fn cancel(&self) {
        if !self.0.cancel.swap(true, Ordering::AcqRel) {
            self.0.fire();
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.cancel.load(Ordering::Relaxed)
    }
}

/// send_blocking, stoppable from another thread through the Cancel given.
pub fn send_blocking_cancellable(r: &Request, hooks: SyncHooks<'_>, cancel: &Cancel) -> Response {
    let mut out = Response::new();
    perform_request(r, &mut out, None, cancel.0.clone(), hooks);
    if let Some(t) = &r.on_worker {
        t(&mut out);
    }
    out
}

//-----------------------------------------------------------------------------
// The call
//-----------------------------------------------------------------------------

/// Where a request is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Idle,
    Queued,
    Running,
    Finished,
}

pub(crate) struct Call {
    id: u64,
    state: AtomicI32,
    request: Request,
    response: OnceLock<Response>,
    progress: Mutex<(Progress, bool)>,
    slot: Arc<AbortSlot>,
    poster: Poster<Cx>,
}

fn record_progress(c: Option<&Call>, p: &Progress) {
    if let Some(c) = c {
        lock(&c.progress).0 = *p;
    }
}

//-----------------------------------------------------------------------------
// The pool, and the queue back to the frame thread
//-----------------------------------------------------------------------------

enum Event {
    Chunk(Vec<u8>),
    Progress,
    Done,
}

struct Pool {
    queue: Vec<Arc<Call>>,
    queued_bytes: usize,
    workers: i32,
    idle: i32,
    limit: i32,
    flight: i32,
}

struct PoolSync {
    m: Mutex<Pool>,
    work: Condvar,
    drained: Condvar,
}

static POOL: PoolSync = PoolSync { m: Mutex::new(Pool { queue: Vec::new(), queued_bytes: 0, workers: 0, idle: 0, limit: 4, flight: 0 }), work: Condvar::new(), drained: Condvar::new() };

const WORKER_IDLE_MS: u64 = 20000;
const MAX_QUEUED_BYTES: usize = 1024 * 1024;

/// Every event goes through here, in order, and wakes an idle app.
fn queue_event(c: &Arc<Call>, e: Event) {
    let mut p = lock(&POOL.m);
    if let Event::Chunk(b) = &e {
        p.queued_bytes += b.len();
    }
    let call = c.clone();
    // under the pool's lock: the order of the posts is the order of the events
    c.poster.post(move |cx| deliver(cx, call, e));
    drop(p);
}

fn queue_progress(c: &Arc<Call>) {
    {
        let mut g = lock(&c.progress);
        if g.1 {
            return; // one is waiting already: it carries the latest value
        }
        g.1 = true;
    }
    queue_event(c, Event::Progress);
}

fn wait_for_room(c: &Call) -> bool {
    let mut p = lock(&POOL.m);
    while p.queued_bytes > MAX_QUEUED_BYTES {
        if c.slot.cancel.load(Ordering::Relaxed) {
            return false;
        }
        p = POOL.drained.wait_timeout(p, Duration::from_millis(100)).unwrap_or_else(|e| e.into_inner()).0;
    }
    true
}

/// The frame thread's side of the handlers: the completion of each call in flight.
#[derive(Default)]
struct Frame {
    done: HashMap<u64, Box<dyn FnOnce(&mut Cx, &Response)>>,
}

fn deliver(cx: &mut Cx, c: Arc<Call>, e: Event) {
    match e {
        Event::Chunk(bytes) => {
            {
                let mut p = lock(&POOL.m);
                p.queued_bytes = p.queued_bytes.saturating_sub(bytes.len());
            }
            POOL.drained.notify_all();
            if let (Some(h), false) = (&c.request.on_chunk, bytes.is_empty()) {
                (lock(h))(cx, &bytes);
            }
        }
        Event::Progress => {
            let p = {
                let mut g = lock(&c.progress);
                g.1 = false;
                g.0
            };
            if let Some(h) = &c.request.on_progress {
                (lock(h))(cx, &p);
            }
        }
        Event::Done => {
            let h = cx.module::<Frame>().done.remove(&c.id);
            if let (Some(h), Some(r)) = (h, c.response.get()) {
                h(cx, r);
            }
        }
    }
}

fn finish(c: &Arc<Call>) {
    c.state.store(Status::Finished as i32, Ordering::Release);
    queue_event(c, Event::Done);
}

fn enqueue(c: Arc<Call>) {
    let spawn = {
        let mut p = lock(&POOL.m);
        p.queue.push(c);
        p.flight += 1;
        let spawn = p.queue.len() > p.idle as usize && p.workers < p.limit;
        if spawn {
            p.workers += 1;
        }
        spawn
    };
    POOL.work.notify_one();
    if spawn {
        let _ = std::thread::Builder::new().name("dilnet".to_string()).spawn(worker_main);
    }
}

fn worker_main() {
    loop {
        let c = {
            let mut p = lock(&POOL.m);
            if p.queue.is_empty() {
                p.idle += 1;
                p = POOL.work.wait_timeout_while(p, Duration::from_millis(WORKER_IDLE_MS), |p| p.queue.is_empty()).unwrap_or_else(|e| e.into_inner()).0;
                p.idle -= 1;
                if p.queue.is_empty() {
                    p.workers -= 1;
                    return;
                }
            }
            if p.workers > p.limit {
                p.workers -= 1;
                POOL.work.notify_one();
                return;
            }
            p.queue.remove(0)
        };
        c.state.store(Status::Running as i32, Ordering::Release);
        let mut out = Response::new();
        perform_request(&c.request, &mut out, Some(c.clone()), c.slot.clone(), SyncHooks::default());
        if let Some(t) = &c.request.on_worker {
            t(&mut out);
        }
        let _ = c.response.set(out);
        finish(&c);
        lock(&POOL.m).flight -= 1;
    }
}

//-----------------------------------------------------------------------------
// Handle
//-----------------------------------------------------------------------------

/// A small, copyable name for one request. Dropping it cancels nothing.
#[derive(Clone, Default)]
pub struct Handle {
    call: Option<Arc<Call>>,
}

impl std::fmt::Debug for Handle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Handle({:?})", self.status())
    }
}

impl PartialEq for Handle {
    fn eq(&self, o: &Handle) -> bool {
        match (&self.call, &o.call) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
}

static NOTHING: LazyLock<Response> = LazyLock::new(Response::default);

impl Handle {
    pub fn valid(&self) -> bool {
        self.call.is_some()
    }

    pub fn status(&self) -> Status {
        match &self.call {
            None => Status::Idle,
            Some(c) => match c.state.load(Ordering::Acquire) {
                1 => Status::Queued,
                2 => Status::Running,
                3 => Status::Finished,
                _ => Status::Idle,
            },
        }
    }

    pub fn finished(&self) -> bool {
        self.status() == Status::Finished
    }

    /// Meaningful once finished(); an empty response until then.
    pub fn response(&self) -> &Response {
        match &self.call {
            Some(c) if c.state.load(Ordering::Acquire) == Status::Finished as i32 => c.response.get().unwrap_or(&NOTHING),
            _ => &NOTHING,
        }
    }

    pub fn progress(&self) -> Progress {
        match &self.call {
            None => Progress::default(),
            Some(c) => lock(&c.progress).0,
        }
    }

    pub fn cancelling(&self) -> bool {
        self.call.as_ref().is_some_and(|c| c.slot.cancel.load(Ordering::Relaxed))
    }

    /// Stops it: the request finishes once, with `Error::Cancelled`, and its handler still
    /// runs. Idempotent; harmless after the answer has landed.
    pub fn cancel(&self) {
        let Some(c) = &self.call else { return };
        if c.slot.cancel.swap(true, Ordering::AcqRel) {
            return;
        }
        let taken = {
            let mut p = lock(&POOL.m);
            match p.queue.iter().position(|q| Arc::ptr_eq(q, c)) {
                Some(i) => {
                    p.queue.remove(i);
                    p.flight -= 1;
                    true
                }
                None => false,
            }
        };
        if taken {
            let r = Response { url: c.request.url.clone(), error: Error::Cancelled, message: "cancelled before it was sent".to_string(), attempts: 1, ..Response::default() };
            let _ = c.response.set(r);
            finish(c);
            return;
        }
        c.slot.fire();
    }

    /// The call's number (what a Fire answer looks its response up by).
    pub fn id(&self) -> u64 {
        self.call.as_ref().map_or(0, |c| c.id)
    }
}

//-----------------------------------------------------------------------------
// Making requests
//-----------------------------------------------------------------------------

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// Async: returns at once, the request on the pool. `on_done` runs on the frame thread,
/// at the top of the next frame. Call from the frame thread.
pub fn send(cx: &mut Cx, r: Request, on_done: impl FnOnce(&mut Cx, &Response) + 'static) -> Handle {
    let poster = cx.posted().poster();
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    cx.module::<Frame>().done.insert(id, Box::new(on_done));
    let c = Arc::new(Call { id, state: AtomicI32::new(Status::Queued as i32), request: r, response: OnceLock::new(), progress: Mutex::new((Progress::default(), false)), slot: Arc::new(AbortSlot::default()), poster });
    let h = Handle { call: Some(c.clone()) };
    enqueue(c);
    h
}

/// The answer kept for a Fire form: what `send_fire`'s function reads.
#[derive(Default)]
struct Answers {
    by_id: HashMap<u64, Handle>,
}

/// The Fire form (D74): `f` (a component's function) is called at the top of the frame
/// after the answer lands; it reads the answer with [`response`]`(cx, id)`, where `id` is
/// the handle's [`Handle::id`], passed to it as its first number.
pub fn send_fire(cx: &mut Cx, r: Request, f: rdil_ui::input::Fire) -> Handle {
    let h = send(cx, r, move |cx, res| {
        let _ = res;
        cx.queue_call(f, rdil_ui::call::Call::new());
    });
    cx.module::<Answers>().by_id.insert(h.id(), h.clone());
    h
}

/// The answer a Fire form's call is reading (an empty one for an id not known).
pub fn response(cx: &mut Cx, id: u64) -> Response {
    cx.module::<Answers>().by_id.get(&id).map(|h| h.response().clone()).unwrap_or_default()
}

pub fn get(cx: &mut Cx, url: &str, on_done: impl FnOnce(&mut Cx, &Response) + 'static) -> Handle {
    send(cx, Request::new(Method::Get, url), on_done)
}

pub fn get_with(cx: &mut Cx, url: &str, h: &Headers, on_done: impl FnOnce(&mut Cx, &Response) + 'static) -> Handle {
    let mut r = Request::new(Method::Get, url);
    r.headers = h.clone();
    send(cx, r, on_done)
}

pub fn head(cx: &mut Cx, url: &str, on_done: impl FnOnce(&mut Cx, &Response) + 'static) -> Handle {
    send(cx, Request::new(Method::Head, url), on_done)
}

pub fn del(cx: &mut Cx, url: &str, on_done: impl FnOnce(&mut Cx, &Response) + 'static) -> Handle {
    send(cx, Request::new(Method::Delete, url), on_done)
}

pub fn post(cx: &mut Cx, url: &str, body: impl Into<Vec<u8>>, content_type: &str, on_done: impl FnOnce(&mut Cx, &Response) + 'static) -> Handle {
    send(cx, Request::new(Method::Post, url).content(body, content_type), on_done)
}

pub fn put(cx: &mut Cx, url: &str, body: impl Into<Vec<u8>>, content_type: &str, on_done: impl FnOnce(&mut Cx, &Response) + 'static) -> Handle {
    send(cx, Request::new(Method::Put, url).content(body, content_type), on_done)
}

pub fn patch(cx: &mut Cx, url: &str, body: impl Into<Vec<u8>>, content_type: &str, on_done: impl FnOnce(&mut Cx, &Response) + 'static) -> Handle {
    send(cx, Request::new(Method::Patch, url).content(body, content_type), on_done)
}

/// Straight to a file, with progress; the file is removed if the transfer does not finish.
pub fn download(cx: &mut Cx, url: &str, path: &str, on_done: impl FnOnce(&mut Cx, &Response) + 'static, on_progress: Option<crate::ProgressHandler>) -> Handle {
    let mut r = Request::new(Method::Get, url);
    r.download_to = path.to_string();
    r.on_progress = on_progress;
    send(cx, r, on_done)
}

/// A file as the body of a POST, read as it is sent.
pub fn upload(cx: &mut Cx, url: &str, path: &str, content_type: &str, on_done: impl FnOnce(&mut Cx, &Response) + 'static, on_progress: Option<crate::ProgressHandler>) -> Handle {
    let mut r = Request::new(Method::Post, url);
    r.upload_from = path.to_string();
    r.on_progress = on_progress;
    r.headers.set("Content-Type", content_type);
    send(cx, r, on_done)
}

/// Runs what finished since the last call (the host does this at the top of every frame,
/// with the other posted tasks).
pub fn pump(cx: &mut Cx) {
    rdil_core::post::run_posted(cx);
}

/// Requests queued or running.
pub fn in_flight() -> i32 {
    lock(&POOL.m).flight
}

/// How many requests may be on the wire at once (default 4, at least 1).
pub fn set_max_workers(n: i32) {
    lock(&POOL.m).limit = n.max(1);
}

pub fn max_workers() -> i32 {
    lock(&POOL.m).limit
}
