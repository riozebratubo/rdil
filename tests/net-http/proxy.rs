//! DIL's tests/net-http/proxy_dtest.cpp: proxy authentication -- NTLM's
//! arithmetic against the spec's own example, ProxyAuth alone, the HTTP/1.1 reader over
//! bytes in memory, the CONNECT tunnel against a scripted connector, then the whole of
//! rdil-net (the core, the credential store, the portable HTTP/1.1 client and its CONNECT
//! tunnel) against servers/proxy_server.py's proxies, which demand Basic, Digest, NTLM or
//! Negotiate and check each answer.
//!
//! The backend here is what Android's becomes for a request with proxy credentials:
//! h1::perform() over a connector -- std's sockets, with "TLS" that only counts that it
//! was asked for (DIL's winsock_connector.h), so an "https" URL below is a real CONNECT
//! tunnel to a plain origin.
//!
//! Ports 18380-18385 (each suite of this crate has its own: the runner runs them at once).
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-net-http/proxy

use rdil_net::backend::h1::{self, Connector, Fail, Proxy, Reader, Stream, TcpConnector};
use rdil_net::backend::{Abort, Backend, Transfer};
use rdil_net::ntlm;
use rdil_net::proxyauth::{clear_proxy_credentials, on_proxy_auth_required, set_proxy_credentials, ProxyAuth, ProxyChallenge};
use rdil_net::status::Reachability;
use rdil_net::{base64_encode, Error, Headers, Method, Request, Response, Tls};
use rdil_test::{compare, rdil_suite_hooks, rdil_test, rdil_test_main, verify, verify2};
use rdil_test_net_http::{cx, read_log, start_server, stop_servers, work_dir};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};

const ORIGIN: u16 = 18380;
const BASIC: u16 = 18381;
const DIGEST: u16 = 18382;
const NTLM: u16 = 18383;
const NEGOTIATE: u16 = 18384;
const NONE: u16 = 18385;

// ---- a backend that is Android's proxy path on std's sockets ----

static SECURED: AtomicI32 = AtomicI32::new(0);

/// Plain sockets; "TLS" is the plain stream, counted.
struct Plain;

impl Connector for Plain {
    fn connect(&mut self, host: &str, port: i32, connect_timeout_ms: i32, read_timeout_ms: i32) -> Result<Box<dyn Stream>, Fail> {
        TcpConnector.connect(host, port, connect_timeout_ms, read_timeout_ms)
    }
    fn secure(&mut self, plain: Box<dyn Stream>, _: &str, _: i32, _: &Tls, _: i32, _: &mut Response) -> Result<Box<dyn Stream>, Fail> {
        SECURED.fetch_add(1, Ordering::SeqCst);
        Ok(plain)
    }
}

fn perform(r: &Request, t: &mut dyn Transfer) {
    let p = if r.proxy.is_empty() { Some(Proxy::default()) } else { h1::parse_proxy(&r.proxy) };
    let Some(p) = p else {
        let out = t.out();
        out.error = Error::BadUrl;
        out.message = format!("not a proxy: {}", r.proxy);
        return;
    };
    h1::perform(r, t, &mut Plain, &p);
}

fn no_reach(_: &mut Reachability) -> bool {
    false
}

const BACKEND: Backend = Backend { perform, log_enabled: || false, log: |_| {}, reachability: no_reach, watch_reachability: |_| {}, unwatch_reachability: || {}, reachability_foreground: |_| {} };

fn init_suite() {
    rdil_net::backend::set(Some(BACKEND));
    let log = work_dir().join("proxy-h1.log");
    let _ = std::fs::remove_file(&log);
    let mut args: Vec<String> = vec!["--origin".into(), ORIGIN.to_string()];
    for p in ["basic:18381", "digest:18382", "ntlm:18383", "negotiate:18384", "none:18385"] {
        args.push("--proxy".into());
        args.push(p.into());
    }
    args.extend(["--log".into(), log.to_string_lossy().into_owned(), "--seconds".into(), "300".into()]);
    start_server("proxy_server.py", &args, &[ORIGIN, NONE]);
}

rdil_suite_hooks!(Proxy, Some(init_suite), Some(stop_servers), None, None);

fn origin(path: &str, tunnel: bool) -> String {
    format!("{}://127.0.0.1:{ORIGIN}{path}", if tunnel { "https" } else { "http" })
}

fn proxy(port: u16) -> String {
    format!("127.0.0.1:{port}")
}

fn via_as(port: u16, url: &str, user: &str, pass: &str) -> Request {
    let mut r = Request::new(Method::Get, url);
    r.proxy = proxy(port);
    r.proxy_user = user.into();
    r.proxy_password = pass.into();
    r.tls.allow_cleartext = true;
    r.read_timeout_ms = 5000;
    r
}

fn via(port: u16, url: &str) -> Request {
    via_as(port, url, "alice", "s3cret")
}

fn send(r: &Request) -> Response {
    rdil_net::send_blocking(r, Default::default())
}

fn body(r: &Response) -> String {
    String::from_utf8_lossy(&r.body).into_owned()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(h: &str) -> Vec<u8> {
    (0..h.len() / 2).map(|i| u8::from_str_radix(&h[2 * i..2 * i + 2], 16).unwrap_or(0)).collect()
}

fn proxy_log() -> String {
    read_log("proxy-h1.log")
}

// ---- NTLM, against MS-NLMP 4.2.4 ----

rdil_test!(Ntlm, md4_rfc1320, {
    compare!(hex(&ntlm::md4(b"")), "31d6cfe0d16ae931b73c59d7e0c089c0");
    compare!(hex(&ntlm::md4(b"abc")), "a448017aaf21d8525fc10ae87aa6729d");
    compare!(hex(&ntlm::md4(b"message digest")), "d9130a8164549fe818874806e1c7014b");
});

rdil_test!(Ntlm, spec_example, {
    // MS-NLMP 4.2.4: User "User", domain "Domain", password "Password".
    let ntowf = ntlm::ntowf_v2("User", "Domain", "Password");
    compare!(hex(&ntowf), "0c868a403bfd7a93a3001ef22ef02e3f");
    let (server8, client8) = (unhex("0123456789abcdef"), unhex("aaaaaaaaaaaaaaaa"));
    compare!(hex(&ntlm::lm_v2(&ntowf, &server8, &client8)), "86c35097ac9cec102554764a57cccc19aaaaaaaaaaaaaaaa");
    let info = unhex("02000c0044006f006d00610069006e0001000c005300650072007600650072000000\
                      0000");
    let mut temp = unhex("0101000000000000");
    temp.extend_from_slice(&[0; 8]);
    temp.extend_from_slice(&client8);
    temp.extend_from_slice(&[0; 4]);
    temp.extend_from_slice(&info);
    temp.extend_from_slice(&[0; 4]);
    compare!(hex(&ntlm::nt_proof(&ntowf, &server8, &temp)), "68cd0ab851e51c96aabc927bebef6a1c");
});

rdil_test!(Ntlm, messages, {
    let n = ntlm::negotiate_message();
    compare!(n.len(), 32);
    compare!(&n[..8], b"NTLMSSP\0");
    verify!(ntlm::authenticate_message(b"not a challenge", "u", "d", "p", "w", None, None).is_none());
});

// ---- ProxyAuth, alone ----

rdil_test!(ProxyAuth, picks_the_strongest, {
    let mut h = Headers::default();
    h.add("Proxy-Authenticate", "Basic realm=\"x\"");
    h.add("Proxy-Authenticate", "NTLM");
    let mut a = ProxyAuth::new("DOM\\alice", "pw");
    verify!(a.next(&h, "GET", "http://x/").starts_with("NTLM "));
    verify!(a.connection_bound());
    let mut b = ProxyAuth::new("alice", "pw");
    let mut basic = Headers::default();
    basic.add("Proxy-Authenticate", "Basic realm=\"x\"");
    compare!(b.next(&basic, "GET", "http://x/"), format!("Basic {}", base64_encode(b"alice:pw")));
    compare!(b.next(&basic, "GET", "http://x/"), ""); // refused once: done
    let mut none = ProxyAuth::new("", "");
    compare!(none.next(&basic, "GET", "http://x/"), "");
    let (offered, realm) = ProxyAuth::offered(&basic);
    compare!(offered.len(), 1);
    compare!(realm, "x");
});

rdil_test!(ProxyAuth, every_challenge_in_one_value, {
    let mut both = Headers::default();
    both.add("Proxy-Authenticate", "Basic realm=\"p\", Digest realm=\"p\", nonce=\"abc\", qop=\"auth\"");
    let mut a = ProxyAuth::new("alice", "pw");
    verify!(a.next(&both, "GET", "http://x/").starts_with("Digest "));
    compare!(ProxyAuth::offered(&both).0.len(), 2);
    let mut quoted = Headers::default();
    quoted.add("Proxy-Authenticate", "Digest realm=\"corp, basic\", nonce=\"abc\", algorithm=SHA-512-256");
    let mut b = ProxyAuth::new("alice", "pw");
    compare!(b.next(&quoted, "GET", "http://x/"), ""); // no Basic was offered
    let (o, realm) = ProxyAuth::offered(&quoted);
    compare!(o.len(), 1);
    compare!(realm, "corp, basic");
    let mut two = Headers::default();
    two.add("Proxy-Authenticate", "Negotiate, NTLM");
    compare!(ProxyAuth::offered(&two).0.len(), 2);
    let mut token = Headers::default();
    token.add("Proxy-Authenticate", "NTLM TlRMTVNTUAACAAAA==, Basic realm=\"r\"");
    let t = ProxyAuth::offered(&token).0;
    compare!(t.len(), 2);
    compare!(t[1], "Basic");
});

// ---- h1::Reader, over bytes in memory ----

struct Bytes {
    data: Vec<u8>,
    at: Arc<Mutex<usize>>,
    wrote: Option<Arc<Mutex<Vec<u8>>>>,
}

impl Bytes {
    fn new(d: &str) -> Bytes {
        Bytes { data: d.as_bytes().to_vec(), at: Default::default(), wrote: None }
    }
}

impl Stream for Bytes {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, Fail> {
        let mut at = self.at.lock().unwrap_or_else(|p| p.into_inner());
        let k = (self.data.len() - *at).min(buf.len());
        buf[..k].copy_from_slice(&self.data[*at..*at + k]);
        *at += k;
        Ok(k)
    }
    /// Written after the peer closed (everything read): the write fails.
    fn write(&mut self, d: &[u8]) -> Result<(), Fail> {
        let at = *self.at.lock().unwrap_or_else(|p| p.into_inner());
        match &self.wrote {
            Some(_) if at >= self.data.len() && at > 0 => Err((Error::Io, "closed".into())),
            Some(w) => {
                w.lock().unwrap_or_else(|p| p.into_inner()).extend_from_slice(d);
                Ok(())
            }
            None => Ok(()),
        }
    }
    fn close(&mut self) {}
    fn closer(&self) -> Abort {
        Arc::new(|| {})
    }
    fn try_clone(&self) -> Option<Box<dyn Stream>> {
        None
    }
}

/// What a body() hands on: the bytes, and the total it was told.
#[derive(Default)]
struct Collect {
    out: Response,
    body: Vec<u8>,
    total: i64,
}

impl Transfer for Collect {
    fn out(&mut self) -> &mut Response {
        &mut self.out
    }
    fn length(&self) -> i64 {
        0
    }
    fn pull(&mut self, _: &mut [u8]) -> usize {
        0
    }
    fn push(&mut self, data: &[u8]) -> bool {
        self.body.extend_from_slice(data);
        true
    }
    fn sent(&mut self, _: i64, _: i64) {}
    fn received(&mut self, _: i64, total: i64) {
        self.total = total;
    }
    fn cancelled(&mut self) -> bool {
        false
    }
    fn answering(&mut self) {}
    fn abortable(&mut self, _: Option<Abort>) {}
    fn rewind(&mut self) -> bool {
        false
    }
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

rdil_test!(H1Reader, folded_line_keeps_other_headers_of_its_name, {
    let mut s = Bytes::new("HTTP/1.1 200 OK\r\nSet-Cookie: a=1\r\nSet-Cookie: b=2\r\n  ; Path=/\r\nContent-Length: 0\r\n\r\n");
    let mut r = Reader::new(&mut s);
    let head = r.head();
    verify!(head.is_ok());
    let (_, _, h) = head.unwrap_or_default();
    let cookies: Vec<String> = h.iter().filter(|e| e.name == "Set-Cookie").map(|e| e.value.clone()).collect();
    compare!(cookies.len(), 2);
    compare!(cookies[0], "a=1");
    compare!(cookies[1], "b=2 ; Path=/");
});

rdil_test!(H1Reader, chunk_size_that_is_not_a_number_fails, {
    let mut s = Bytes::new("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5;ext=1\r\nhello\r\nzz\r\nmore\r\n0\r\n\r\n");
    let mut r = Reader::new(&mut s);
    let (status, _, h) = r.head().unwrap_or_default();
    let mut c = Collect::default();
    verify!(r.body("GET", status, &h, Some(&mut c)).is_err()); // not the end of the body
    compare!(text(&c.body), "hello");
    let mut ok = Bytes::new("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\nA\r\n, chunk!!!\r\n0\r\n\r\n");
    let mut r2 = Reader::new(&mut ok);
    let (status, _, h) = r2.head().unwrap_or_default();
    let mut c2 = Collect::default();
    verify!(r2.body("GET", status, &h, Some(&mut c2)).is_ok());
    compare!(text(&c2.body), "hello, chunk!!!");
});

rdil_test!(H1Reader, a_content_length_that_is_not_a_number_reads_to_the_end, {
    let mut s = Bytes::new("HTTP/1.1 200 OK\r\nContent-Length: abc\r\n\r\nall of it");
    let mut r = Reader::new(&mut s);
    let (status, _, h) = r.head().unwrap_or_default();
    let mut c = Collect::default();
    verify!(r.body("GET", status, &h, Some(&mut c)).is_ok());
    compare!(text(&c.body), "all of it");
    compare!(c.total, -1);
    let mut big = Bytes::new("HTTP/1.1 200 OK\r\nContent-Length: 99999999999999999999999\r\n\r\nxy");
    let mut r2 = Reader::new(&mut big);
    let (status, _, h) = r2.head().unwrap_or_default();
    let mut c2 = Collect::default();
    verify!(r2.body("GET", status, &h, Some(&mut c2)).is_ok());
    compare!(text(&c2.body), "xy");
    compare!(c2.total, -1);
});

rdil_test!(H1Reader, an_endless_head_or_endless_continues_fail, {
    let mut endless = String::from("HTTP/1.1 200 OK\r\n");
    for i in 0..20000 {
        endless += &format!("X-Pad-{i}: {}\r\n", "x".repeat(20)); // ~600 KB
    }
    endless += "\r\n";
    let mut s = Bytes::new(&endless);
    let at = s.at.clone();
    let len = s.data.len();
    {
        let mut r = Reader::new(&mut s);
        let e = r.head();
        verify!(e.is_err());
        compare!(e.err().map(|f| f.0), Some(Error::Io));
    }
    verify2!(*at.lock().unwrap_or_else(|p| p.into_inner()) < len, "it stopped before reading all of it");
    let mut continues = "HTTP/1.1 100 Continue\r\n\r\n".repeat(100);
    continues += "HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n";
    let mut c = Bytes::new(&continues);
    let e = Reader::new(&mut c).head();
    compare!(e.err().map(|f| f.0), Some(Error::Io));
    // What real servers send still reads: a few interim answers, a big head.
    let mut fine = String::from("HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 103 Early Hints\r\nLink: </a.css>\r\n\r\nHTTP/1.1 200 OK\r\n");
    for i in 0..2000 {
        fine += &format!("X-Pad-{i}: {}\r\n", "x".repeat(20)); // ~60 KB
    }
    fine += "\r\n";
    let mut f = Bytes::new(&fine);
    let got = Reader::new(&mut f).head();
    verify!(got.is_ok());
    let (status, _, h) = got.unwrap_or_default();
    compare!(status, 200);
    compare!(h.len(), 2000);
});

/// One scripted answer per connection; what was written, kept.
struct Scripted {
    answers: Vec<String>,
    wrote: Arc<Mutex<Vec<u8>>>,
    connects: usize,
}

impl Connector for Scripted {
    fn connect(&mut self, _: &str, _: i32, _: i32, _: i32) -> Result<Box<dyn Stream>, Fail> {
        let Some(a) = self.answers.get(self.connects) else { return Err((Error::Connect, "no more connections".into())) };
        self.connects += 1;
        let mut b = Bytes::new(a);
        b.wrote = Some(self.wrote.clone());
        Ok(Box::new(b))
    }
    fn secure(&mut self, plain: Box<dyn Stream>, _: &str, _: i32, _: &Tls, _: i32, _: &mut Response) -> Result<Box<dyn Stream>, Fail> {
        Ok(plain)
    }
}

rdil_test!(H1Tunnel, a_close_framed_407_answers_on_a_new_connection, {
    let mut c = Scripted {
        answers: vec!["HTTP/1.1 407 Proxy Authentication Required\r\nProxy-Authenticate: Basic realm=\"r\"\r\n\r\nno length, to the end".into(), "HTTP/1.1 200 Connection established\r\n\r\n".into()],
        wrote: Default::default(),
        connects: 0,
    };
    let p = Proxy { host: "proxy".into(), port: 3128 };
    let mut out = Response::new();
    let s = h1::open("origin", 443, false, &Tls::default(), &p, "alice", "s3cret", 1000, 1000, &mut c, &mut out, None);
    verify2!(s.is_ok(), s.err().map(|e| e.1).unwrap_or_default());
    compare!(c.connects, 2);
    let wrote = text(&c.wrote.lock().unwrap_or_else(|p| p.into_inner()));
    verify!(wrote.contains(&format!("Proxy-Authorization: Basic {}", base64_encode(b"alice:s3cret"))));
});

// ---- through the proxies ----

rdil_test!(Proxy, no_auth_needed, {
    let r = send(&via(NONE, &origin("/echo", false)));
    compare!(r.status, 200);
    verify!(body(&r).contains("GET /echo HTTP/1.1"));
});

rdil_test!(Proxy, basic, {
    let r = send(&via(BASIC, &origin("/echo", false)));
    compare!(r.status, 200);
    verify2!(body(&r).contains("GET /echo"), body(&r));
    // The origin behind the proxy never sees the proxy's credentials.
    verify!(!body(&r).contains("Proxy-Authorization"));
});

rdil_test!(Proxy, basic_wrong_password_is_the_answer, {
    let mut cx = cx();
    let heard: Rc<RefCell<Vec<ProxyChallenge>>> = Rc::default();
    let h = heard.clone();
    on_proxy_auth_required(&mut cx, move |_, c| h.borrow_mut().push(c.clone()));
    let r = send(&via_as(BASIC, &origin("/echo", false), "alice", "wrong"));
    compare!(r.status, 407);
    verify!(r.error == Error::None);
    rdil_net::pump(&mut cx);
    rdil_core::frame::run_frame_tasks(&mut cx);
    let heard = heard.borrow();
    compare!(heard.len(), 1);
    verify!(heard[0].refused);
    compare!(heard[0].proxy, proxy(BASIC));
    compare!(heard[0].realm, "dil-test");
    verify!(heard[0].schemes.first().is_some_and(|s| s == "Basic"));
});

rdil_test!(Proxy, digest, {
    let r = send(&via(DIGEST, &origin("/echo", false)));
    compare!(r.status, 200);
    verify!(proxy_log().contains(&format!("{DIGEST} GET {} digest ok", origin("/echo", false))));
});

rdil_test!(Proxy, ntlm, {
    let r = send(&via_as(NTLM, &origin("/echo", false), "DOM\\alice", "s3cret"));
    compare!(r.status, 200);
    verify2!(proxy_log().contains("ntlm type3 proof ok"), proxy_log());
});

rdil_test!(Proxy, ntlm_wrong_password, {
    let r = send(&via_as(NTLM, &origin("/echo", false), "DOM\\alice", "nope"));
    compare!(r.status, 407);
    verify!(proxy_log().contains("ntlm type3 proof wrong"));
});

rdil_test!(Proxy, negotiate, {
    let r = send(&via_as(NEGOTIATE, &origin("/echo", false), "DOM\\alice", "s3cret"));
    compare!(r.status, 200);
    verify!(proxy_log().contains("negotiate type3 proof ok"));
});

rdil_test!(Proxy, post_body_sent_again_after_407, {
    let mut r = via_as(NTLM, &origin("/echo", false), "DOM\\alice", "s3cret").content("the body, twice if need be", "text/plain");
    r.method = Method::Post;
    let out = send(&r);
    compare!(out.status, 200);
    verify2!(body(&out).contains("the body, twice if need be"), body(&out));
});

rdil_test!(Proxy, tunnel, {
    let before = SECURED.load(Ordering::SeqCst);
    let r = send(&via_as(NTLM, &origin("/echo", true), "DOM\\alice", "s3cret"));
    compare!(r.status, 200);
    compare!(SECURED.load(Ordering::SeqCst), before + 1); // TLS was asked for, inside the tunnel
    verify2!(body(&r).contains("GET /echo HTTP/1.1"), body(&r)); // origin form inside
    verify!(proxy_log().contains(&format!("CONNECT 127.0.0.1:{ORIGIN} ntlm type3 proof ok")));
});

rdil_test!(Proxy, tunnel_basic_and_digest, {
    compare!(send(&via(BASIC, &origin("/echo", true))).status, 200);
    compare!(send(&via(DIGEST, &origin("/echo", true))).status, 200);
    compare!(send(&via_as(BASIC, &origin("/echo", true), "alice", "wrong")).status, 407);
});

rdil_test!(Proxy, bodies_however_framed, {
    compare!(body(&send(&via(NONE, &origin("/chunked", false)))), "hello, chunk");
    compare!(body(&send(&via(NONE, &origin("/chunked", true)))), "hello, chunk");
    compare!(body(&send(&via(NONE, &origin("/close", true)))), "until the end");
    compare!(send(&via(NONE, &origin("/big/100000", true))).body.len(), 100000);
    // A body of no known length goes out chunked.
    let mut up = via(NONE, &origin("/echo", true));
    up.method = Method::Post;
    let left = Arc::new(Mutex::new(b"streamed without a length".to_vec()));
    up.body_source = Some(rdil_net::body_source(move |buf| {
        let mut l = left.lock().unwrap_or_else(|p| p.into_inner());
        let n = l.len().min(buf.len());
        buf[..n].copy_from_slice(&l[..n]);
        l.drain(..n);
        n
    }));
    up.body_length = -1;
    let out = send(&up);
    verify2!(body(&out).contains("streamed without a length"), body(&out));
    verify!(body(&out).contains("Transfer-Encoding: chunked"));
});

rdil_test!(Proxy, credentials_in_the_proxy_string, {
    let mut r = Request::new(Method::Get, &origin("/echo", false));
    r.proxy = format!("http://alice:s3cret@127.0.0.1:{BASIC}");
    r.tls.allow_cleartext = true;
    compare!(send(&r).status, 200);
    let mut esc = Request::new(Method::Get, &origin("/echo", false));
    esc.proxy = format!("http://DOM%5Calice:s3cret@127.0.0.1:{NTLM}");
    esc.tls.allow_cleartext = true;
    compare!(send(&esc).status, 200);
});

rdil_test!(Proxy, credential_store, {
    clear_proxy_credentials();
    let mut r = Request::new(Method::Get, &origin("/echo", false));
    r.proxy = proxy(DIGEST);
    r.tls.allow_cleartext = true;
    compare!(send(&r).status, 407); // nobody said who to be
    set_proxy_credentials(&proxy(DIGEST), "alice", "s3cret");
    compare!(send(&r).status, 200);
    clear_proxy_credentials();
    set_proxy_credentials("", "alice", "s3cret"); // any proxy
    r.proxy = format!("http://127.0.0.1:{BASIC}/");
    compare!(send(&r).status, 200);
    clear_proxy_credentials();
});

rdil_test!(Proxy, cancel_reaches_a_blocked_read, {
    let mut cx = cx();
    let r = via(NONE, &origin("/big/50000000", true));
    let h = rdil_net::send(&mut cx, r, |_, _| {});
    std::thread::sleep(std::time::Duration::from_millis(50));
    h.cancel();
    for _ in 0..500 {
        if h.finished() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    verify!(h.finished());
    rdil_net::pump(&mut cx);
    compare!(h.response().error, Error::Cancelled);
});

rdil_test_main!();
