//! DIL's tests/net-core/net_unit_dtest.cpp: URLs, escaping, Headers, the request machinery,
//! base64, the pool, redirects, streaming, cancel, retry, Client, bodies, cookies and
//! reachability -- against the fake backend (rdil_net::fake), with no network in the room.
//!
//! Where DIL counted its own stubs of wake_host / add_frame_task_hook, this counts the
//! context's wakes: rdil-net hands everything back through the context's posted tasks.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-net-core/net_unit

use rdil_net::cookies;
use rdil_net::fake;
use rdil_net::status::{self, Reachability, Transport};
use rdil_net::*;
use rdil_test::{expect2, rdil_test, rdil_test_main};
use rdil_test_net_core::{cx, frame, run, run_for, url_for, work_file, HOST};
use rdil_ui::screen::app;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

fn check(cond: bool, what: &str) {
    expect2!(cond, what);
}

fn check_str(got: &str, want: &str, what: &str) {
    expect2!(got == want, format!("{what} -- got '{got}', want '{want}'"));
}

fn check_int(got: i64, want: i64, what: &str) {
    expect2!(got == want, format!("{what} -- got {got}, want {want}"));
}

fn text(r: &Response) -> String {
    r.text()
}

fn nothing() -> impl FnOnce(&mut rdil_ui::Cx, &Response) {
    |_, _| {}
}

//-----------------------------------------------------------------------------
// URLs
//-----------------------------------------------------------------------------

rdil_test!(Net, parse, {
    let u = Url::parse("https://example.com/a/b?x=1&y=2#frag");
    check(u.is_some(), "a full URL parses");
    let u = u.unwrap_or_default();
    check_str(&u.scheme, "https", "scheme");
    check_str(&u.host, "example.com", "host");
    check_int(u.port as i64, 0, "no explicit port");
    check_int(u.effective_port() as i64, 443, "https defaults to 443");
    check_str(&u.path, "/a/b", "path");
    check_str(&u.query, "x=1&y=2", "query without the ?");
    check_str(&u.fragment, "frag", "fragment without the #");
    check(u.secure(), "https is secure");

    let u = Url::parse("HTTP://Example.COM:8080").unwrap_or_default();
    check_str(&u.scheme, "http", "scheme lowered");
    check_str(&u.host, "example.com", "host lowered");
    check_int(u.port as i64, 8080, "explicit port");
    check_str(&u.path, "/", "an empty path becomes /");
    check(!u.secure(), "http is not secure");
    check_str(&u.origin(), "http://example.com:8080", "origin keeps a non-default port");

    let u = Url::parse("https://user:pa%20ss@host.tld/x").unwrap_or_default();
    check_str(&u.user, "user", "user");
    check_str(&u.password, "pa ss", "password is unescaped");
    check_str(&u.host, "host.tld", "host after userinfo");

    let u = Url::parse("https://[2001:db8::1]:8443/v").unwrap_or_default();
    check_str(&u.host, "[2001:db8::1]", "IPv6 keeps its brackets");
    check_int(u.port as i64, 8443, "IPv6 port is the one after the bracket");

    check(Url::parse("/just/a/path").is_none(), "a relative reference is not a URL");
    check(Url::parse("example.com/x").is_none(), "a bare host is not a URL");
    check(Url::parse("https://").is_none(), "a URL with no host is not a URL");
    check(Url::parse("https://host:99999/").is_none(), "a port over 65535 is refused");
    check(Url::parse("https://host:abc/").is_none(), "a non-numeric port is refused");

    let u = Url::parse("https://example.com:443/a?b=c#d").unwrap_or_default();
    check_str(&u.str(), "https://example.com/a?b=c#d", "str() drops the default port");
});

rdil_test!(Net, resolve, {
    let base = Url::parse("https://example.com/dir/page?q=1").unwrap_or_default();
    let r = |s: &str| Url::resolve(&base, s).map(|u| u.str()).unwrap_or_else(|| "(none)".to_string());
    check_str(&r("https://other.tld/x"), "https://other.tld/x", "absolute wins outright");
    check_str(&r("/root"), "https://example.com/root", "rooted path replaces the path and drops the query");
    check_str(&r("next"), "https://example.com/dir/next", "relative to the base's directory");
    check_str(&r("../up"), "https://example.com/up", ".. is flattened away");
    check_str(&r("./here/./there"), "https://example.com/dir/here/there", ". segments are dropped");
    check_str(&r("//cdn.tld/asset"), "https://cdn.tld/asset", "the scheme is inherited, nothing else is");
    check_str(&r("?q=2"), "https://example.com/dir/page?q=2", "the path stays, the query is replaced");
    check_str(&r("#top"), "https://example.com/dir/page?q=1#top", "the path and the query stay (RFC 3986 5.2.2)");
    let with_frag = Url::parse("https://example.com/dir/page?q=1#old").unwrap_or_default();
    check_str(&Url::resolve(&with_frag, "").map(|u| u.str()).unwrap_or_default(), "https://example.com/dir/page?q=1", "an empty reference drops the fragment");
    check_str(&Url::resolve(&with_frag, "#new").map(|u| u.str()).unwrap_or_default(), "https://example.com/dir/page?q=1#new", "the fragment is the reference's");
    check(Url::resolve(&base, "mailto:someone@example.com").is_none(), "a reference with another scheme is not resolved");
    check(Url::resolve(&base, "g:h").is_none(), "g:h is absolute (RFC 3986 5.4.1)");
    check_str(&r("/a/../b"), "https://example.com/b", "a rooted path is flattened too");
    check_str(&r(".."), "https://example.com/", "a last .. ends on its directory");
    check_str(&r("x/."), "https://example.com/dir/x/", "a last . ends on its directory");
});

rdil_test!(Net, escaping, {
    check_str(&percent_encode("a b&c=d"), "a%20b%26c%3Dd", "a space and the separators are escaped");
    check_str(&percent_encode("-_.~"), "-_.~", "the unreserved set is kept");
    check_str(&percent_encode_keep(b"/a/b", "-_.~/"), "/a/b", "keep can be widened");
    check_str(&percent_encode("\u{e9}"), "%C3%A9", "UTF-8 is escaped byte by byte");
    check_str(&percent_decode("a%20b%26c"), "a b&c", "escapes decode");
    check_str(&percent_decode("100%"), "100%", "a stray % is left alone");
    check_str(&percent_decode("%zz"), "%zz", "a bad escape is left alone");
    check_str(&percent_decode(&percent_encode("everything: /?#[]@!$&'()*+,;=")), "everything: /?#[]@!$&'()*+,;=", "encode then decode round trips");
    let f: Fields = vec![("q".into(), "a b".into()), ("n".into(), "1".into())];
    check_str(&query_string(&f), "q=a%20b&n=1", "a query is built and escaped");
    let mut u = Url::parse("https://h/x").unwrap_or_default();
    u.add_param("a", "1");
    u.add_param("b", "two words");
    check_str(&u.query, "a=1&b=two%20words", "add_param appends with &");
});

rdil_test!(Net, headers, {
    let mut h = Headers::default();
    h.set("Content-Type", "text/plain");
    h.add("Set-Cookie", "a=1");
    h.add("set-cookie", "b=2");
    check_int(h.len() as i64, 3, "three entries");
    check_str(&h.value("content-type"), "text/plain", "lookup ignores case");
    check_str(&h.value("CONTENT-TYPE"), "text/plain", "...either way");
    check(h.has("Set-Cookie"), "has() ignores case");
    check_int(h.all("set-cookie").len() as i64, 2, "all() finds both");
    check_str(&h.value_or("nothing", "fallback"), "fallback", "a missing header falls back");
    h.set("set-cookie", "c=3");
    check_int(h.all("Set-Cookie").len() as i64, 1, "set() replaces every one of that name");
    check_str(&h.value("Set-Cookie"), "c=3", "...with the new value");
    h.remove("Content-Type");
    check(!h.has("content-type"), "remove() ignores case");
    check_int(h.len() as i64, 1, "one entry left");
    check(Headers::same_name("ETag", "etag"), "same_name ignores case");
    check(!Headers::same_name("ETagg", "etag"), "same_name compares length");
});

rdil_test!(Net, request_shape, {
    let r = Request::new(Method::Post, "https://h/x").header("X-One", "1").content("body", "application/json");
    check_str(&r.headers.value("x-one"), "1", "header() sets");
    check_str(&r.headers.value("content-type"), "application/json", "content() sets the type");
    check(r.body == b"body", "content() sets the body");
    check_str(method_name(Method::Delete), "DELETE", "DELETE is spelled out");
    check_str(method_name(Method::Get), "GET", "GET");
    let mut ok = Response::new();
    ok.status = 204;
    check(ok.ok(), "204 is ok");
    ok.status = 404;
    check(!ok.ok(), "404 is not ok, but it is not an error either");
    check(!ok.failed(), "404 did not fail");
    check_str(&ok.summary(), "404 ", "summary with no reason phrase");
    ok.status_text = "Not Found".into();
    check_str(&ok.summary(), "404 Not Found", "summary with one");
    let bad = Response { error: Error::Timeout, message: "too slow".into(), ..Response::new() };
    check(bad.failed(), "an error failed");
    check(!bad.ok(), "an error is not ok");
    check_str(&bad.summary(), "timeout: too slow", "an error summarises as its name and message");
    check_str(error_name(Error::TooManyRedirects), "too many redirects", "error names read as English");
});

rdil_test!(Net, round_trip, {
    let (mut cx, wakes) = cx();
    let handled = Rc::new(Cell::new(0));
    let seen: Rc<RefCell<Response>> = Rc::default();
    let (hd, sn) = (handled.clone(), seen.clone());
    let h = get(&mut cx, "https://example.com/x", move |_, r| {
        hd.set(hd.get() + 1);
        *sn.borrow_mut() = r.clone();
    });
    check(h.valid(), "a request gives back a handle");
    for _ in 0..400 {
        if h.finished() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    check(h.finished(), "the request finished");
    check_int(handled.get(), 0, "the handler has NOT run yet -- that is pump()'s job");
    check(h.response().error == Error::Unsupported, "the response is readable before the handler runs");
    check(wakes.load(Ordering::SeqCst) > 0, "the worker woke the host");
    std::thread::sleep(Duration::from_millis(20));
    check_int(in_flight() as i64, 0, "nothing is in flight any more");
    pump(&mut cx);
    check_int(handled.get(), 1, "pump() ran the handler");
    check(seen.borrow().error == Error::Unsupported, "and gave it the response");
    check_str(&seen.borrow().url, "https://example.com/x", "the response says which URL it was");
    check(seen.borrow().elapsed_ms >= 0.0, "elapsed was measured");
    pump(&mut cx);
    check_int(handled.get(), 1, "a second pump() runs nothing");
    {
        let copy = h.clone();
        check(copy.finished(), "a copy sees the same state");
    }
    check(h.response().error == Error::Unsupported, "the original still holds the response");
    let bad = get(&mut cx, "notaurl", nothing());
    for _ in 0..400 {
        if bad.finished() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    check(bad.response().error == Error::BadUrl, "a URL that is not one fails before any backend");
    let idle = Handle::default();
    check(!idle.valid(), "a default handle names nothing");
    check(idle.status() == Status::Idle, "...and is Idle");
    check(idle.response().status == 0, "...with an empty response");
    let blocking = send_blocking(&Request::new(Method::Get, "https://example.com/y"), SyncHooks::default());
    check(blocking.error == Error::Unsupported, "send() without a handler blocks and returns");
    check_str(&blocking.url, "https://example.com/y", "...with the URL it was given");
});

rdil_test!(Net, worker_limit, {
    set_max_workers(2);
    check_int(max_workers() as i64, 2, "the worker limit is what it was set to");
    set_max_workers(0);
    check_int(max_workers() as i64, 1, "the limit is at least one");
    set_max_workers(4);
});

rdil_test!(Net, base64, {
    check_str(&base64_encode(b""), "", "base64 of nothing");
    check_str(&base64_encode(b"f"), "Zg==", "one byte pads with two");
    check_str(&base64_encode(b"fo"), "Zm8=", "two bytes pad with one");
    check_str(&base64_encode(b"foo"), "Zm9v", "three bytes pad with none");
    check_str(&base64_encode(b"foobar"), "Zm9vYmFy", "six bytes");
    check(base64_decode("Zm9vYmFy").as_deref() == Some(&b"foobar"[..]), "base64 decodes to what went in");
    check(base64_decode("Zg==").as_deref() == Some(&b"f"[..]), "padding is skipped");
    let all: Vec<u8> = (0..=255u8).collect();
    check(base64_decode(&base64_encode(&all)) == Some(all), "a round trip decodes to the same 256 bytes");
    check(base64_decode("not base64!").is_none(), "a character that is not base64 is refused");
});

rdil_test!(Net, pool_burst, {
    let (mut cx, _) = cx();
    fake::reset();
    let warm = get(&mut cx, &url_for("/ok"), nothing());
    run(&mut cx, &warm);
    let a = get(&mut cx, &url_for("/pair/10000"), nothing());
    let b = get(&mut cx, &url_for("/pair/10000"), nothing());
    run_for(&mut cx, &a, 15000);
    run_for(&mut cx, &b, 15000);
    check(a.response().ok() && b.response().ok(), "two slow requests in a burst both arrive");
    let peak = fake::SLOW_PEAK.load(Ordering::SeqCst);
    check(peak >= 2, &format!("...side by side rather than one after the other ({peak} at once)"));
});

rdil_test!(Net, a_handler_goes_away_on_the_frame_thread, {
    let (mut cx, _) = cx();
    fake::reset();
    struct Guard {
        off: Arc<AtomicI32>,
        frame: std::thread::ThreadId,
    }
    impl Drop for Guard {
        fn drop(&mut self) {
            if std::thread::current().id() != self.frame {
                self.off.fetch_add(1, Ordering::SeqCst);
            }
        }
    }
    let off = Arc::new(AtomicI32::new(0));
    let done = Rc::new(Cell::new(0));
    const ROUNDS: i32 = 2000;
    for i in 0..ROUNDS {
        let g = Rc::new(Guard { off: off.clone(), frame: std::thread::current().id() });
        let d = done.clone();
        get(&mut cx, "not a url", move |_, _| {
            let _keep = &g;
            d.set(d.get() + 1);
        });
        for _ in 0..2000 {
            if done.get() > i {
                break;
            }
            pump(&mut cx);
        }
    }
    while in_flight() > 0 {
        pump(&mut cx);
    }
    std::thread::sleep(Duration::from_millis(50));
    pump(&mut cx);
    check_int(done.get() as i64, ROUNDS as i64, "every handler ran");
    check_int(off.load(Ordering::SeqCst) as i64, 0, "no handler's captures were destroyed on a worker");
});

rdil_test!(Net, redirects, {
    let (mut cx, _) = cx();
    fake::reset();
    let h = get(&mut cx, &url_for("/redirect/3"), nothing());
    run(&mut cx, &h);
    check(h.response().ok(), "three redirects followed");
    check_str(&text(h.response()), "hello", "...to the body at the end of them");
    check_str(&h.response().url, &url_for("/ok"), "...and the response says where it ended up");

    fake::reset();
    let p = post(&mut cx, &url_for("/redirect/1"), "sent", "text/plain", nothing());
    run(&mut cx, &p);
    check(p.response().ok(), "a redirected POST arrives");
    check(fake::seen().method == Method::Get, "...as a GET");
    check(fake::seen().body.is_empty(), "...with no body");

    let mut r = Request::new(Method::Get, url_for("/redirect/5"));
    r.max_redirects = 2;
    let few = send(&mut cx, r, nothing());
    run(&mut cx, &few);
    check(few.response().error == Error::TooManyRedirects, "max_redirects is enforced");

    let mut once = Request::new(Method::Get, url_for("/redirect/3"));
    once.follow_redirects = false;
    let raw = send(&mut cx, once, nothing());
    run(&mut cx, &raw);
    check_int(raw.response().status as i64, 302, "follow_redirects off leaves the 3xx alone");
    check(raw.response().headers.has("Location"), "...with its Location to look at");

    fake::reset();
    let same = Request::new(Method::Get, url_for("/redirect/1")).header("Authorization", "Bearer secret").header("Cookie", "sid=1");
    let kept = send(&mut cx, same, nothing());
    run(&mut cx, &kept);
    check_str(&fake::seen().headers.value("Authorization"), "Bearer secret", "a same-origin redirect keeps the request's own Authorization");
    check_str(&fake::seen().headers.value("Cookie"), "sid=1", "...and its own Cookie");

    fake::reset();
    let away = Request::new(Method::Get, url_for("/elsewhere")).header("Authorization", "Bearer secret").header("Cookie", "sid=1");
    let gone = send(&mut cx, away, nothing());
    run(&mut cx, &gone);
    check(gone.response().ok(), "a redirect to another origin is followed");
    check_str(&fake::seen().url, "https://other.example/ok", "...to the other origin");
    check(!fake::seen().headers.has("Authorization"), "...without the request's own Authorization");
    check(!fake::seen().headers.has("Cookie"), "...or its own Cookie");
});

rdil_test!(Net, streaming, {
    let (mut cx, _) = cx();
    {
        let seen_bytes = Arc::new(AtomicUsize::new(0));
        let chunks = Arc::new(AtomicUsize::new(0));
        let (sb, ch) = (seen_bytes.clone(), chunks.clone());
        let r = Request::new(Method::Get, url_for("/big/100000")).on_chunk(move |_, d| {
            sb.fetch_add(d.len(), Ordering::SeqCst);
            ch.fetch_add(1, Ordering::SeqCst);
        });
        let h = send(&mut cx, r, nothing());
        run(&mut cx, &h);
        check(h.response().ok(), "a streamed request finishes");
        check_int(seen_bytes.load(Ordering::SeqCst) as i64, 100000, "every byte reached the chunk handler");
        check(chunks.load(Ordering::SeqCst) > 1, "...in more than one piece");
        check(h.response().body.is_empty(), "...and none of it was kept in the response");
        check_int(h.response().downloaded, 100000, "downloaded counts what went past");
    }
    {
        let path = work_file("download.bin");
        let _ = std::fs::remove_file(&path);
        let updates = Arc::new(AtomicI32::new(0));
        let last = Arc::new(std::sync::Mutex::new(-1.0f32));
        let status = Arc::new(AtomicI32::new(-1));
        let (u, l, s) = (updates.clone(), last.clone(), status.clone());
        let h = download(&mut cx, &url_for("/big/60000"), &path, nothing(), Some(progress_handler(move |_, p| {
            u.fetch_add(1, Ordering::SeqCst);
            *l.lock().unwrap_or_else(|p| p.into_inner()) = p.fraction();
            s.store(p.status, Ordering::SeqCst);
        })));
        run(&mut cx, &h);
        check(h.response().ok(), "a download finishes");
        check_int(status.load(Ordering::SeqCst) as i64, 200, "progress carries the answer's status");
        check_str(&h.response().saved_to, &path, "...and says where it put it");
        check(updates.load(Ordering::SeqCst) > 0, "progress was reported");
        check(*last.lock().unwrap_or_else(|p| p.into_inner()) > 0.99, "...and ended at the end");
        check_int(std::fs::metadata(&path).map_or(0, |m| m.len() as i64), 60000, "...and holds every byte");
        let _ = std::fs::remove_file(&path);
    }
    {
        let path = work_file("partial.bin");
        let _ = std::fs::remove_file(&path);
        let mut r = Request::new(Method::Get, url_for("/slow/1000"));
        r.download_to = path.clone();
        let h = send(&mut cx, r, nothing());
        std::thread::sleep(Duration::from_millis(60));
        h.cancel();
        run(&mut cx, &h);
        check(h.response().error == Error::Cancelled, "a cancelled download is cancelled");
        check(h.response().saved_to.is_empty(), "...and claims no file");
        check(std::fs::metadata(&path).is_err(), "...and left none");
    }
    {
        let path = work_file("upload.bin");
        let payload: Vec<u8> = (0..5000).map(|i| b'a' + (i % 26) as u8).collect();
        let _ = std::fs::write(&path, &payload);
        let updates = Arc::new(AtomicI32::new(0));
        let u = updates.clone();
        let h = upload(&mut cx, &url_for("/echo"), &path, "application/octet-stream", nothing(), Some(progress_handler(move |_, _| {
            u.fetch_add(1, Ordering::SeqCst);
        })));
        run(&mut cx, &h);
        check(h.response().ok(), "an upload finishes");
        check(h.response().body == payload, "...and the server got the whole file");
        check(updates.load(Ordering::SeqCst) > 0, "upload progress was reported");
        check_int(h.response().uploaded, payload.len() as i64, "uploaded counts the bytes sent");
        let _ = std::fs::remove_file(&path);
    }
});

rdil_test!(Net, cancel, {
    let (mut cx, _) = cx();
    {
        let handled = Rc::new(Cell::new(0));
        let hd = handled.clone();
        let h = get(&mut cx, &url_for("/slow/2000"), move |_, _| hd.set(hd.get() + 1));
        std::thread::sleep(Duration::from_millis(50));
        check(!h.finished(), "the slow request is still going");
        h.cancel();
        check(h.cancelling(), "cancel() is remembered");
        run(&mut cx, &h);
        check(h.response().error == Error::Cancelled, "a cancelled request is cancelled");
        check_int(handled.get(), 1, "...and its handler still ran, exactly once");
    }
    {
        set_max_workers(1);
        let busy = get(&mut cx, &url_for("/slow/400"), nothing());
        let queued = get(&mut cx, &url_for("/ok"), nothing());
        queued.cancel();
        run(&mut cx, &queued);
        check(queued.response().error == Error::Cancelled, "a queued request cancels");
        run(&mut cx, &busy);
        check(busy.response().ok(), "...without touching the one in front of it");
        set_max_workers(4);
    }
    {
        let h = get(&mut cx, &url_for("/ok"), nothing());
        run(&mut cx, &h);
        check(h.response().ok(), "a request that landed");
        h.cancel();
        check(h.response().ok(), "...is not undone by cancelling it");
        let idle = Handle::default();
        idle.cancel();
        check(!idle.valid(), "cancelling nothing is nothing");
    }
});

rdil_test!(Net, retry, {
    let (mut cx, _) = cx();
    let quick = |mut r: Request, attempts: i32| {
        r.retry.attempts = attempts;
        r.retry.initial_backoff_ms = 10;
        r.retry.jitter = false;
        r
    };
    fake::reset();
    let h = send(&mut cx, quick(Request::new(Method::Get, url_for("/flaky/2")), 3), nothing());
    run(&mut cx, &h);
    check(h.response().ok(), "a flaky server is tried again");
    check_int(h.response().attempts as i64, 3, "...and it took three tries");

    fake::reset();
    let mut r = Request::new(Method::Get, url_for("/status/503"));
    r.retry.attempts = 1;
    let h = send(&mut cx, r, nothing());
    run(&mut cx, &h);
    check_int(h.response().status as i64, 503, "a server that keeps saying no keeps saying no");
    check_int(h.response().attempts as i64, 2, "...after being asked twice");

    fake::reset();
    let mut r = Request::new(Method::Get, url_for("/status/404"));
    r.retry.attempts = 3;
    let h = send(&mut cx, r, nothing());
    run(&mut cx, &h);
    check_int(h.response().status as i64, 404, "404 comes back");
    check_int(h.response().attempts as i64, 1, "...once, because it is not going to change");

    fake::reset();
    let mut r = quick(Request::new(Method::Post, url_for("/flaky/2")).content("x", "text/plain"), 3);
    r.retry.jitter = true;
    let h = send(&mut cx, r, nothing());
    run(&mut cx, &h);
    check(h.response().error == Error::Io, "a POST that fails is left failed");
    check_int(h.response().attempts as i64, 1, "...and is not sent twice");

    fake::reset();
    let mut r = quick(Request::new(Method::Post, url_for("/flaky/1")).content("x", "text/plain"), 3);
    r.retry.idempotent_only = false;
    r.retry.jitter = true;
    let h = send(&mut cx, r, nothing());
    run(&mut cx, &h);
    check(h.response().ok(), "...unless the app says the server may see it twice");
    check_int(h.response().attempts as i64, 2, "...and then it is");
});

rdil_test!(Net, client, {
    let (mut cx, _) = cx();
    fake::reset();
    {
        let deep = Client::new(&format!("{HOST}/v1/"));
        let mut rel = Request::new(Method::Get, "users/42");
        deep.apply(&mut rel);
        check_str(&rel.url, &url_for("/v1/users/42"), "a relative URL resolves against the base");
        let mut rooted = Request::new(Method::Get, "/other");
        deep.apply(&mut rooted);
        check_str(&rooted.url, &url_for("/other"), "a rooted one replaces the path");
        let mut absolute = Request::new(Method::Get, "https://elsewhere.test/x");
        deep.apply(&mut absolute);
        check_str(&absolute.url, "https://elsewhere.test/x", "an absolute one is left alone");
    }
    let mut api = Client::new(&format!("{HOST}/")).agent("dil-test/1.0").header("X-Api", "yes").bearer("t0ken").timeout(1234, 5678);
    api.retry.attempts = 2;
    let h = api.get(&mut cx, "seen", nothing());
    run(&mut cx, &h);
    check(h.response().ok(), "a relative URL through a client arrives");
    let s = fake::seen();
    check_str(&s.url, &url_for("/seen"), "the base URL was resolved against");
    check_str(&s.headers.value("X-Api"), "yes", "the client's header went along");
    check_str(&s.headers.value("User-Agent"), "dil-test/1.0", "and its user agent");
    check_str(&s.headers.value("Authorization"), "Bearer t0ken", "and its auth");

    let mut own = Request::new(Method::Get, url_for("/seen")).header("X-Api", "mine").header("User-Agent", "other/2");
    own.connect_timeout_ms = 42;
    let mut applied = own.clone();
    api.apply(&mut applied);
    check_str(&applied.headers.value("X-Api"), "mine", "a request's own header wins");
    check_str(&applied.headers.value("User-Agent"), "other/2", "so does its own user agent");
    check_int(applied.connect_timeout_ms as i64, 42, "so does its own timeout");
    check_str(&applied.url, &url_for("/seen"), "an absolute URL is left alone");
    check_int(applied.read_timeout_ms as i64, 5678, "what it did not say comes from the client");
    check_int(applied.retry.attempts as i64, 2, "including the retries");

    let mut multi = Client::default();
    multi.headers.add("X-Multi", "a");
    multi.headers.add("X-Multi", "b");
    multi.headers.add("X-Own", "c1");
    multi.headers.add("X-Own", "c2");
    let mut many = Request::new(Method::Get, url_for("/seen")).header("X-Own", "mine");
    multi.apply(&mut many);
    let (mut multi_seen, mut own_seen) = (String::new(), String::new());
    for e in &many.headers {
        if e.name == "X-Multi" {
            multi_seen.push_str(&e.value);
        }
        if e.name == "X-Own" {
            own_seen.push_str(&e.value);
        }
    }
    check_str(&multi_seen, "ab", "every value of a repeated client header");
    check_str(&own_seen, "mine", "and none over one the request named");
    let plain = Client::default().basic("ada", "lovelace");
    check_str(&plain.headers.value("Authorization"), "Basic YWRhOmxvdmVsYWNl", "basic auth is base64");
});

rdil_test!(Net, bodies, {
    let (mut cx, _) = cx();
    check_str(&bearer_auth("abc"), "Bearer abc", "a bearer header");
    check_str(&basic_auth("f", "oo"), "Basic Zjpvbw==", "a basic header");
    let form = Request::new(Method::Post, url_for("/echo")).form(&[("name".into(), "Ada Lovelace".into()), ("n".into(), "1+2".into())]);
    check_str(&form.headers.value("Content-Type"), "application/x-www-form-urlencoded", "a form says what it is");
    check(form.body == b"name=Ada%20Lovelace&n=1%2B2", "...and escapes both sides");
    let p = Request::new(Method::Get, url_for("/seen")).param("q", "a b").param("n", "2");
    check_str(&p.url, &format!("{}?q=a%20b&n=2", url_for("/seen")), "param() adds the ? and then the &");

    let path = work_file("part.txt");
    let _ = std::fs::write(&path, "file contents");
    let m = Multipart::new().field("note", "from DIL").file("doc", &path, "text/plain");
    let mut r = Request::new(Method::Post, url_for("/echo"));
    m.apply(&mut r);
    check(r.headers.value("Content-Type").starts_with("multipart/form-data; boundary="), "multipart says what it is and where its boundary is");
    check(r.body_length > 0, "...and how long it will be");
    check(r.body.is_empty(), "...without holding the body in memory");
    let len = r.body_length;
    let h = send(&mut cx, r, nothing());
    run(&mut cx, &h);
    check(h.response().ok(), "a multipart body is sent");
    let got = text(h.response());
    check_int(h.response().body.len() as i64, len, "length() is the number of bytes actually sent");
    check(got.contains("name=\"note\""), "the field part is there");
    check(got.contains("from DIL"), "...with its value");
    check(got.contains("filename=\"part.txt\""), "the file part names the file");
    check(got.contains("Content-Type: text/plain"), "...and says what it is");
    check(got.contains("file contents"), "...and carries what was in it");
    check(got.contains(&format!("--{}--", m.boundary())), "the body is closed off");
    let _ = std::fs::remove_file(&path);
});

rdil_test!(Net, cookies, {
    let (mut cx, _) = cx();
    let store = work_file("cookies.settings");
    let _ = std::fs::remove_file(&store);
    rdil_ui::settings::open(&mut cx, &store);
    cookies::clear();
    cookies::enable(&mut cx, true);
    check(cookies::enabled(), "the jar is on");

    fake::reset();
    let set = get(&mut cx, &format!("{HOST}/setcookie?{}", percent_encode("sid=abc; Path=/")), nothing());
    run(&mut cx, &set);
    check(set.response().ok(), "the cookie response arrived");
    check_int(cookies::count() as i64, 1, "the jar took one cookie");

    fake::reset();
    let then = get(&mut cx, &url_for("/seen"), nothing());
    run(&mut cx, &then);
    check_str(&fake::seen().headers.value("Cookie"), "sid=abc", "...and sent it back");

    fake::reset();
    let hops = get(&mut cx, &url_for("/redirect/2"), nothing());
    run(&mut cx, &hops);
    check(hops.response().ok(), "the redirected request arrived");
    check_str(&fake::seen().headers.value("Cookie"), "sid=abc", "...with the cookie sent once, not once per hop");

    fake::reset();
    let mut bare = Request::new(Method::Get, url_for("/seen"));
    bare.use_cookies = false;
    let none = send(&mut cx, bare, nothing());
    run(&mut cx, &none);
    check(!fake::seen().headers.has("Cookie"), "use_cookies off sends none");

    cookies::set_from("https://fake.test/deep/page", "inner=1; Path=/deep");
    check_str(&cookies::header_for("https://fake.test/deep/x"), "inner=1; sid=abc", "a path cookie goes to its path");
    check_str(&cookies::header_for("https://fake.test/elsewhere"), "sid=abc", "...and nowhere else");
    cookies::set_from("https://fake.test/", "tls=1; Secure");
    check(!cookies::header_for("http://fake.test/").contains("tls="), "a Secure cookie stays off plain http");
    cookies::set_from("https://a.example.com/", "wide=1; Domain=example.com");
    cookies::set_from("https://a.example.com/", "narrow=1");
    check_str(&cookies::header_for("https://b.example.com/"), "wide=1", "a Domain cookie reaches a sibling host");
    check(cookies::header_for("https://a.example.com/").contains("narrow=1"), "a host-only cookie reaches its own host");
    {
        let before = cookies::count();
        cookies::set_from("https://evil.com/", "tld=1; Domain=com");
        check(!cookies::header_for("https://bank.com/").contains("tld="), "Domain=com is refused: it does not reach another .com host");
        cookies::set_from("https://a.b.co.example/", "dot=1; Domain=.example.");
        check(!cookies::header_for("https://z.example/").contains("dot="), "a single-label Domain with dots around it is refused too");
        cookies::set_from("https://10.0.0.5/", "ip=1; Domain=0.0.5");
        check(!cookies::header_for("https://1.0.0.5/").contains("ip="), "an address host cannot widen a cookie");
        cookies::set_from("https://10.0.0.5/", "ipself=1; Domain=10.0.0.5");
        check(cookies::header_for("https://10.0.0.5/").contains("ipself=1"), "...but may name itself");
        cookies::set_from("https://a.example.com/", "far=1; Domain=other.com");
        check(!cookies::header_for("https://a.example.com/").contains("far="), "a Domain the host is not inside refuses the whole cookie");
        cookies::set_from("http://fake.test/", "plain=1; Secure");
        check(!cookies::header_for("https://fake.test/").contains("plain="), "plain http cannot set a Secure cookie");
        check_int((cookies::count() - before) as i64, 1, "...so only the address's own cookie was kept");
        for i in 0..60 {
            cookies::set_from("https://many.test/", &format!("c{i}=1"));
        }
        let many = cookies::header_for("https://many.test/");
        check(!many.contains("c0=1"), "the oldest of a crowded domain went");
        check(many.contains("c59=1"), "the newest stayed");
        let n = cookies::all().iter().filter(|c| c.domain == "many.test").count();
        check_int(n as i64, 50, "a domain keeps 50 cookies");
    }
    cookies::set_from("https://fake.test/", "sid=abc; Max-Age=-1");
    check(!cookies::header_for("https://fake.test/").contains("sid="), "Max-Age in the past removes a cookie");
    cookies::set_from("https://fake.test/", "keep=1; Expires=Wed, 21 Oct 2099 07:28:00 GMT");
    check(cookies::header_for("https://fake.test/").contains("keep=1"), "an Expires date in the future keeps a cookie");
    cookies::set_from("https://fake.test/", "gone=1; Expires=Wed, 21 Oct 2015 07:28:00 GMT");
    check(!cookies::header_for("https://fake.test/").contains("gone="), "...and one in the past does not");

    cookies::set_from("https://fake.test/", "remembered=yes; Max-Age=3600");
    cookies::set_from("https://fake.test/", "forgotten=yes");
    check(cookies::flush(&mut cx), "the jar was written");
    cookies::clear();
    check_int(cookies::count() as i64, 0, "the jar is empty again");
    rdil_ui::settings::clear(&mut cx);
    rdil_ui::settings::open(&mut cx, &store);
    cookies::enable(&mut cx, true);
    check(cookies::header_for("https://fake.test/").contains("remembered=yes"), "a cookie with an expiry survived the restart");
    check(!cookies::header_for("https://fake.test/").contains("forgotten="), "...and a session cookie did not");
    cookies::clear();
    cookies::flush(&mut cx);
    let _ = std::fs::remove_file(&store);
});

rdil_test!(Net, status, {
    let (mut cx, _) = cx();
    {
        let mut n = fake::net();
        n.online = true;
        n.metered = false;
        n.transport = Transport::Wifi;
    }
    let calls = Rc::new(Cell::new(0));
    let last: Rc<RefCell<Reachability>> = Rc::default();
    let (c, l) = (calls.clone(), last.clone());
    let watch = status::watch_status(&mut cx, move |_, n| {
        c.set(c.get() + 1);
        *l.borrow_mut() = *n;
    });
    check(fake::net().watching, "watching started the platform's watch");
    check_int(calls.get(), 1, "a new watcher is told what the network is now");
    check(last.borrow().online, "the fake network starts online");
    check_str(&last.borrow().summary(), "wifi", "wifi, unmetered");
    check(status::status(&mut cx).known, "the platform answered, so the answer is known");

    fake::set_network(true, true, Transport::Cellular);
    check_int(calls.get(), 1, "nothing is delivered until a frame runs");
    frame(&mut cx);
    check_int(calls.get(), 2, "the change arrived on the frame");
    check_str(&last.borrow().summary(), "cellular, metered", "a metered cellular network");

    fake::set_network(true, true, Transport::Cellular);
    frame(&mut cx);
    check_int(calls.get(), 2, "an unchanged answer tells nobody");

    fake::set_network(false, false, Transport::None);
    frame(&mut cx);
    check_int(calls.get(), 3, "going offline is a change");
    check_str(&last.borrow().summary(), "offline", "offline reads as offline");
    check(!status::status(&mut cx).online, "status() says the same thing the watcher was told");

    status::simulate_status(&mut cx, Reachability { online: true, metered: false, transport: Transport::Wifi, ..Reachability::default() });
    check_int(calls.get(), 4, "a simulated network is a change");
    check(status::status(&mut cx).simulated, "status() says it is being simulated");
    check_str(&status::status(&mut cx).summary(), "wifi (simulated)", "and says so in the summary");

    fake::set_network(true, false, Transport::Ethernet);
    frame(&mut cx);
    check_int(calls.get(), 4, "the platform is not heard while it is being simulated");
    status::use_real_status(&mut cx);
    check_int(calls.get(), 5, "going back to the real network is a change");
    check_str(&last.borrow().summary(), "ethernet", "which is what the platform had said");

    check(fake::net().foreground, "the watch starts with the app on screen");
    app::set_state(&mut cx, app::State::Suspended);
    frame(&mut cx);
    check(!fake::net().foreground, "the backend is told the app went away");
    fake::set_network(true, false, Transport::Wifi);
    app::set_state(&mut cx, app::State::Active);
    frame(&mut cx);
    check(fake::net().foreground, "and told when it came back");
    frame(&mut cx);
    check_str(&status::status(&mut cx).summary(), "wifi", "what changed while it was away is caught up");

    status::unwatch_status(&mut cx, watch);
    check(fake::net().watching, "status() keeps the watch up with no watchers left");
});

rdil_test!(Net, status_a_watcher_dropped_by_another_handler_is_not_called, {
    let (mut cx, _) = cx();
    let second_calls = Rc::new(Cell::new(0));
    let second = Rc::new(Cell::new(0));
    let drop_it = Rc::new(Cell::new(false));
    let (s2, d2) = (second.clone(), drop_it.clone());
    let first = status::watch_status(&mut cx, move |cx, _| {
        if d2.get() {
            status::unwatch_status(cx, s2.get());
        }
    });
    let sc = second_calls.clone();
    second.set(status::watch_status(&mut cx, move |_, _| sc.set(sc.get() + 1)));
    check_int(second_calls.get(), 1, "the second watcher heard the network once, as it started");
    drop_it.set(true);
    status::simulate_status(&mut cx, Reachability { online: true, metered: true, transport: Transport::Cellular, ..Reachability::default() });
    check_int(second_calls.get(), 1, "dropped by the first handler, the second is not called");
    status::unwatch_status(&mut cx, first);
    status::use_real_status(&mut cx);
});

rdil_test!(Net, redirect_307_and_the_body, {
    let (mut cx, _) = cx();
    fake::reset();
    let s = post(&mut cx, &url_for("/r307"), "sent again", "text/plain", nothing());
    run(&mut cx, &s);
    check(s.response().ok(), "a 307 after a string body is followed");
    check_str(&text(s.response()), "sent again", "...and the body goes with it, whole");
    check(fake::seen().method == Method::Post, "...still a POST");

    let m = Multipart::new().field("note", "from DIL");
    let mut r = Request::new(Method::Post, url_for("/r308"));
    m.apply(&mut r);
    let h = send(&mut cx, r, nothing());
    run(&mut cx, &h);
    check(h.response().ok(), "a 308 after a Multipart is followed");
    check(text(h.response()).contains("from DIL"), "...and the body goes with it, whole");

    let mut given = false;
    let mut b = Request::new(Method::Post, url_for("/r308"));
    b.body_source = Some(body_source(move |buf| {
        if given || buf.len() < 4 {
            return 0;
        }
        given = true;
        buf[..4].copy_from_slice(b"once");
        4
    }));
    b.body_length = 4;
    let k = send(&mut cx, b, nothing());
    run(&mut cx, &k);
    check_int(k.response().status as i64, 308, "a 308 after a plain streamed body is the answer, not followed");
    check(k.response().error == Error::None, "...which is not an error");
    check(k.response().message.contains("streamed body"), "...and says why");
});

rdil_test!(Net, a_multipart_request_sent_twice_sends_its_body_twice, {
    let (mut cx, _) = cx();
    let m = Multipart::new().field("greeting", "hello twice").bytes("blob", "b.bin", vec![b'x'; 3000], "application/octet-stream");
    let mut r = Request::new(Method::Post, url_for("/echo"));
    m.apply(&mut r);
    let whole = r.body_length;
    let first = send(&mut cx, r.clone(), nothing());
    run(&mut cx, &first);
    let second = send(&mut cx, r, nothing());
    run(&mut cx, &second);
    check(first.response().ok() && second.response().ok(), "both sends worked");
    check_int(first.response().body.len() as i64, whole, "the first echo is the whole body");
    check_int(second.response().body.len() as i64, whole, "...and so is the second");
    check(second.response().body == first.response().body, "...the same bytes");
});

rdil_test!(Net, head_stays_head_after_303, {
    let (mut cx, _) = cx();
    fake::reset();
    let h = send(&mut cx, Request::new(Method::Head, url_for("/see-other")), nothing());
    run(&mut cx, &h);
    check_str(&fake::seen().url, &url_for("/seen"), "the 303 is followed");
    check(fake::seen().method == Method::Head, "...as a HEAD");
});

rdil_test!(Net, multipart_file_that_is_gone, {
    let (mut cx, _) = cx();
    let path = work_file("gone.bin");
    let _ = std::fs::remove_file(&path);
    let m = Multipart::new().field("a", "1").file("doc", &path, "application/octet-stream");
    let mut r = Request::new(Method::Post, url_for("/echo"));
    m.apply(&mut r);
    let h = send(&mut cx, r, nothing());
    run(&mut cx, &h);
    check(!h.response().ok(), "a missing file fails the upload");
    check(h.response().error == Error::Io, "...as Io");
    let _ = std::fs::write(&path, "twelve bytes");
    let g = Multipart::new().file("doc", &path, "text/plain");
    let mut q = Request::new(Method::Post, url_for("/echo"));
    g.apply(&mut q);
    let _ = std::fs::write(&path, "four");
    let k = send(&mut cx, q, nothing());
    run(&mut cx, &k);
    check(k.response().error == Error::Io, "a file that shrank after apply() fails the upload");
    let _ = std::fs::remove_file(&path);
});

rdil_test!(Net, line_breaks_never_reach_the_wire, {
    let (mut cx, _) = cx();
    fake::reset();
    let r = Request::new(Method::Get, url_for("/seen")).header("X-Note", "a\r\nInjected: 1");
    let h = send(&mut cx, r, nothing());
    run(&mut cx, &h);
    check(h.response().error == Error::Unsupported, "a CR LF in a header value is refused");
    let n = Request::new(Method::Get, url_for("/seen")).header("Bad Name", "1");
    let hn = send(&mut cx, n, nothing());
    run(&mut cx, &hn);
    check(hn.response().error == Error::Unsupported, "a header name with a space is refused");
    check_int(fake::seen().requests as i64, 0, "...and neither was sent");
    check(Url::parse("https://fake.test/a\r\nInjected: 1").is_none(), "a URL with CR LF does not parse");
    check(Url::parse("https://fa ke.test/").is_none(), "nor one with a space in its host");
    let base = Url::parse("https://fake.test/a/").unwrap_or_default();
    check(Url::resolve(&base, "b\r\nInjected: 1").is_none(), "nor does a relative one resolve");
    let ok = Request::new(Method::Get, url_for("/seen")).header("X-Tab", "a\tb");
    let ho = send(&mut cx, ok, nothing());
    run(&mut cx, &ho);
    check(ho.response().ok(), "a tab in a value is fine");
});

rdil_test!(Net, spaces_and_utf8_in_a_url_are_escaped_for_the_wire, {
    let (mut cx, _) = cx();
    fake::reset();
    let h = send(&mut cx, Request::new(Method::Get, "https://fake.test/seen a%20b/caf\u{e9}?q=x y#top z"), nothing());
    run(&mut cx, &h);
    check_str(&fake::seen().url, "https://fake.test/seen%20a%20b/caf%C3%A9?q=x%20y#top z", "escaped once, the fragment left");
});

rdil_test!(Net, utf8_file_paths, {
    let (mut cx, _) = cx();
    let down = work_file("down-caf\u{e9}-\u{20ac}.bin");
    let _ = std::fs::remove_file(&down);
    let h = download(&mut cx, &url_for("/big/3000"), &down, nothing(), None);
    run(&mut cx, &h);
    check(h.response().ok(), "a download to a UTF-8 path finishes");
    check_int(std::fs::metadata(&down).map_or(0, |m| m.len() as i64), 3000, "...into the file of that name");
    let _ = std::fs::remove_file(&down);
    let up = work_file("up-caf\u{e9}-\u{20ac}.bin");
    let _ = std::fs::write(&up, "from a UTF-8 path");
    let u = upload(&mut cx, &url_for("/echo"), &up, "text/plain", nothing(), None);
    run(&mut cx, &u);
    check(u.response().ok(), "an upload from a UTF-8 path finishes");
    check_str(&text(u.response()), "from a UTF-8 path", "...with that file's bytes");
    let _ = std::fs::remove_file(&up);
});

rdil_test!(Net, synchronous_send_streams_inline, {
    rdil_net::fake::install();
    let (mut seen, mut chunks, mut steps) = (0usize, 0, 0);
    let mut on_chunk = |d: &[u8]| {
        seen += d.len();
        chunks += 1;
    };
    let mut on_progress = |_: &Progress| steps += 1;
    let res = send_blocking(&Request::new(Method::Get, url_for("/big/50000")), SyncHooks { chunk: Some(&mut on_chunk), progress: Some(&mut on_progress) });
    check(res.ok(), "a synchronous streamed request finishes");
    check_int(seen as i64, 50000, "every byte reached the chunk handler, inline");
    check(chunks > 1, "...in more than one piece");
    check(res.body.is_empty(), "...and none of it was kept in the response");
    check(steps > 0, "progress ran inline too");
});

rdil_test_main!();
