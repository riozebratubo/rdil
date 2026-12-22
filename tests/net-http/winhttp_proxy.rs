//! DIL's tests/net-http/winhttp_proxy_dtest.cpp (the Windows half): WinHTTP
//! answering servers/proxy_server.py's proxies once it is given credentials -- Basic,
//! Digest and NTLM (SSPI's, checked by the proxy's own NTLMv2 arithmetic) -- the 407
//! standing when it is not, the credential store, and a body sent again after the 407.
//! Plain http only, as DIL's; Negotiate is WinHTTP's own (SPNEGO), not here either.
//!
//! Ports 18280-18285 (each suite of this crate has its own: the runner runs them at once).
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-net-http/winhttp_proxy

use rdil_test::{rdil_suite_hooks, rdil_test_main};

#[cfg(windows)]
mod suite {
    use rdil_net::proxyauth::{clear_proxy_credentials, on_proxy_auth_required, set_proxy_credentials, ProxyChallenge};
    use rdil_net::{Method, Request, Response};
    use rdil_test::{compare, rdil_test, verify, verify2};
    use rdil_test_net_http::{cx, read_log};
    use std::cell::RefCell;
    use std::rc::Rc;

    pub const ORIGIN: u16 = 18280;
    const BASIC: u16 = 18281;
    const DIGEST: u16 = 18282;
    pub const NTLM: u16 = 18283;

    /// A name only the proxy knows (it maps *.test to this machine): WinHTTP bypasses a
    /// proxy for a loopback address, so 127.0.0.1 would never reach it.
    fn origin(path: &str) -> String {
        format!("http://origin.test:{ORIGIN}{path}")
    }

    fn via(port: u16, user: &str, pass: &str) -> Request {
        let mut r = Request::new(Method::Get, &origin("/echo"));
        r.proxy = format!("127.0.0.1:{port}");
        r.proxy_user = user.into();
        r.proxy_password = pass.into();
        r.tls.allow_cleartext = true;
        r.read_timeout_ms = 5000;
        r
    }

    fn send(r: &Request) -> Response {
        rdil_net::send_blocking(r, Default::default())
    }

    fn body(r: &Response) -> String {
        String::from_utf8_lossy(&r.body).into_owned()
    }

    fn proxy_log() -> String {
        read_log("winhttp-proxy.log")
    }

    rdil_test!(WinHttpProxy, basic, {
        let r = send(&via(BASIC, "alice", "s3cret"));
        compare!(r.status, 200);
        verify2!(body(&r).contains("GET /echo"), body(&r));
    });

    rdil_test!(WinHttpProxy, basic_wrong_is_the_answer, {
        let mut cx = cx();
        let heard: Rc<RefCell<Vec<ProxyChallenge>>> = Rc::default();
        let h = heard.clone();
        on_proxy_auth_required(&mut cx, move |_, c| h.borrow_mut().push(c.clone()));
        let r = send(&via(BASIC, "alice", "wrong"));
        compare!(r.status, 407);
        rdil_net::pump(&mut cx);
        rdil_core::frame::run_frame_tasks(&mut cx);
        compare!(heard.borrow().len(), 1);
        verify!(heard.borrow()[0].refused);
    });

    rdil_test!(WinHttpProxy, no_credentials_is_a_407, {
        compare!(send(&via(BASIC, "", "")).status, 407);
    });

    rdil_test!(WinHttpProxy, digest, {
        let r = send(&via(DIGEST, "alice", "s3cret"));
        compare!(r.status, 200);
        verify!(proxy_log().contains("digest ok"));
    });

    rdil_test!(WinHttpProxy, ntlm, {
        let r = send(&via(NTLM, "DOM\\alice", "s3cret"));
        compare!(r.status, 200);
        verify2!(proxy_log().contains("ntlm type3 proof ok"), proxy_log());
    });

    rdil_test!(WinHttpProxy, post_again_after_407, {
        let mut r = via(NTLM, "DOM\\alice", "s3cret").content("posted through NTLM", "text/plain");
        r.method = Method::Post;
        let out = send(&r);
        verify2!(out.status == 200, out.summary());
        verify2!(body(&out).contains("posted through NTLM"), body(&out));
    });

    rdil_test!(WinHttpProxy, store_and_proxy_string, {
        clear_proxy_credentials();
        set_proxy_credentials(&format!("127.0.0.1:{DIGEST}"), "alice", "s3cret");
        compare!(send(&via(DIGEST, "", "")).status, 200);
        clear_proxy_credentials();
        let mut s = Request::new(Method::Get, &origin("/echo"));
        s.proxy = format!("http://alice:s3cret@127.0.0.1:{BASIC}");
        s.tls.allow_cleartext = true;
        compare!(send(&s).status, 200);
    });
}

#[cfg(windows)]
fn init_suite() {
    use rdil_test_net_http::{start_server, work_dir};
    let log = work_dir().join("winhttp-proxy.log");
    let _ = std::fs::remove_file(&log);
    let mut args: Vec<String> = vec!["--origin".into(), suite::ORIGIN.to_string()];
    for p in ["basic:18281", "digest:18282", "ntlm:18283", "negotiate:18284", "none:18285"] {
        args.push("--proxy".into());
        args.push(p.into());
    }
    args.extend(["--log".into(), log.to_string_lossy().into_owned(), "--seconds".into(), "300".into()]);
    start_server("proxy_server.py", &args, &[suite::ORIGIN, suite::NTLM]);
}

#[cfg(not(windows))]
fn init_suite() {}

rdil_suite_hooks!(WinHttpProxy, Some(init_suite), Some(rdil_test_net_http::stop_servers), None, None);

rdil_test_main!();
