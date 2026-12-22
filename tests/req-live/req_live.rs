//! DIL's tests/net-req/req_live_dtest.cpp: req_live.req against httpbin.org over the
//! platform's backend (WinHTTP here) -- basic and bearer auth on the wire, a cookie jar that
//! survives two requests, TLS and a pin that does not match, a proxy that is not there, a
//! multipart upload a real server parses, a file result written from a real answer.
//!
//! Needs the internet. ReqLive::probe runs first (registration order) and, when the network
//! cannot be reached, every later test skips rather than fails.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-req-live/req_live

use rdil_net::req::{self as rq, Failure, Outcome};
use rdil_test::{expect2, rdil_test, rdil_test_main, skip};
use rdil_test_req_live::req;
use rdil_ui::Cx;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

static REACHABLE: AtomicBool = AtomicBool::new(true);

fn check(ok: bool, what: &str) {
    expect2!(ok, what);
}

fn say(what: &str, o: &Outcome) {
    println!("  {what:<22} {}", o.summary());
}

fn work_dir() -> String {
    let d = std::env::temp_dir().join("rdil-req-live-dtest");
    let _ = std::fs::create_dir_all(&d);
    d.to_string_lossy().replace('\\', "/")
}

fn cx() -> Cx {
    let mut cx = Cx::new();
    use rdil_core::PostHost;
    cx.posted().set_wake(|| {});
    let cache = format!("{}/cache", work_dir());
    let _ = std::fs::create_dir_all(&cache);
    rdil_ui::screen::platform::set_cache_dir(&mut cx, &cache);
    rdil_test_req_live::dil_init_modules(&mut cx);
    cx
}

/// One request, run the way a screen runs it: started here, delivered on a frame.
macro_rules! run {
    ($cx:expr, $r:expr, $T:ty) => {
        run!($cx, $r, $T, None)
    };
    ($cx:expr, $r:expr, $T:ty, $progress:expr) => {{
        let out: Rc<RefCell<Option<$T>>> = Rc::default();
        let o2 = out.clone();
        $r.send($cx, move |_, res| *o2.borrow_mut() = Some(res.clone()), $progress);
        let t0 = Instant::now();
        while out.borrow().is_none() && t0.elapsed() < Duration::from_secs(120) {
            rdil_net::pump($cx);
            std::thread::sleep(Duration::from_millis(2));
        }
        check(out.borrow().is_some(), "a request never came back at all");
        let got = out.borrow_mut().take().unwrap_or_default();
        got
    }};
}

fn reachable() -> bool {
    REACHABLE.load(Ordering::SeqCst)
}

rdil_test!(ReqLive, probe, {
    let _cx = cx();
    let mut probe = req::BasicAuth::new();
    probe.set_Accept("application/json");
    let res = probe.send_blocking();
    if !res.success && matches!(res.failure, Failure::Resolve | Failure::Offline | Failure::Connect) {
        REACHABLE.store(false, Ordering::SeqCst);
        skip!(format!("the network could not be reached: {}", res.summary()));
    }
});

rdil_test!(ReqLive, auth, {
    if !reachable() {
        skip!("the network is not reachable (see ReqLive::probe)");
    }
    let mut cx = cx();
    let cx = &mut cx;
    let res = run!(cx, req::BasicAuth::new(), req::BasicAuthResult);
    say("basic, right", &res);
    check(res.success, "basic auth was accepted");
    check(res.text.contains("\"authenticated\": true"), "...and the server says so");
    check(res.text.contains("\"user\": \"dil\""), "...naming the user the .req declared");
    let res = run!(cx, req::BasicWrong::new(), req::BasicWrongResult);
    say("basic, wrong", &res);
    check(!res.success, "the wrong password was refused");
    check(res.failure == Failure::HttpStatus, "...as an http status");
    check(res.status == 401, "...401");
    let res = run!(cx, req::BearerAuth::new(), req::BearerAuthResult);
    say("bearer", &res);
    check(res.success, "bearer auth was accepted");
    check(res.text.contains("\"token\": \"a-declared-token\""), "...and the token the .req interpolated came back");
});

rdil_test!(ReqLive, cookies, {
    if !reachable() {
        skip!("the network is not reachable (see ReqLive::probe)");
    }
    let mut cx = cx();
    let cx = &mut cx;
    rdil_net::cookies::enable(cx, false);
    let res = run!(cx, req::SetCookie::new(), req::SetCookieResult);
    say("cookies/set", &res);
    check(res.success, "the server was asked to set a cookie");
    let res = run!(cx, req::GetCookies::new(), req::GetCookiesResult);
    say("cookies", &res);
    check(res.success, "the second request went out");
    check(res.text.contains("\"dilreq\": \"kept\""), "...carrying the cookie the first one was given");
});

rdil_test!(ReqLive, tls_and_proxy, {
    if !reachable() {
        skip!("the network is not reachable (see ReqLive::probe)");
    }
    let mut cx = cx();
    let cx = &mut cx;
    let res = run!(cx, req::BadPin::new(), req::BadPinResult);
    say("a wrong pin", &res);
    check(!res.success, "a pin that is not the server's refuses the connection");
    check(res.failure == Failure::Tls, "...as a TLS failure");
    let res = run!(cx, req::DeadProxy::new(), req::DeadProxyResult);
    say("a dead proxy", &res);
    check(!res.success, "a proxy that is not listening stops the request");
    check(matches!(res.failure, Failure::Connect | Failure::Timeout | Failure::Io), "...at the connection, which is where a proxy is");
});

rdil_test!(ReqLive, bodies, {
    if !reachable() {
        skip!("the network is not reachable (see ReqLive::probe)");
    }
    let mut cx = cx();
    let cx = &mut cx;
    let res = run!(cx, req::PostForm::new(), req::PostFormResult);
    say("form", &res);
    check(res.success, "the form body was accepted");
    check(res.text.contains("\"name\": \"ann\""), "...and httpbin read it as a form");
    check(res.text.contains("\"age\": \"7\""), "...with the int as text, which is what a form is");
    let res = run!(cx, req::PostJson::new(), req::PostJsonResult);
    say("json", &res);
    check(res.success, "the json body was accepted");
    check(res.text.contains("\"name\": \"ann\""), "...and httpbin parsed it as json");
    check(res.text.contains("\"age\": 7"), "...with the int as a number");
    check(res.text.contains("\"ok\": true"), "...and the bool as a bool");
    let mut raw = req::PostRaw::new();
    raw.set_Note("hello");
    let res = run!(cx, raw, req::PostRawResult);
    say("raw", &res);
    check(res.success, "the raw body was accepted");
    check(res.text.contains("\"data\": \"note=hello\""), "...and arrived interpolated, as bytes rather than a form");
    let path = format!("{}/body.txt", work_dir());
    let _ = std::fs::write(&path, "a file as the whole body");
    let mut fb = req::PostFileBody::new();
    fb.set_Path(path);
    let res = run!(cx, fb, req::PostFileBodyResult);
    say("file body", &res);
    check(res.success, "the file body was accepted");
    check(res.text.contains("a file as the whole body"), "...and the file's bytes arrived");
    let photo = format!("{}/photo.png", work_dir());
    let _ = std::fs::write(&photo, b"\x89PNG\r\n\x1a\nnot really");
    let mut mp = req::PostMultipart::new();
    mp.set_photo(photo);
    let res = run!(cx, mp, req::PostMultipartResult);
    say("multipart", &res);
    check(res.success, "the multipart body was accepted");
    check(res.text.contains("\"note\": \"from DIL\""), "...with the form part in `form`");
    check(res.text.contains("\"photo\":"), "...and the file part in `files`");
});

rdil_test!(ReqLive, file_result, {
    if !reachable() {
        skip!("the network is not reachable (see ReqLive::probe)");
    }
    let mut cx = cx();
    let cx = &mut cx;
    rq::set_platform_dirs(cx);
    check(!rq::dirs().cache.is_empty(), "the platform named a cache directory");
    println!("  {:<22} {}", "{cache}", rq::dirs().cache);
    let res = run!(cx, req::GetImage::new(), req::GetImageResult);
    say("image/png", &res);
    check(res.success, "the image was fetched");
    check(res.filename == "httpbin-getimage.png", "...under the name the template made");
    let bytes = std::fs::read(&res.path).unwrap_or_default();
    check(!bytes.is_empty(), "...and there are bytes on disk");
    check(res.body.is_empty(), "...with nothing held in memory");
    check(bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "...and they are a PNG");
    let _ = std::fs::remove_file(&res.path);
    // ...and a bigger one, watched the way a screen watches it (DIL's progress_into(): the
    // Request element's polled facts here).
    let (writes, received) = (Arc::new(AtomicI64::new(0)), Arc::new(AtomicI64::new(0)));
    let (w2, r2) = (writes.clone(), received.clone());
    let watch = rdil_net::progress_handler(move |_, p| {
        w2.fetch_add(1, Ordering::SeqCst);
        r2.store(p.received, Ordering::SeqCst);
    });
    let res = run!(cx, req::GetBig::new(), req::GetBigResult, Some(watch));
    say("bytes/102400", &res);
    check(res.success, "the big answer was written");
    check(std::fs::metadata(&res.path).map_or(-1, |m| m.len() as i64) == 102400, "...whole");
    check(writes.load(Ordering::SeqCst) > 0, "the progress handler ran");
    check(received.load(Ordering::SeqCst) > 0, "...and the byte count with it");
    let _ = std::fs::remove_file(&res.path);
});

rdil_test_main!();
