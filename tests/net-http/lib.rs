//! What DIL's tests/net-http suites share: the Python servers they talk to (copied into
//! servers/, D74), started for a suite and stopped after it, and a frame loop.

/// ws_element.dil, as rdilc compiled it (the WebSocket { } suite's screen).
#[allow(warnings, clippy::all)]
pub mod screens {
    include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));
}

use rdil_core::PostHost;
use rdil_ui::Cx;
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

static RUNNING: Mutex<Vec<Child>> = Mutex::new(Vec::new());

/// Where the suites write their logs (target/net-http-work).
pub fn work_dir() -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/net-http-work");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn server_script(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("servers").join(name)
}

/// Starts `python <script> <args>` and waits for each of `ports` to take connections.
pub fn start_server(script: &str, args: &[String], ports: &[u16]) {
    let python = std::env::var("PYTHON").unwrap_or_else(|_| if cfg!(windows) { "python" } else { "python3" }.to_string());
    match Command::new(python).arg(server_script(script)).args(args).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
        Ok(c) => RUNNING.lock().unwrap_or_else(|p| p.into_inner()).push(c),
        Err(e) => eprintln!("could not start {script}: {e}"),
    }
    for &port in ports {
        for _ in 0..100 {
            if TcpStream::connect(("127.0.0.1", port)).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// Stops every server this process started.
pub fn stop_servers() {
    for mut c in RUNNING.lock().unwrap_or_else(|p| p.into_inner()).drain(..) {
        let _ = c.kill();
        let _ = c.wait();
    }
}

/// A context whose posted tasks run when the test turns the loop.
pub fn cx() -> Cx {
    let mut cx = Cx::new();
    cx.posted().set_wake(|| {});
    cx
}

/// Turns the frame loop until `done` says so or `ms` pass.
pub fn until(cx: &mut Cx, ms: u64, mut done: impl FnMut(&mut Cx) -> bool) -> bool {
    let start = std::time::Instant::now();
    while start.elapsed() < Duration::from_millis(ms) {
        rdil_net::pump(cx);
        rdil_core::frame::run_frame_tasks(cx);
        if done(cx) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    rdil_net::pump(cx);
    done(cx)
}

/// A server's log, its line ends as C's text mode reads them ("\r\n" -> "\n").
pub fn read_log(name: &str) -> String {
    std::fs::read_to_string(work_dir().join(name)).unwrap_or_default().replace("\r\n", "\n")
}

/// DIL's tests/net-http/net2_harness.h: a backend whose server each test writes.
/// `fake2::on("/path", fn)` installs a route that fills in the Response for a request (a
/// path ending in '*' is a prefix); the backend streams its body through the Transfer the
/// core handed it, exactly as a real backend would. Every request that reached it is kept.
pub mod fake2 {
    use rdil_net::backend::{Backend, Transfer};
    use rdil_net::status::Reachability;
    use rdil_net::{Method, Request, Response, Url};
    use rdil_ui::Cx;
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex, MutexGuard};

    pub type Route = Arc<dyn Fn(&Request, &mut Response) + Send + Sync>;

    #[derive(Default)]
    struct Server {
        routes: BTreeMap<String, Route>,
        seen: Vec<Request>,
        bodies: Vec<Vec<u8>>,
    }

    static SERVER: Mutex<Option<Server>> = Mutex::new(None);

    fn server() -> MutexGuard<'static, Option<Server>> {
        SERVER.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn with<T>(f: impl FnOnce(&mut Server) -> T) -> T {
        f(server().get_or_insert_with(Server::default))
    }

    /// Installs this backend, and forgets the routes and what was seen.
    pub fn reset() {
        rdil_net::backend::set(Some(BACKEND));
        with(|s| *s = Server::default());
    }

    pub fn on(path: &str, r: impl Fn(&Request, &mut Response) + Send + Sync + 'static) {
        with(|s| s.routes.insert(path.to_string(), Arc::new(r)));
    }

    pub fn hits() -> usize {
        with(|s| s.seen.len())
    }

    pub fn last() -> Request {
        with(|s| s.seen.last().cloned().unwrap_or_default())
    }

    pub fn last_body() -> Vec<u8> {
        with(|s| s.bodies.last().cloned().unwrap_or_default())
    }

    /// A synchronous request, then a turn of the frame's tasks, so what runs there (a
    /// jar's flush, a cache's bookkeeping) has run.
    pub fn fetch(cx: &mut Cx, r: &Request) -> Response {
        let out = rdil_net::send_blocking(r, Default::default());
        rdil_net::pump(cx);
        rdil_core::frame::run_frame_tasks(cx);
        out
    }

    fn perform(r: &Request, t: &mut dyn Transfer) {
        let u = Url::parse(&r.url).unwrap_or_default();
        let mut body = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let n = t.pull(&mut buf);
            if n == 0 {
                break;
            }
            body.extend_from_slice(&buf[..n]);
        }
        if body.is_empty() {
            body = r.body.clone();
        }
        t.sent(body.len() as i64, body.len() as i64);
        let route = with(|s| {
            s.seen.push(r.clone());
            s.bodies.push(body.clone());
            s.routes.get(&u.path).cloned().or_else(|| s.routes.iter().find(|(k, _)| k.ends_with('*') && u.path.starts_with(&k[..k.len() - 1])).map(|(_, v)| v.clone()))
        });
        let mut answer = Response::new();
        match route {
            None => {
                answer.status = 404;
                answer.status_text = "Not Found".into();
            }
            Some(f) => f(r, &mut answer),
        }
        let out = t.out();
        if answer.error != rdil_net::Error::None {
            out.error = answer.error;
            out.message = answer.message;
            return;
        }
        out.status = answer.status;
        out.status_text = if answer.status_text.is_empty() { "OK".into() } else { answer.status_text };
        out.headers = answer.headers;
        if !out.headers.has("Content-Length") && r.method != Method::Head {
            out.headers.set("Content-Length", &answer.body.len().to_string());
        }
        t.answering();
        let total = answer.body.len() as i64;
        t.received(0, total);
        if r.method == Method::Head {
            return;
        }
        let mut at = 0;
        while at < answer.body.len() {
            if t.cancelled() {
                return;
            }
            let n = 1000.min(answer.body.len() - at);
            if !t.push(&answer.body[at..at + n]) {
                return;
            }
            at += n;
            t.received(at as i64, total);
        }
    }

    fn no_reach(_: &mut Reachability) -> bool {
        false
    }

    pub const BACKEND: Backend = Backend { perform, log_enabled: || false, log: |_| {}, reachability: no_reach, watch_reachability: |_| {}, unwatch_reachability: || {}, reachability_foreground: |_| {} };
}
