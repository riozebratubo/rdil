// rdil-net on the phone (R14a): the Android backend
// (HttpURLConnection through JNI), its pins and verification-off (the dex, java/dil),
// reachability, and -- through `adb reverse` to the PC's Python servers in
// tests/net-http/servers -- a WebSocket and a proxy answered over java.net.Socket (h1).
//
// httpbin.org needs the internet; the reversed ports need, on the PC:
//   python tests/net-http/servers/ws_server.py --port 18190 --seconds 300
//   python tests/net-http/servers/proxy_server.py --origin 18180 --proxy ntlm:18183 --seconds 300
//   adb reverse tcp:18190 tcp:18190; adb reverse tcp:18180 tcp:18180; adb reverse tcp:18183 tcp:18183
// A test whose server is not there skips.

use rdil_net::{ws, Error, Method, Request};
use rdil_test::{compare, rdil_test, skip, verify, verify2};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

fn send(r: &Request) -> rdil_net::Response {
    rdil_net::send_blocking(r, Default::default())
}

fn body(r: &rdil_net::Response) -> String {
    String::from_utf8_lossy(&r.body).into_owned()
}

fn reachable(r: &rdil_net::Response) -> bool {
    !matches!(r.error, Error::Resolve | Error::Offline | Error::Connect)
}

rdil_test!(NetPhone, get_over_httpurlconnection, {
    let r = send(&Request::new(Method::Get, "https://httpbin.org/get?from=rdil"));
    if !reachable(&r) {
        skip!(format!("the internet could not be reached: {}", r.summary()));
    }
    verify2!(r.ok(), r.summary());
    compare!(r.status, 200);
    verify!(body(&r).contains("\"from\": \"rdil\""));
    verify!(r.headers.has("Content-Type"));
});

rdil_test!(NetPhone, post_a_body, {
    let r = send(&Request::new(Method::Post, "https://httpbin.org/post").content("{\"a\": 1}", "application/json"));
    if !reachable(&r) {
        skip!("no internet");
    }
    verify2!(r.ok(), r.summary());
    verify!(body(&r).contains("\"a\": 1"));
});

rdil_test!(NetPhone, a_wrong_pin_is_refused_and_the_right_one_passes, {
    let mut learn = Request::new(Method::Get, "https://httpbin.org/get");
    learn.tls.report_peer_pin = true;
    let first = send(&learn);
    if !reachable(&first) {
        skip!("no internet");
    }
    verify2!(first.ok(), first.summary());
    verify2!(first.peer_pin.starts_with("sha256/"), first.peer_pin.clone());
    let wrong = send(&Request::new(Method::Post, "https://httpbin.org/post").content("x", "text/plain").pin("sha256/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="));
    compare!(wrong.error, Error::Tls); // with a body: refused in the handshake (dil.DilPinning)
    let right = send(&Request::new(Method::Get, "https://httpbin.org/get").pin(&first.peer_pin));
    verify2!(right.ok(), right.summary());
});

rdil_test!(NetPhone, a_redirect_is_followed_by_the_core, {
    let r = send(&Request::new(Method::Get, "https://httpbin.org/redirect/2"));
    if !reachable(&r) {
        skip!("no internet");
    }
    verify2!(r.ok(), r.summary());
    verify2!(r.url.ends_with("/get"), r.url.clone());
});

rdil_test!(NetPhone, reachability_says_something_true, {
    let s = rdil_net::status::status_now();
    verify2!(s.online, s.summary());
    verify!(s.transport != rdil_net::status::Transport::None);
});

rdil_test!(NetPhone, cancel_reaches_a_blocked_read, {
    let mut cx = rdil_ui::Cx::new();
    let h = rdil_net::send(&mut cx, Request::new(Method::Get, "https://httpbin.org/delay/8"), |_, _| {});
    std::thread::sleep(Duration::from_millis(500));
    h.cancel();
    let t0 = Instant::now();
    while !h.finished() && t0.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(10));
    }
    verify2!(h.finished(), "a cancel did not stop it within 5 s");
    rdil_net::pump(&mut cx);
    compare!(h.response().error, Error::Cancelled);
});

rdil_test!(NetPhone, websocket_over_java_sockets, {
    let mut cx = rdil_ui::Cx::new();
    let mut o = ws::Options::default();
    o.tls.allow_cleartext = true;
    let s = ws::Socket::open(&mut cx, "ws://127.0.0.1:18190/echo", o);
    let got: Rc<RefCell<Vec<String>>> = Rc::default();
    let (opened, failed) = (Rc::new(RefCell::new(false)), Rc::new(RefCell::new(String::new())));
    let (g, op, fl) = (got.clone(), opened.clone(), failed.clone());
    s.on_open(&mut cx, move |_, _| *op.borrow_mut() = true);
    s.on_message(&mut cx, move |_, m| g.borrow_mut().push(m.text()));
    s.on_error(&mut cx, move |_, _, m| *fl.borrow_mut() = m.to_string());
    let t0 = Instant::now();
    while !*opened.borrow() && failed.borrow().is_empty() && t0.elapsed() < Duration::from_secs(5) {
        rdil_net::pump(&mut cx);
        std::thread::sleep(Duration::from_millis(5));
    }
    if !*opened.borrow() {
        skip!(format!("no ws_server.py through adb reverse on 18190 ({})", failed.borrow()));
    }
    verify!(s.send_text("over java.net.Socket"));
    while got.borrow().is_empty() && t0.elapsed() < Duration::from_secs(8) {
        rdil_net::pump(&mut cx);
        std::thread::sleep(Duration::from_millis(5));
    }
    compare!(got.borrow().first().cloned().unwrap_or_default(), "over java.net.Socket");
    s.close(ws::NORMAL, "");
});

rdil_test!(NetPhone, an_ntlm_proxy_answered_over_java_sockets, {
    rdil_net::proxyauth::enable();
    let mut r = Request::new(Method::Get, "http://origin.test:18180/echo");
    r.proxy = "127.0.0.1:18183".into();
    r.proxy_user = "DOM\\alice".into();
    r.proxy_password = "s3cret".into();
    r.tls.allow_cleartext = true;
    r.read_timeout_ms = 5000;
    let out = send(&r);
    if out.error == Error::Connect {
        skip!("no proxy_server.py through adb reverse on 18183");
    }
    verify2!(out.status == 200, out.summary());
    verify2!(body(&out).contains("GET /echo"), body(&out));
});
