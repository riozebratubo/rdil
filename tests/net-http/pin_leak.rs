//! DIL's tests/net-http/pin_leak_dtest.cpp: Windows pinning, proved -- a
//! request to a server whose key does not match its pin is refused after the TLS handshake
//! and before a single byte of the request (its headers, an Authorization among them) is
//! written. servers/tls_log_server.py writes down what each connection was sent.
//!
//! The certificate is self-signed (made here with openssl, as DIL's runner makes it), so
//! verification is off and the pin is the only check; the right pin is learnt the way an
//! app learns it, report_peer_pin on a first request.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-net-http/pin_leak

use rdil_test::{rdil_suite_hooks, rdil_test_main};

#[cfg(windows)]
mod suite {
    use rdil_net::{Error, Method, Request, Response};
    use rdil_test::{compare, rdil_test, verify, verify2};
    use rdil_test_net_http::read_log;

    pub const PORT: u16 = 18443;

    fn server_log() -> String {
        // The server writes when the client goes: wait until the log has stopped changing.
        let mut last = read_log("tls.log");
        for i in 0..20 {
            std::thread::sleep(std::time::Duration::from_millis(300));
            let now = read_log("tls.log");
            if now == last && i >= 1 {
                return now;
            }
            last = now;
        }
        last
    }

    fn lines(s: &str) -> usize {
        s.matches('\n').count()
    }

    fn probe() -> Request {
        let mut r = Request::new(Method::Post, &format!("https://127.0.0.1:{PORT}/secret"));
        r.tls.verify = false;
        r.headers.set("Authorization", "Bearer do-not-leak-me");
        r.content("{\"card\": \"4111\"}", "application/json")
    }

    fn send(r: &Request) -> Response {
        rdil_net::send_blocking(r, Default::default())
    }

    rdil_test!(PinLeak, wrong_pin_sends_nothing, {
        // Learn the server's pin, as an app would the first time.
        let mut first = probe();
        first.tls.report_peer_pin = true;
        let learnt = send(&first);
        verify2!(learnt.ok(), learnt.summary());
        verify!(learnt.peer_pin.starts_with("sha256/"));
        let before = lines(&server_log());

        // A pin that does not match: refused, and the server was sent nothing.
        let wrong = probe().pin("sha256/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=");
        let refused = send(&wrong);
        compare!(refused.error, Error::Tls);
        let log = server_log();
        verify2!(lines(&log) == before + 1, log.clone());
        let last = &log[log.rfind("conn ").unwrap_or(0)..];
        verify2!(last.contains(" bytes 0 "), format!("the server was sent something: {last}"));
        verify!(log.find("do-not-leak-me").is_none_or(|at| at < log.rfind("conn ").unwrap_or(0)));

        // The right pin: through, and the server sees the request.
        let right = probe().pin(&learnt.peer_pin);
        let ok = send(&right);
        verify2!(ok.ok(), ok.summary());
        compare!(String::from_utf8_lossy(&ok.body), "pinned ok");
    });
}

/// A self-signed certificate for 127.0.0.1 (openssl, Git's when none is on PATH), then
/// the server.
#[cfg(windows)]
fn init_suite() {
    use rdil_test_net_http::{start_server, work_dir};
    let dir = work_dir().join("net2-pin");
    let _ = std::fs::create_dir_all(&dir);
    let (cert, key) = (dir.join("cert.pem"), dir.join("key.pem"));
    if !cert.exists() {
        let git = std::path::Path::new("C:/Program Files/Git/mingw64/bin/openssl.exe");
        let openssl = if std::process::Command::new("openssl").arg("version").output().is_ok() { std::path::PathBuf::from("openssl") } else { git.to_path_buf() };
        let made = std::process::Command::new(openssl)
            .args(["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout"])
            .arg(&key)
            .arg("-out")
            .arg(&cert)
            .args(["-days", "30", "-subj", "/CN=127.0.0.1", "-addext", "subjectAltName=IP:127.0.0.1"])
            .output();
        if made.is_err() || !cert.exists() {
            eprintln!("openssl did not make a certificate");
        }
    }
    let log = work_dir().join("tls.log");
    let _ = std::fs::remove_file(&log);
    let s = |p: &std::path::Path| p.to_string_lossy().into_owned();
    start_server("tls_log_server.py", &["--port".into(), suite::PORT.to_string(), "--cert".into(), s(&cert), "--key".into(), s(&key), "--log".into(), s(&log), "--seconds".into(), "120".into()], &[suite::PORT]);
}

#[cfg(not(windows))]
fn init_suite() {}

rdil_suite_hooks!(PinLeak, Some(init_suite), Some(rdil_test_net_http::stop_servers), None, None);

rdil_test_main!();
