//! The C++ namespace `app` of fetch, converted by dil2rdil (D77): what it could not
//! translate is `rdil::todo_cxx!` with the C++ above it, and dil2rdil-report.md lists it.

#![allow(dead_code, unused_imports, unused_parens, unused_assignments, non_snake_case, non_upper_case_globals, clippy::all)]

/// C++: `app::State` (dil2rdil)
#[derive(Clone)]
pub struct State {
    pub frames: i32,
    pub dir: String,
    pub download: rdil_net::Handle,
    pub pin: String,
    pub cache_on: bool,
}

#[allow(unreachable_code)]
impl Default for State {
    fn default() -> Self {
        State {
            frames: 0,
            dir: ".".to_string(),
            download: Default::default(),
            pin: String::new(),
            cache_on: false,
        }
    }
}

/// C++: `app::file_in_dir` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn file_in_dir(mut name: &str) -> String {
    return crate::app::STATE.with_borrow_mut(|state| format!("{}/{}", &state.dir, name));
}

/// C++: `app::watch_network`, for Fetch (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn watch_network(s: &mut crate::fetch::FetchNative<'_>) {
    let mut screen = s.me();
    let _ = { let dil_cb0 = move |cx: &mut rdil_ui::Cx, n: &rdil_net::status::Reachability| {
        let n = n.clone();
        screen.with(cx, move |screen| {
            screen.set_net_status(n.summary());
            screen.set_online(n.online);
        });
    }; rdil_net::status::watch_status(s.cx(), dil_cb0) };
}

/// C++: `app::post_body` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn post_body() -> String {
    return ("{\"from\":\"DIL\",\"version\":13}").to_string();
}

/// C++: `app::begin`, for Fetch (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn begin(s: &mut crate::fetch::FetchNative<'_>) {
    s.set_busy(true);
    s.set_outcome("".to_string());
    s.set_bytes(0);
    s.set_elapsed_ms(0);
    s.set_landed_url("".to_string());
    s.set_payload("".to_string());
    crate::app::STATE.with_borrow_mut(|state| s.set_sent_at_frame(state.frames));
}

/// C++: `app::arrived`, for Fetch (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn arrived(s: &mut crate::fetch::FetchNative<'_>, r: &rdil_net::Response) {
    s.set_busy(false);
    s.set_outcome(r.summary());
    s.set_bytes((r.size()) as i32);
    s.set_elapsed_ms((r.elapsed_ms) as i32);
    s.set_landed_url(r.url.clone());
    s.set_payload(r.text());
}

/// C++: `app::start_download`, for Fetch (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn start_download(s: &mut crate::fetch::FetchNative<'_>) {
    s.set_dl_busy(true);
    s.set_dl_outcome("".to_string());
    s.set_dl_file("".to_string());
    s.set_dl_progress(0.0);
    s.set_dl_kb(0);
    s.set_dl_total_kb(0);
    let mut screen = s.me();
    let mut r = rdil_net::Request::new(rdil_net::Method::Get, s.download_url());
    r.download_to = crate::app::file_in_dir("download.bin");
    // Called on the frame thread, at most once per frame drawn: the value is the latest
    // rather than every step, so a fast connection cannot outrun the screen.
    r.on_progress = Some(rdil_net::progress_handler(move |cx: &mut rdil_ui::Cx, p: &rdil_net::Progress| {
        let p = p.clone();
        screen.with(cx, move |screen| {
            screen.set_dl_progress(p.fraction() as f64);
            screen.set_dl_kb((p.received / 1024) as i32);
            screen.set_dl_total_kb(if p.to_receive > 0 { (p.to_receive / 1024) as i32 } else { 0 });
        });
    }));
    crate::app::STATE.with_borrow_mut(|state| state.download = { let dil_cb0 = move |cx: &mut rdil_ui::Cx, r2: &rdil_net::Response| {
        let r2 = r2.clone();
        screen.with(cx, move |screen| {
            screen.set_dl_busy(false);
            screen.set_dl_outcome(r2.summary());
            screen.set_dl_file(r2.saved_to.clone());
            if r2.ok() {
                screen.set_dl_progress(1.0);
            }
        });
    }; rdil_net::send(s.cx(), r.clone(), dil_cb0) });
}

/// C++: `app::cancel_download`, for Fetch (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn cancel_download(_a0: &mut crate::fetch::FetchNative<'_>) {
    crate::app::STATE.with_borrow_mut(|state| state.download.cancel());
}

/// C++: `app::make_upload_file` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn make_upload_file(kb: i32) -> String {
    // The file the upload sends, made the first time it is needed.
    let path = crate::app::file_in_dir("upload.txt");
    let mut text = String::new();
    for i in 0..kb * 16 {
        text.push_str(&format!("{i:04} DIL uploads this line to show a multipart body moving.\n"));
    }
    if std::fs::write(&path, text).is_err() {
        return String::new();
    }
    path
}

/// C++: `app::start_upload`, for Fetch (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn start_upload(s: &mut crate::fetch::FetchNative<'_>) {
    s.set_up_busy(true);
    s.set_up_outcome("".to_string());
    s.set_up_progress(0.0);
    s.set_up_echo("".to_string());
    let mut path: String = crate::app::make_upload_file(s.upload_kb());
    if path.is_empty() {
        s.set_up_busy(false);
        s.set_up_outcome("nowhere to write the file to upload".to_string());
        return;
    }
    let mut screen = s.me();
    let mut body = rdil_net::Multipart::default();
    body = ((body.field("from".to_string().as_str(), "DIL".to_string().as_str())).field("version".to_string().as_str(), "13".to_string().as_str())).file("report".to_string().as_str(), &path, "text/plain".to_string().as_str());
    let mut r = rdil_net::Request::new(rdil_net::Method::Post, s.upload_url());
    body.apply(&mut r);
    r.on_progress = Some(rdil_net::progress_handler(move |cx: &mut rdil_ui::Cx, p: &rdil_net::Progress| {
        let p = p.clone();
        screen.with(cx, move |screen| {
            screen.set_up_progress(p.fraction() as f64);
            screen.set_up_kb((p.sent / 1024) as i32);
            screen.set_up_total_kb(if p.to_send > 0 { (p.to_send / 1024) as i32 } else { 0 });
        });
    }));
    let _ = { let dil_cb0 = move |cx: &mut rdil_ui::Cx, r2: &rdil_net::Response| {
        let r2 = r2.clone();
        screen.with(cx, move |screen| {
            screen.set_up_busy(false);
            screen.set_up_outcome(r2.summary());
            if r2.ok() {
                screen.set_up_progress(1.0);
            }
            screen.set_up_echo({ let dil_s: &str = &{ r2.text() }; let dil_a = (0).min(dil_s.len()); dil_s.get(dil_a..dil_a.saturating_add(900).min(dil_s.len())).unwrap_or("").to_string() });
        });
    }; rdil_net::send(s.cx(), r.clone(), dil_cb0) };
}

/// C++: `app::use_cookies` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn use_cookies(cx: &mut rdil_ui::Cx) {
    thread_local! {
        static ONCE: std::cell::RefCell<bool> = std::cell::RefCell::new(false);
    }
    if ONCE.with_borrow_mut(|once| *once) {
        return;
    }
    ONCE.with_borrow_mut(|once| *once = true);
    rdil_net::cookies::enable(cx, true);
}

/// C++: `app::session_begin`, for Fetch (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn session_begin(s: &mut crate::fetch::FetchNative<'_>) {
    crate::app::use_cookies(s.cx());
    s.set_se_busy(true);
    s.set_se_outcome("".to_string());
    s.set_se_payload("".to_string());
    s.set_se_attempts(0);
}

/// C++: `app::session_done`, for Fetch (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn session_done(s: &mut crate::fetch::FetchNative<'_>, r: &rdil_net::Response) {
    s.set_se_busy(false);
    s.set_se_outcome(r.summary());
    s.set_se_attempts(r.attempts);
    { let dil_v1 = { let dil_s: &str = &{ r.text() }; let dil_a = (0).min(dil_s.len()); dil_s.get(dil_a..dil_a.saturating_add(900).min(dil_s.len())).unwrap_or("").to_string() }; s.set_se_payload(dil_v1) };
    if !r.peer_pin.is_empty() {
        s.set_server_pin(r.peer_pin.clone());
    }
}

/// C++: `app::set_cookie`, for Fetch (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn set_cookie(s: &mut crate::fetch::FetchNative<'_>) {
    crate::app::session_begin(s);
    let mut screen = s.me();
    let _ = { let dil_a1 = s.cookie_set_url().to_string(); let dil_cb1 = move |cx: &mut rdil_ui::Cx, r: &rdil_net::Response| {
        let r = r.clone();
        screen.with(cx, move |screen| {
            { let dil_a2 = &r; crate::app::session_done(screen, dil_a2) };
        });
    }; rdil_net::get(s.cx(), &dil_a1, dil_cb1) };
}

/// C++: `app::show_cookies`, for Fetch (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn show_cookies(s: &mut crate::fetch::FetchNative<'_>) {
    crate::app::session_begin(s);
    let mut screen = s.me();
    let _ = { let dil_a1 = s.cookie_show_url().to_string(); let dil_cb1 = move |cx: &mut rdil_ui::Cx, r: &rdil_net::Response| {
        let r = r.clone();
        screen.with(cx, move |screen| {
            { let dil_a2 = &r; crate::app::session_done(screen, dil_a2) };
        });
    }; rdil_net::get(s.cx(), &dil_a1, dil_cb1) };
}

/// C++: `app::forget_cookies`, for Fetch (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn forget_cookies(s: &mut crate::fetch::FetchNative<'_>) {
    crate::app::use_cookies(s.cx());
    rdil_net::cookies::clear();
    let _ = rdil_net::cookies::flush(s.cx());
    s.set_se_outcome("the jar is empty".to_string());
    s.set_se_payload("".to_string());
}

/// C++: `app::retry_demo`, for Fetch (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn retry_demo(s: &mut crate::fetch::FetchNative<'_>) {
    crate::app::session_begin(s);
    let mut screen = s.me();
    let mut r = rdil_net::Request::new(rdil_net::Method::Get, s.retry_url());
    r.retry.attempts = 2;
    r.retry.initial_backoff_ms = 400;
    let _ = { let dil_cb0 = move |cx: &mut rdil_ui::Cx, r2: &rdil_net::Response| {
        let r2 = r2.clone();
        screen.with(cx, move |screen| {
            { let dil_a1 = &r2; crate::app::session_done(screen, dil_a1) };
        });
    }; rdil_net::send(s.cx(), r.clone(), dil_cb0) };
}

/// C++: `app::learn_pin`, for Fetch (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn learn_pin(s: &mut crate::fetch::FetchNative<'_>) {
    crate::app::session_begin(s);
    let mut screen = s.me();
    let mut r = rdil_net::Request::new(rdil_net::Method::Get, s.pin_url());
    r.tls.report_peer_pin = true;
    { let dil_cb0 = move |cx: &mut rdil_ui::Cx, r2: &rdil_net::Response| {
        let r2 = r2.clone();
        screen.with(cx, move |screen| {
            crate::app::STATE.with_borrow_mut(|state| state.pin = r2.peer_pin.clone());
            { let dil_a1 = &r2; crate::app::session_done(screen, dil_a1) };
        });
    }; rdil_net::send(s.cx(), r.clone(), dil_cb0) };
}

/// C++: `app::fetch_pinned`, for Fetch (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn fetch_pinned(s: &mut crate::fetch::FetchNative<'_>, mut correct: bool) {
    crate::app::session_begin(s);
    let mut screen = s.me();
    let mut r = rdil_net::Request::new(rdil_net::Method::Get, s.pin_url());
    crate::app::STATE.with_borrow_mut(|state| r.tls.pins.push(if correct { state.pin.clone() } else { "sha256/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=".to_string() }));
    if crate::app::STATE.with_borrow_mut(|state| correct && state.pin.is_empty()) {
        s.set_se_busy(false);
        s.set_se_outcome("learn the pin first".to_string());
        return;
    }
    let _ = { let dil_cb0 = move |cx: &mut rdil_ui::Cx, r2: &rdil_net::Response| {
        let r2 = r2.clone();
        screen.with(cx, move |screen| {
            { let dil_a1 = &r2; crate::app::session_done(screen, dil_a1) };
        });
    }; rdil_net::send(s.cx(), r.clone(), dil_cb0) };
}

/// C++: `app::now_us` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn now_us() -> i64 {
    // (a steady clock's microseconds, from the first time it is asked)
    thread_local! {
        static T0: std::time::Instant = std::time::Instant::now();
    }
    T0.with(|t0| t0.elapsed().as_micros() as i64)
}

/// C++: `app::json_begin`, for Fetch (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn json_begin(s: &mut crate::fetch::FetchNative<'_>) {
    s.set_js_busy(true);
    s.set_js_outcome("".to_string());
    s.set_js_error("".to_string());
    s.set_js_echo("".to_string());
}

/// C++: `app::fetch_json`, for Fetch (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn fetch_json(s: &mut crate::fetch::FetchNative<'_>) {
    crate::app::json_begin(s);
    s.set_js_title("".to_string());
    s.set_js_author("".to_string());
    s.set_js_date("".to_string());
    s.set_js_count(0);
    crate::app::clear_slides(s.cx());
    let mut screen = s.me();
    let _ = { let dil_a1 = s.json_url().to_string(); let dil_cb1 = move |cx: &mut rdil_ui::Cx, r: &rdil_net::Response| {
        let r = r.clone();
        screen.with(cx, move |screen| {
            screen.set_js_busy(false);
            screen.set_js_outcome(r.summary());
            screen.set_js_bytes((r.size()) as i32);
            if !r.ok() {
                return;
            }
            let mut started: i64 = crate::app::now_us();
            // The bridge: the body, parsed. It parses every time it is called, so a handler
            // that wants the document twice keeps what it got.
            let parsed = r.json();
            screen.set_js_parse_us(((crate::app::now_us() - started)) as i32);
            let doc = match parsed {
                Ok(doc) => doc,
                // A body that is not JSON is a line and column, not something to catch.
                Err(err) => {
                    screen.set_js_error(err.summary());
                    return;
                }
            };
            let show = &doc["slideshow"];
            screen.set_js_title(show["title"].to_string_or(""));
            screen.set_js_author(show["author"].to_string_or(""));
            screen.set_js_date(show["date"].to_string_or(""));
            let n = crate::app::fill_slides(screen.cx(), show);
            screen.set_js_count(n);
        });
    }; rdil_net::get(s.cx(), &dil_a1, dil_cb1) };
}

/// C++: `app::post_json`, for Fetch (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn post_json(s: &mut crate::fetch::FetchNative<'_>) {
    crate::app::json_begin(s);
    let mut body = rdil_json::object();
    body.set("from", "DIL".into());
    body.set("version", 13.into());
    body.set("pages", 5.into());
    body.set("exact", 9007199254740993i64.into()); // past what a double holds, and it survives
    body.set("ratio", 0.1.into());
    let tags = body.entry("tags");
    tags.push("json".into());
    tags.push("net".into());
    let mut screen = s.me();
    let url = s.json_post_url().to_string();
    rdil_net::post(s.cx(), &url, body.dump(), "application/json", move |cx: &mut rdil_ui::Cx, r: &rdil_net::Response| {
        let r = r.clone();
        screen.with(cx, move |screen| {
            screen.set_js_busy(false);
            screen.set_js_outcome(r.summary());
            screen.set_js_bytes(r.size() as i32);
            if !r.ok() {
                return;
            }
            // httpbin parses what it was sent and hands it back under "json", so what lands
            // here went out as a Value, across the network, and came back as one -- the big
            // id included, exactly as it was written.
            let started = crate::app::now_us();
            let echo = r.json().unwrap_or_default();
            screen.set_js_parse_us((crate::app::now_us() - started) as i32);
            screen.set_js_echo(echo["json"].dump_indented(2));
        });
    });
}

/// C++: `app::ms_since` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn ms_since(mut started_us: i64) -> i32 {
    return ((((crate::app::now_us() - started_us)) / 1000)) as i32;
}

/// C++: `app::use_cache` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn use_cache(cx: &mut rdil_ui::Cx) {
    if crate::app::STATE.with_borrow_mut(|state| state.cache_on) {
        return;
    }
    let mut o = rdil_net::cache::Options::default();
    o.dir = crate::app::file_in_dir("http-cache");
    rdil_net::cache::enable(cx, &o);
    crate::app::STATE.with_borrow_mut(|state| state.cache_on = true);
}

/// C++: `app::more_begin`, for Fetch (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn more_begin(s: &mut crate::fetch::FetchNative<'_>) {
    s.set_mr_busy(true);
    s.set_mr_outcome("".to_string());
}

/// C++: `app::cache_twice`, for Fetch (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn cache_twice(s: &mut crate::fetch::FetchNative<'_>) {
    crate::app::use_cache(s.cx());
    crate::app::more_begin(s);
    let mut screen = s.me();
    let mut url: String = s.cache_url().to_string();
    let mut t0: i64 = crate::app::now_us();
    let _ = { let dil_cb0 = {
        let url = url.clone();
        move |cx: &mut rdil_ui::Cx, first: &rdil_net::Response| {
        let first = first.clone();
        screen.with(cx, move |screen| {
            let mut ms1: i32 = crate::app::ms_since(t0);
            let mut one: String = format!("{}{}", first.summary().as_str(), (if first.from_cache { " from the cache" } else { " from the network" }));
            let mut t1: i64 = crate::app::now_us();
            let me = screen.me();
            let url = url.clone();
            rdil_net::get(screen.cx(), &url, move |cx: &mut rdil_ui::Cx, second: &rdil_net::Response| {
                let second = second.clone();
                me.with(cx, move |screen| {
                    screen.set_mr_busy(false);
                    screen.set_mr_outcome(format!(
                        "first: {one} in {ms1} ms\nsecond: {}{} in {} ms\nstored: {} answers, {} KB",
                        second.summary(),
                        if second.from_cache { " from the cache" } else { " from the network" },
                        crate::app::ms_since(t1),
                        rdil_net::cache::count(),
                        rdil_net::cache::size() / 1024
                    ));
                });
            });
        });
    }
    }; rdil_net::get(s.cx(), &url, dil_cb0) };
}

/// C++: `app::clear_cache`, for Fetch (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn clear_cache(s: &mut crate::fetch::FetchNative<'_>) {
    crate::app::use_cache(s.cx());
    rdil_net::cache::clear();
    s.set_mr_outcome("the cache is empty".to_string());
}

/// C++: `app::stream_rows`, for Fetch (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn stream_rows(s: &mut crate::fetch::FetchNative<'_>) {
    crate::app::more_begin(s);
    s.set_mr_rows(0);
    let mut screen = s.me();
    let mut r = rdil_net::Request::new(rdil_net::Method::Get, s.stream_url());
    // The rows reach `each` with no context, so what the screen shows of them goes through
    // shared numbers the request's progress (on the frame thread) puts on the screen.
    let count = std::sync::Arc::new(std::sync::atomic::AtomicI32::new(0));
    let last = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let rows = {
        let (count, last) = (count.clone(), last.clone());
        rdil_net::stream_elements(&mut r, "", move |row: rdil_json::Value| {
            let n = count.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            if n % 250 == 0 {
                *last.lock().unwrap_or_else(|p| p.into_inner()) = row["title"].to_string_or("");
            }
            true
        }, rdil_json::Options::default())
    };
    {
        let (count, last) = (count.clone(), last.clone());
        r.on_progress = Some(rdil_net::progress_handler(move |cx: &mut rdil_ui::Cx, _: &rdil_net::Progress| {
            let n = count.load(std::sync::atomic::Ordering::Relaxed);
            let l = last.lock().unwrap_or_else(|p| p.into_inner()).clone();
            screen.with(cx, move |screen| {
                screen.set_mr_rows(n - n % 250);
                if !l.is_empty() {
                    screen.set_mr_last_row(l);
                }
            });
        }));
    }
    let mut t0: i64 = crate::app::now_us();
    let _ = { let dil_cb0 = {
        let (count, rows) = (count.clone(), rows.clone());
        move |cx: &mut rdil_ui::Cx, done: &rdil_net::Response| {
        let done = done.clone();
        screen.with(cx, move |screen| {
            screen.set_mr_busy(false);
            let n = count.load(std::sync::atomic::Ordering::Relaxed);
            screen.set_mr_rows(n);
            let mut st = rows.lock().unwrap_or_else(|p| p.into_inner());
            if done.ok() && !st.finish() {
                screen.set_mr_outcome(format!("not JSON: {}", st.error().summary()));
                return;
            }
            screen.set_mr_outcome(format!("{}, {} rows in {} ms, never more than one of them in memory", done.summary(), n, crate::app::ms_since(t0)));
        });
    }
    }; rdil_net::send(s.cx(), r.clone(), dil_cb0) };
}

/// C++: `app::proxy_get`, for Fetch (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn proxy_get(s: &mut crate::fetch::FetchNative<'_>) {
    crate::app::more_begin(s);
    let mut screen = s.me();
    rdil_net::proxyauth::set_proxy_credentials(s.proxy_addr(), s.proxy_user(), s.proxy_password());
    { let dil_cb0 = move |cx: &mut rdil_ui::Cx, c: &rdil_net::proxyauth::ProxyChallenge| {
        let c = c.clone();
        screen.with(cx, move |screen| {
            let mut asked: String = String::new();
            for scheme in c.schemes.iter() {
                asked.push_str((format!("{}{}", (if asked.is_empty() { "" } else { ", " }), scheme)).as_str());
            }
            screen.set_mr_last_row(format!("the proxy {} asked for {}{}", &c.proxy, &asked, (if c.refused { ", and refused what it was given" } else { "" })));
        });
    }; rdil_net::proxyauth::on_proxy_auth_required(s.cx(), dil_cb0) };
    let mut r = rdil_net::Request::new(rdil_net::Method::Get, s.get_url());
    r.proxy = s.proxy_addr().to_string();
    let _ = { let dil_cb0 = move |cx: &mut rdil_ui::Cx, done: &rdil_net::Response| {
        let done = done.clone();
        screen.with(cx, move |screen| {
            screen.set_mr_busy(false);
            screen.set_mr_outcome(format!("through the proxy: {}", done.summary().as_str()));
        });
    }; rdil_net::send(s.cx(), r.clone(), dil_cb0) };
}

// C++: the global `app::state` (dil2rdil). Borrowed for one expression at a time:
// `crate::app::STATE.with_borrow_mut(|state| ..)`.
thread_local! {
    pub static STATE: std::cell::RefCell<crate::app::State> = std::cell::RefCell::new(crate::app::State::default());
}

/// C++: `app::::deck` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn deck(cx: &mut rdil_ui::Cx) -> rdil_ui::model::AppRows<'_, crate::fetch::Slide> {
    thread_local! {
        static M: rdil_ui::model::AppModelSlot<crate::fetch::Slide> = const { std::cell::Cell::new(None) };
    }
    return rdil_ui::model::app_model(cx, &M);
}

/// C++: `app::slides` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn slides(cx: &mut rdil_ui::Cx) -> Option<rdil_ui::model::ModelId<crate::fetch::Slide>> {
    return crate::app::deck(cx).id();
}

/// C++: `app::fill_slides` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn fill_slides(cx: &mut rdil_ui::Cx, slideshow: &rdil_json::Value) -> i32 {
    let mut rows: Vec<crate::fetch::Slide> = Vec::new();
    rows.reserve((slideshow["slides"]).size());
    for s in slideshow["slides"].elements() {
        let mut row = crate::fetch::Slide::default();
        row.title = s["title"].to_string_or("");
        row.kind = s["type"].to_string_or("-");
        // "items" is in some of httpbin's slides and not in others, which is the ordinary
        // shape of an API: a member that is not there reads as nothing rather than as a
        // mistake to check for.
        for item in s["items"].elements() {
            if !row.detail.is_empty() {
                row.detail.push_str("  -  ");
            }
            row.detail.push_str(&item.to_string_or(""));
        }
        rows.push(row);
    }
    let mut n: i32 = (rows.len()) as i32;
    crate::app::deck(cx).assign(rows);
    return n;
}

/// C++: `app::clear_slides` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn clear_slides(cx: &mut rdil_ui::Cx) {
    crate::app::deck(cx).clear();
}
