//! DIL's tests/net-http/cache_dtest.cpp: the HTTP cache, over the route
//! server in `rdil_test_net_http::fake2`. Each test writes the server it needs and counts
//! how often the server was actually asked, which is the only honest way to tell a cache
//! hit from a fast network. DIL's build/net2-cache is target/net-http-work/net2-cache.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-net-http/cache

use rdil_net::cookies::Jar;
use rdil_net::{cache, CacheMode, Error, Headers, Method, Request, Response};
use rdil_test::{compare, expect2, rdil_test, rdil_test_main, verify};
use rdil_test_net_http::{cx, fake2, work_dir};
use rdil_ui::Cx;
use std::path::PathBuf;

fn base() -> PathBuf {
    let d = work_dir().join("net2-cache");
    let _ = std::fs::create_dir_all(&d);
    d
}

fn store() -> String {
    base().join("store").to_string_lossy().into_owned()
}

fn fresh_cache_with(cx: &Cx, max_bytes: i64, max_entry: i64) {
    cache::enable(cx, &cache::Options { dir: store(), max_bytes, max_entry });
    cache::clear();
    fake2::reset();
}

fn fresh_cache(cx: &Cx) {
    fresh_cache_with(cx, 50 << 20, 8 << 20);
}

fn get_with(cx: &mut Cx, path: &str, mode: CacheMode, extra: &Headers) -> Response {
    let mut r = Request::new(Method::Get, &format!("https://cache.test{path}"));
    r.cache_mode = mode;
    for h in extra.iter() {
        r.headers.set(&h.name, &h.value);
    }
    fake2::fetch(cx, &r)
}

fn get_(cx: &mut Cx, path: &str) -> Response {
    get_with(cx, path, CacheMode::Default, &Headers::default())
}

/// A server whose answer carries these headers and says `body`; it answers 304 to a
/// matching If-None-Match when it has an ETag.
fn serve(path: &str, body: &str, headers: Headers) {
    let body = body.as_bytes().to_vec();
    fake2::on(path, move |r, out| {
        let etag = headers.value("ETag");
        if !etag.is_empty() && r.headers.value("If-None-Match") == etag {
            out.status = 304;
            out.status_text = "Not Modified".into();
            out.headers.set("ETag", &etag);
            out.headers.set("X-Refreshed", "yes");
            return;
        }
        out.status = 200;
        out.headers = headers.clone();
        out.body = body.clone();
    });
}

fn hdrs(list: &[(&str, &str)]) -> Headers {
    let mut h = Headers::default();
    for (n, v) in list {
        h.add(n, v);
    }
    h
}

fn text(r: &Response) -> String {
    String::from_utf8_lossy(&r.body).into_owned()
}

/// "Wed, 21 Oct 2037 07:28:00 GMT" for unix seconds.
fn http_date(t: i64) -> String {
    let (days, secs) = (t.div_euclid(86400), t.rem_euclid(86400));
    // civil from days (Howard Hinnant's)
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    let wd = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][days.rem_euclid(7) as usize];
    let mon = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][(m - 1) as usize];
    format!("{wd}, {d:02} {mon} {y} {:02}:{:02}:{:02} GMT", secs / 3600, secs / 60 % 60, secs % 60)
}

fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

rdil_test!(Cache, max_age_is_served_without_asking, {
    let mut cx = cx();
    let cx = &mut cx;
    fresh_cache(cx);
    serve("/a", "alpha", hdrs(&[("Cache-Control", "max-age=60")]));
    let one = get_(cx, "/a");
    verify!(one.ok());
    verify!(!one.from_cache);
    compare!(fake2::hits(), 1);
    let two = get_(cx, "/a");
    verify!(two.ok());
    verify!(two.from_cache);
    verify!(!two.revalidated);
    compare!(text(&two), "alpha");
    compare!(fake2::hits(), 1); // the server was not asked again
    verify!(two.headers.has("Age"));
    compare!(cache::count(), 1);
});

rdil_test!(Cache, an_upstream_age_counts_against_max_age, {
    let mut cx = cx();
    let cx = &mut cx;
    fresh_cache(cx);
    serve("/aged", "young", hdrs(&[("Cache-Control", "max-age=60"), ("Age", "50")]));
    serve("/old", "stale", hdrs(&[("Cache-Control", "max-age=60"), ("Age", "100")]));
    verify!(get_(cx, "/aged").ok());
    let young = get_(cx, "/aged");
    verify!(young.from_cache);
    compare!(fake2::hits(), 1);
    verify!(young.headers.value("Age").parse::<i64>().unwrap_or(0) >= 50);
    verify!(get_(cx, "/old").ok());
    let again = get_(cx, "/old");
    verify!(again.ok());
    verify!(!again.from_cache);
    compare!(fake2::hits(), 3);
});

rdil_test!(Cache, expires_without_a_date_counts_from_arrival, {
    let mut cx = cx();
    let cx = &mut cx;
    fresh_cache(cx);
    let when = http_date(now_secs() + 3600);
    serve("/x", "expiring", hdrs(&[("Expires", &when)]));
    verify!(get_(cx, "/x").ok());
    let two = get_(cx, "/x");
    verify!(two.from_cache);
    compare!(text(&two), "expiring");
    compare!(fake2::hits(), 1);
});

rdil_test!(Cache, etag_revalidation, {
    let mut cx = cx();
    let cx = &mut cx;
    fresh_cache(cx);
    serve("/e", "etagged", hdrs(&[("Cache-Control", "no-cache"), ("ETag", "\"v1\"")]));
    verify!(get_(cx, "/e").ok());
    let again = get_(cx, "/e");
    compare!(fake2::hits(), 2); // no-cache: always asked
    compare!(fake2::last().headers.value("If-None-Match"), "\"v1\"");
    compare!(again.status, 200); // the app sees the stored 200, not the 304
    verify!(again.from_cache && again.revalidated);
    compare!(text(&again), "etagged");
    compare!(again.header("X-Refreshed"), "yes"); // the 304's headers folded in
});

rdil_test!(Cache, a_revalidated_answer_starts_its_age_again, {
    let mut cx = cx();
    let cx = &mut cx;
    fresh_cache(cx);
    serve("/r", "again", hdrs(&[("Cache-Control", "max-age=60"), ("ETag", "\"v1\""), ("Age", "100")]));
    verify!(get_(cx, "/r").ok());
    let second = get_(cx, "/r");
    verify!(second.from_cache && second.revalidated);
    compare!(fake2::hits(), 2);
    let third = get_(cx, "/r");
    verify!(third.from_cache);
    verify!(!third.revalidated);
    compare!(fake2::hits(), 2);
});

rdil_test!(Cache, last_modified_heuristic_and_revalidation, {
    let mut cx = cx();
    let cx = &mut cx;
    fresh_cache(cx);
    serve("/lm", "old news", hdrs(&[("Date", "Wed, 30 Sep 2026 10:00:00 GMT"), ("Last-Modified", "Sun, 20 Sep 2026 10:00:00 GMT")]));
    verify!(get_(cx, "/lm").ok());
    let r = get_(cx, "/lm");
    verify!(r.ok());
    verify!(r.from_cache || fake2::last().headers.has("If-Modified-Since"));
});

rdil_test!(Cache, no_store_is_not_kept, {
    let mut cx = cx();
    let cx = &mut cx;
    fresh_cache(cx);
    serve("/ns", "secret", hdrs(&[("Cache-Control", "no-store, max-age=60")]));
    get_(cx, "/ns");
    get_(cx, "/ns");
    compare!(fake2::hits(), 2);
    compare!(cache::count(), 0);
});

rdil_test!(Cache, nothing_to_reuse_is_not_kept, {
    let mut cx = cx();
    let cx = &mut cx;
    fresh_cache(cx);
    serve("/plain", "no headers at all", Headers::default());
    get_(cx, "/plain");
    compare!(cache::count(), 0);
});

rdil_test!(Cache, vary, {
    let mut cx = cx();
    let cx = &mut cx;
    fresh_cache(cx);
    fake2::on("/v", |r, out| {
        out.status = 200;
        out.headers.set("Cache-Control", "max-age=60");
        out.headers.set("Vary", "Accept-Language");
        out.body = format!("lang={}", r.headers.value("Accept-Language")).into_bytes();
    });
    let en = hdrs(&[("Accept-Language", "en")]);
    compare!(text(&get_with(cx, "/v", CacheMode::Default, &en)), "lang=en");
    compare!(text(&get_with(cx, "/v", CacheMode::Default, &en)), "lang=en");
    compare!(fake2::hits(), 1);
    let pt = get_with(cx, "/v", CacheMode::Default, &hdrs(&[("Accept-Language", "pt")]));
    compare!(text(&pt), "lang=pt");
    verify!(!pt.from_cache);
    compare!(fake2::hits(), 2);
});

rdil_test!(Cache, modes, {
    let mut cx = cx();
    let cx = &mut cx;
    fresh_cache(cx);
    serve("/m", "stale soon", hdrs(&[("Cache-Control", "max-age=0")])); // stale at once, no validator
    get_(cx, "/m");
    compare!(cache::count(), 0);
    serve("/m2", "keep me", hdrs(&[("Cache-Control", "max-age=0"), ("ETag", "\"k\"")]));
    get_(cx, "/m2");
    compare!(cache::count(), 1);
    let before = fake2::hits();
    let none = Headers::default();
    let prefer = get_with(cx, "/m2", CacheMode::PreferCache, &none);
    verify!(prefer.from_cache);
    compare!(text(&prefer), "keep me");
    compare!(fake2::hits(), before); // stale, and not asked
    let only = get_with(cx, "/m2", CacheMode::CacheOnly, &none);
    verify!(only.from_cache);
    compare!(fake2::hits(), before);
    let missing = get_with(cx, "/never", CacheMode::CacheOnly, &none);
    compare!(missing.error, Error::Offline);
    compare!(fake2::hits(), before);
    serve("/n", "net", hdrs(&[("Cache-Control", "max-age=60")]));
    get_with(cx, "/n", CacheMode::NetworkOnly, &none);
    get_with(cx, "/n", CacheMode::NetworkOnly, &none);
    compare!(fake2::hits(), before + 2); // always the network...
    verify!(get_(cx, "/n").from_cache); // ...but what it fetched was stored
    compare!(fake2::hits(), before + 2);
    get_with(cx, "/n", CacheMode::NoStore, &none);
    compare!(fake2::hits(), before + 3);
});

rdil_test!(Cache, request_no_cache_asks, {
    let mut cx = cx();
    let cx = &mut cx;
    fresh_cache(cx);
    serve("/r", "fresh", hdrs(&[("Cache-Control", "max-age=60"), ("ETag", "\"r\"")]));
    get_(cx, "/r");
    let again = get_with(cx, "/r", CacheMode::Default, &hdrs(&[("Cache-Control", "no-cache")]));
    compare!(fake2::hits(), 2);
    verify!(again.revalidated);
});

rdil_test!(Cache, unsafe_method_invalidates, {
    let mut cx = cx();
    let cx = &mut cx;
    fresh_cache(cx);
    serve("/item", "v1", hdrs(&[("Cache-Control", "max-age=60")]));
    fake2::on("/item-post", |_, out| {
        out.status = 201;
        out.headers.set("Location", "/item");
    });
    get_(cx, "/item");
    compare!(cache::count(), 1);
    let mut post = Request::new(Method::Post, "https://cache.test/item-post");
    post.body = b"x".to_vec();
    fake2::fetch(cx, &post);
    compare!(cache::count(), 0); // Location: /item, same origin, gone
    verify!(!get_(cx, "/item").from_cache);
});

rdil_test!(Cache, streamed_requests, {
    let mut cx = cx();
    let cx = &mut cx;
    fresh_cache(cx);
    serve("/file", &"z".repeat(5000), hdrs(&[("Cache-Control", "max-age=60")]));
    let path = base().join("downloaded.bin");
    let _ = std::fs::remove_file(&path);
    let mut d = Request::new(Method::Get, "https://cache.test/file");
    d.download_to = path.to_string_lossy().into_owned();
    verify!(fake2::fetch(cx, &d).ok());
    compare!(cache::count(), 1); // stored although it went to a file
    let _ = std::fs::remove_file(&path);
    let again = fake2::fetch(cx, &d);
    verify!(again.from_cache);
    compare!(fake2::hits(), 1);
    compare!(std::fs::metadata(&path).map_or(0, |m| m.len()), 5000); // and the cache wrote the file
});

rdil_test!(Cache, too_big_is_not_kept, {
    let mut cx = cx();
    let cx = &mut cx;
    fresh_cache_with(cx, 50 << 20, 1000);
    serve("/big", &"b".repeat(2000), hdrs(&[("Cache-Control", "max-age=60")]));
    verify!(get_(cx, "/big").ok());
    compare!(cache::count(), 0);
});

rdil_test!(Cache, eviction_keeps_it_under_max_bytes, {
    let mut cx = cx();
    let cx = &mut cx;
    fresh_cache_with(cx, 3000, 8 << 20); // room for two ~1 KB entries
    for p in ["/1", "/2", "/3"] {
        serve(p, &"x".repeat(1000), hdrs(&[("Cache-Control", "max-age=60")]));
    }
    get_(cx, "/1");
    get_(cx, "/2");
    get_(cx, "/3");
    verify!(cache::size() <= 3000);
    compare!(cache::count(), 2);
    let hits = fake2::hits();
    verify!(get_(cx, "/3").from_cache); // the newest survived
    compare!(fake2::hits(), hits);
});

rdil_test!(Cache, one_big_entry_evicts_several, {
    let mut cx = cx();
    let cx = &mut cx;
    fresh_cache_with(cx, 3000, 8 << 20);
    for p in ["/s1", "/s2", "/s3", "/s4"] {
        serve(p, &"s".repeat(600), hdrs(&[("Cache-Control", "max-age=60")]));
        get_(cx, p);
    }
    compare!(cache::count(), 4);
    serve("/big", &"b".repeat(2000), hdrs(&[("Cache-Control", "max-age=60")]));
    get_(cx, "/big");
    verify!(cache::size() <= 3000);
    compare!(cache::count(), 2);
    let hits = fake2::hits();
    verify!(get_(cx, "/big").from_cache);
    compare!(fake2::hits(), hits);
});

rdil_test!(Cache, survives_being_enabled_again, {
    let mut cx = cx();
    let cx = &mut cx;
    fresh_cache(cx);
    serve("/keep", "kept", hdrs(&[("Cache-Control", "max-age=600")]));
    get_(cx, "/keep");
    cache::enable(cx, &cache::Options { dir: store(), ..Default::default() }); // what a restart does
    compare!(cache::count(), 1);
    verify!(get_(cx, "/keep").from_cache);
    verify!(cache::remove("https://cache.test/keep"));
    compare!(cache::count(), 0);
});

rdil_test!(Cache, set_cookie_is_not_replayed, {
    let mut cx = cx();
    let cx = &mut cx;
    fresh_cache(cx);
    let jar = Jar::make(cx, "");
    fake2::on("/c", |_, out| {
        out.status = 200;
        out.headers.set("Cache-Control", "max-age=60");
        out.headers.add("Set-Cookie", "c=1");
        out.body = b"with a cookie".to_vec();
    });
    let mut r = Request::new(Method::Get, "https://cache.test/c");
    r.cookie_jar = Some(jar.clone());
    fake2::fetch(cx, &r);
    compare!(jar.count(), 1);
    jar.clear();
    let again = fake2::fetch(cx, &r);
    verify!(again.from_cache);
    verify!(!again.headers.has("Set-Cookie"));
    compare!(jar.count(), 0);
});

rdil_test!(Cache, off_is_off, {
    let mut cx = cx();
    let cx = &mut cx;
    fresh_cache(cx);
    serve("/off", "x", hdrs(&[("Cache-Control", "max-age=60")]));
    rdil_net::detail::set_cache_hooks(None); // as if cache::enable() had never been called
    get_(cx, "/off");
    get_(cx, "/off");
    compare!(fake2::hits(), 2);
});

rdil_test!(Cache, a_utf8_directory_works, {
    let mut cx = cx();
    let cx = &mut cx;
    let dir = base().join("caf\u{e9}-\u{20ac}").to_string_lossy().into_owned();
    cache::enable(cx, &cache::Options { dir: dir.clone(), ..Default::default() });
    cache::clear();
    fake2::reset();
    verify!(cache::enabled());
    compare!(cache::directory(), dir.clone()); // not the last directory, kept on a failure
    serve("/u", "unicode", hdrs(&[("Cache-Control", "max-age=600")]));
    get_(cx, "/u");
    verify!(get_(cx, "/u").from_cache);
    compare!(fake2::hits(), 1);
    // In the directory named, not one spelled from its bytes in the code page.
    let entries = std::fs::read_dir(&dir).map_or(0, |rd| rd.flatten().filter(|f| f.path().extension().is_some_and(|e| e == "dhc")).count());
    compare!(entries, 1);
    cache::enable(cx, &cache::Options { dir: dir.clone(), ..Default::default() }); // read back from the directory
    compare!(cache::count(), 1);
    cache::clear();
    compare!(cache::count(), 0);
});

rdil_test!(Cache, enabling_in_a_shared_directory_keeps_other_files, {
    let mut cx = cx();
    let cx = &mut cx;
    let dir = base().join("shared");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let theirs = ["notes.tmpl", "draft.tmp", "0123456789abcdef.dhc.tmpx"];
    for n in theirs {
        let _ = std::fs::write(dir.join(n), "the app's own");
    }
    let old = dir.join("0123456789abcdef.dhc.tmp7");
    let _ = std::fs::write(&old, "a write cut short");
    // Cut short a while ago: a leftover younger than a minute may be another process's
    // write in flight, and is kept.
    if let Ok(f) = std::fs::File::options().write(true).open(&old) {
        let _ = f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(300));
    }
    let _ = std::fs::write(dir.join("0123456789abcdef.dhc.tmp8"), "a write in flight");
    cache::enable(cx, &cache::Options { dir: dir.to_string_lossy().into_owned(), ..Default::default() });
    verify!(cache::enabled());
    for n in theirs {
        expect2!(dir.join(n).exists(), format!("{n} is not the cache's: kept"));
    }
    expect2!(!old.exists(), "the cache's own leftover: cleared");
    expect2!(dir.join("0123456789abcdef.dhc.tmp8").exists(), "a young one may be in flight: kept");
    fresh_cache(cx); // back to the directory the other tests use
    let _ = std::fs::remove_dir_all(&dir);
});

rdil_test!(Cache, an_unusable_directory_turns_it_off, {
    let mut cx = cx();
    let cx = &mut cx;
    fresh_cache(cx);
    serve("/off2", "x", hdrs(&[("Cache-Control", "max-age=60")]));
    let file = base().join("a-file");
    let _ = std::fs::write(&file, "");
    cache::enable(cx, &cache::Options { dir: file.join("below").to_string_lossy().into_owned(), ..Default::default() }); // under a file
    verify!(!cache::enabled());
    compare!(cache::directory(), "");
    get_(cx, "/off2");
    get_(cx, "/off2");
    compare!(fake2::hits(), 2);
    compare!(cache::count(), 0);
    let _ = std::fs::remove_file(&file);
});

rdil_test_main!();
