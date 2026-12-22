//! DIL's tests/net-req/req_unit_dtest.cpp: req_test.req compiled by rdilc into Rust
//! (the generated structs in `req`), driven against the fake backend: descriptors, build,
//! sending, blocking, the registry, the JSON results, bodies, files and progress.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-net-req/req_unit

use rdil_core::PostHost;
use rdil_net::fake;
use rdil_net::req::{self as rq, Failure};
use rdil_net::{Method, Request};
use rdil_test::{expect2, rdil_test, rdil_test_main};
use rdil_test_net_req::{app, req};
use rdil_ui::Cx;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

fn check(ok: bool, what: &str) {
    expect2!(ok, what);
}

fn check_eq(got: &str, want: &str, what: &str) {
    expect2!(got == want, format!("{what}: wanted \"{want}\", got \"{got}\""));
}

fn check_n(got: i64, want: i64, what: &str) {
    expect2!(got == want, format!("{what}: wanted {want}, got {got}"));
}

fn work_dir() -> String {
    let d = std::env::temp_dir().join("rdil-req-unit-dtest");
    let _ = std::fs::create_dir_all(&d);
    d.to_string_lossy().replace('\\', "/")
}

fn write_file(name: &str, bytes: &[u8]) -> String {
    let path = format!("{}/{name}", work_dir());
    let _ = std::fs::write(&path, bytes);
    path
}

fn file_size(path: &str) -> i64 {
    std::fs::metadata(path).map_or(-1, |m| m.len() as i64)
}

fn cx() -> Cx {
    fake::install();
    let mut cx = Cx::new();
    cx.posted().set_wake(|| {});
    let cache = format!("{}/cache", work_dir());
    let _ = std::fs::create_dir_all(&cache);
    rdil_ui::screen::platform::set_cache_dir(&mut cx, &cache);
    rdil_test_net_req::dil_init_modules(&mut cx);
    cx
}

fn pump_until(cx: &mut Cx, done: &Rc<RefCell<bool>>, ms: u64) -> bool {
    let t0 = Instant::now();
    while !*done.borrow() && t0.elapsed() < Duration::from_millis(ms) {
        rdil_net::pump(cx);
        std::thread::sleep(Duration::from_millis(1));
    }
    *done.borrow()
}

/// Sends one and waits for its handler.
macro_rules! fetch {
    ($cx:expr, $r:expr, $T:ty) => {{
        let out: Rc<RefCell<Option<$T>>> = Rc::default();
        let done = Rc::new(RefCell::new(false));
        let (o2, d2) = (out.clone(), done.clone());
        $r.send($cx, move |_, res| {
            *o2.borrow_mut() = Some(res.clone());
            *d2.borrow_mut() = true;
        }, None);
        check(pump_until($cx, &done, 8000), "a request never came back");
        let got = out.borrow_mut().take().unwrap_or_default();
        got
    }};
}

fn built(r: Result<Request, (Failure, String)>) -> Request {
    r.unwrap_or_default()
}

fn body(r: &Request) -> String {
    String::from_utf8_lossy(&r.body).into_owned()
}

fn seen_url() -> String {
    fake::seen().url
}

fn seen_header(n: &str) -> String {
    fake::seen().headers.value(n)
}

fn seen_body() -> String {
    String::from_utf8_lossy(&fake::seen().body).into_owned()
}

fn seen_requests() -> i64 {
    fake::seen().requests as i64
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

rdil_test!(ReqUnit, descriptors, {
    let d = req::GetOk::descriptor();
    check_eq(d.id, "ok", "the id is the registry key");
    check_eq(d.name, "GetOk", "the name is the block's");
    check_eq(d.base, "http://fake.invalid/", "base came through `use`");
    check_eq(d.url, "ok", "url is the block's own");
    check(d.sendable(), "a block with a url is sendable");
    check_n(d.connect_timeout_ms as i64, 1500, "the connect timeout came through `use`");
    check_n(d.read_timeout_ms as i64, 2500, "the read timeout came through `use`");
    check(!d.use_cookies, "`cookies off` came through `use`");
    check(d.tls_cleartext, "`tls cleartext on` came through `use`");
    check(d.result == rq::ResultKind::Text, "`result string`");
    let bag = rq::Bag::new(d);
    let apply = bag.index_of("Apply-X");
    check(apply.is_some(), "Apply-X is a field of GetOk");
    check_eq(d.fields[apply.unwrap_or(0)].def.unwrap_or(""), "mine", "GetOk's own Apply-X beats Common's");
    check(d.fields.windows(2).all(|w| w[0].name < w[1].name), "the field table is sorted by name");
    check(!req::Common::descriptor().sendable(), "Common declares no url");
    let rel = req::Relaxed::descriptor();
    let nd = rq::Bag::new(rel).index_of("NoDefault");
    check(nd.is_some(), "NoDefault reached Relaxed");
    let nd = nd.unwrap_or(0);
    check(!rel.fields[nd].required, "a `use`d required field with a default is not required");
    check_eq(rel.fields[nd].def.unwrap_or(""), "filled in", "and the default is the reusing block's");
    let r = req::Required::descriptor();
    check(rq::Bag::new(r).index_of("NoDefault").is_some_and(|i| r.fields[i].required), "...while in Required itself it still is");
    check(rq::Bag::new(req::HeadersOnly::descriptor()).index_of("NoDefault").is_some(), "`use headers` brought the header");
    check(rq::Bag::new(req::HeadersOnly::descriptor()).index_of("Also").is_none(), "`use headers` left the param behind");
    check(rq::Bag::new(req::ParamsOnly::descriptor()).index_of("Also").is_some(), "`use params` brought the param");
    check(rq::Bag::new(req::ParamsOnly::descriptor()).index_of("NoDefault").is_none(), "`use params` left the header behind");
    let mut g = req::GetOk::new();
    g.set_Apply_X("x").set_key("k").set_Mode(7);
    check(true, "set_Apply_X(), set_key() and set_Mode() compile and chain");
});

rdil_test!(ReqUnit, build, {
    {
        let r = req::GetOk::new();
        let b = built(r.build());
        check_eq(&b.url, "http://fake.invalid/ok", "base and url are joined");
        check_eq(&b.headers.value("Accept"), "application/json", "a default is sent");
        check_eq(&b.headers.value("Apply-X"), "mine", "the own default, not the reused one");
        check_eq(&b.headers.value("Mode"), "4", "an int default goes out as text");
        check(b.method == Method::Get, "GET is the default verb");
        check_n(b.connect_timeout_ms as i64, 1500, "the timeout reached the Request");
        check(!b.use_cookies, "`cookies off` reached the Request");
    }
    {
        let mut r = req::GetOk::new();
        r.set_Mode(42).set_Accept("text/plain");
        let b = built(r.build());
        check_eq(&b.headers.value("Mode"), "42", "a set value beats the default");
        check_eq(&b.headers.value("Accept"), "text/plain", "...for a string too");
    }
    {
        let mut q = req::Query::new();
        q.set_q("a b");
        let b = built(q.build());
        check(b.url.contains("q=a%20b"), "a query value is escaped");
        check(b.url.contains("page=1"), "an int default");
        check(b.url.contains("ratio=0.5"), "a real default");
        check(b.url.contains("verbose=false"), "a bool default is false");
        check(b.url.contains("tag=red"), "a list default, first value");
        check(b.url.contains("tag=green"), "...and the second");
        check(!b.url.contains("opt="), "`: null` is left out when unset");
        q.set_verbose(true).set_ratio(0.25).set_page(3);
        q.set_tag(vec!["one".into(), "two".into(), "three".into()]);
        q.set_opt("here");
        let again = built(q.build());
        check(again.url.contains("verbose=true"), "a bool set to true");
        check(again.url.contains("page=3"), "an int that was set");
        check(again.url.contains("ratio=0.25"), "a real that was set");
        check(again.url.contains("tag=one"), "a list that was set");
        check(again.url.contains("tag=three"), "...to the end");
        check(!again.url.contains("tag=red"), "the default list is gone");
        check(again.url.contains("opt=here"), "`: null` set is sent");
    }
    {
        let mut p = req::Person::new();
        match p.build() {
            Err((why, message)) => {
                check(why == Failure::MissingField, "a required field that was never set");
                check(message.contains("Number"), "...and the message names it");
            }
            Ok(_) => check(false, "a required field that was never set"),
        }
        p.set_Number("12/24");
        let r = p.build();
        check(r.is_ok(), "once it is set, it builds");
        check_eq(&built(r).url, "http://fake.invalid/people/12%2F24/person", "{Number} is escaped and {id} is the builtin");
    }
    {
        let mut r = req::RawBase::new();
        r.set_Root("http://fake.invalid:8080/calibre%20lib");
        check_eq(&built(r.build()).url, "http://fake.invalid:8080/calibre%20lib/ajax/a%20b%2Fc", "a raw param goes in as given, an ordinary one beside it is escaped");
        r.set_Root("http://fake.invalid\r\nX-Injected: yes");
        check(matches!(r.build(), Err((Failure::BadUrl, _))), "a raw value with a CR LF is refused");
        r.set_Root("http://fake.invalid/a b");
        check(matches!(r.build(), Err((Failure::BadUrl, _))), "...and one with a space");
    }
    {
        let mut q = req::Query::new();
        q.set_q("x").set_ratio(0.1);
        let b = built(q.build());
        check(b.url.contains("ratio=0.1") && !b.url.contains("ratio=0.10"), "0.1 is sent as 0.1");
        q.set_ratio(0.1 + 0.2);
        check(built(q.build()).url.contains("ratio=0.30000000000000004"), "0.1 + 0.2 still round-trips (17 digits)");
    }
    {
        let j = req::PostJsonTyped::new();
        check_eq(&built(j.build()).headers.value("Content-Type"), "application/vnd.api+json", "`body json type` is sent");
        let f = req::PostFormTyped::new();
        let form = built(f.build());
        check_eq(&form.headers.value("Content-Type"), "application/x-www-form-urlencoded; charset=utf-8", "`body form type` is sent");
        check(body(&form).contains("q=a"), "...and the form is still written");
        let m = req::PostMultiTyped::new();
        let mct = built(m.build()).headers.value("Content-Type");
        check(mct.starts_with("multipart/related; boundary=") && mct.len() > 28, "`body multipart type` keeps the boundary the parts were written with");
    }
    {
        let mut p = req::PostThing::new();
        p.set_name("Ada");
        let b = built(p.build());
        check(b.method == Method::Post, "`verb post`");
        check_eq(&b.headers.value("Content-Type"), "application/x-www-form-urlencoded", "post params are a form");
        check(body(&b).contains("name=Ada"), "the name went into the body");
        check(body(&b).contains("age=7"), "and the int default with it");
        check(!b.url.contains('?'), "a post param is not in the query");
    }
    {
        let mut a = req::Authed::new();
        a.set_Token("sekrit");
        let b = built(a.build());
        check_eq(&b.headers.value("Authorization"), "Bearer sekrit", "{Token} reached the bearer");
        check_eq(&b.headers.value("User-Agent"), "dil-req-test/1.0", "`agent`");
        check(!b.url.contains("Token"), "an interpolation-only param is nowhere on the wire");
    }
    {
        let mut a = req::DigestAuthed::new();
        a.set_Token("secret");
        let b = built(a.build());
        check(b.auth_scheme == rdil_net::AuthScheme::Digest, "`auth digest`");
        check_eq(&b.auth_user, "calibre", "the Digest user");
        check_eq(&b.auth_password, "secret", "{Token} reached the Digest password");
        check_eq(&b.headers.value("Authorization"), "", "Digest sends nothing until asked");
        check_n(b.first_byte_timeout_ms as i64, 600000, "`timeout first-byte`");
        check_n(b.stall_timeout_ms as i64, 60000, "`timeout stall`");
        check_n(b.read_timeout_ms as i64, 2500, "the read timeout is what `use` gave it");
        let y = req::AnyAuthed::new();
        let any = built(y.build());
        check(any.auth_scheme == rdil_net::AuthScheme::Any, "`auth any`");
        check_n(any.first_byte_timeout_ms as i64, 0, "an unset first-byte is 0");
        check_n(any.stall_timeout_ms as i64, 4000, "a stall alone");
    }
    {
        check(!built(req::NoRedirect::new().build()).follow_redirects, "`redirects off`");
        check_n(built(req::Redirected::new().build()).max_redirects as i64, 5, "`redirects 5`");
        check_n(built(req::Flaky::new().build()).retry.attempts as i64, 3, "`retry 3`");
    }
});

rdil_test!(ReqUnit, send, {
    let mut cx = cx();
    let cx = &mut cx;
    {
        fake::reset();
        let mut r = req::GetOk::new();
        r.set_key("abc");
        let got = fetch!(cx, r, req::GetOkResult);
        check(got.success, "200 is a success");
        check_n(got.status as i64, 200, "the status");
        check_eq(&got.text, "hello", "`result string` is the body");
        check_eq(&text(&got.body), "hello", "and the raw body is kept beside it");
        check_eq(&got.url, "http://fake.invalid/ok", "where it ended up");
        check_n(got.received, 5, "how much came back");
        check(got.total_ms >= 0, "how long it took");
        check_n(got.attempts as i64, 1, "one attempt");
        check(got.failure == Failure::None, "nothing went wrong");
        check_eq(&seen_header("Apply-X"), "mine", "the server saw the own default");
        check_eq(&seen_header("X-Api-Key"), "abc", "...and what `as key` set");
        check_eq(&seen_header("Accept"), "application/json", "...and the reused one");
    }
    {
        fake::reset();
        let r = req::GetBytes::new();
        let got = fetch!(cx, r, req::GetBytesResult);
        check_n(got.bytes.len() as i64, 2048, "`result bytearray` is the body's bytes");
        check(got.bytes.len() == got.body.len(), "the raw body is the same length");
    }
    {
        fake::reset();
        let r = req::Quiet::new();
        let got = fetch!(cx, r, req::QuietResult);
        check_n(got.text.len() as i64, 4096, "the payload is whole");
        check(got.body.is_empty(), "`discard body` means the raw body is not kept");
        check_n(got.received, 4096, "...and `received` still says how much arrived");
    }
    {
        fake::reset();
        let mut q = req::Query::new();
        q.set_q("hi").set_verbose(true);
        let _ = fetch!(cx, q, req::QueryResult);
        let url = seen_url();
        check(url.contains("q=hi"), "the server saw the query");
        check(url.contains("tag=red"), "...and the repeated list");
    }
    {
        fake::reset();
        let mut p = req::PostThing::new();
        p.set_name("Ada").set_age(36);
        let got = fetch!(cx, p, req::PostThingResult);
        check(got.text.contains("name=Ada"), "/echo sent the form back");
        check(got.text.contains("age=36"), "...with the value that was set");
        check_eq(&seen_body(), &got.text, "and it is what the server saw");
        check(got.sent > 0, "`sent` counted the body");
    }
    {
        fake::reset();
        let done = Rc::new(RefCell::new(false));
        let got: Rc<RefCell<req::PersonResult>> = Rc::default();
        let (d2, g2) = (done.clone(), got.clone());
        let p = req::Person::new();
        let h = p.send(cx, move |_, res| {
            *g2.borrow_mut() = res.clone();
            *d2.borrow_mut() = true;
        }, None);
        check(!h.valid(), "nothing went out, so the Handle names nothing");
        check_n(seen_requests(), 0, "the server was never asked");
        check(!*done.borrow(), "and the handler did not run inline");
        check(pump_until(cx, &done, 4000), "it ran on the next frame instead");
        let got = got.borrow();
        check(got.failure == Failure::MissingField, "Failure::MissingField");
        check(!got.success, "which is not a success");
        check(got.summary().contains("Number"), "summary() names the field");
    }
    {
        fake::reset();
        let got = fetch!(cx, req::NotFound::new(), req::NotFoundResult);
        check(!got.success, "a 404 is not a success");
        check_n(got.status as i64, 404, "but the status is there");
        check(got.failure == Failure::HttpStatus, "Failure::HttpStatus");
        check(got.summary().contains("404"), "summary() says which");
    }
    {
        fake::reset();
        let got = fetch!(cx, req::Flaky::new(), req::FlakyResult);
        check(got.success, "it worked in the end");
        check_eq(&got.text, "eventually", "with the body the third attempt sent");
        check_n(got.attempts as i64, 3, "after three attempts");
    }
    {
        fake::reset();
        let got = fetch!(cx, req::Redirected::new(), req::RedirectedResult);
        check(got.success, "it followed them");
        check_eq(&got.url, "http://fake.invalid/ok", "and ended up at /ok");
        fake::reset();
        let stayed = fetch!(cx, req::NoRedirect::new(), req::NoRedirectResult);
        check_n(stayed.status as i64, 302, "`redirects off` keeps the 302");
        check(stayed.failure == Failure::HttpStatus, "...which is not a 2xx");
    }
    {
        fake::reset();
        let got = fetch!(cx, req::Absolute::new(), req::AbsoluteResult);
        check(got.success, "an absolute url needs no base");
        check_eq(&seen_header("X-Two-Words"), "yes", "and its header, twice mangled, arrived");
    }
});

rdil_test!(ReqUnit, blocking, {
    let _cx = cx();
    fake::reset();
    let got = req::GetOk::new().send_blocking();
    check(got.success, "blocking: it worked");
    check_eq(&got.text, "hello", "blocking: the body");
    check_n(seen_requests(), 1, "blocking: the server was asked once");
    let bad = req::Person::new().send_blocking();
    check(bad.failure == Failure::MissingField, "blocking: a missing field fails at once");
    check_n(seen_requests(), 1, "blocking: and never goes out");
});

fn by_id(cx: &mut Cx, id: &str, headers: &[(&str, &str)], params: &[(&str, &str)]) -> rq::ReqResult {
    let out: Rc<RefCell<Option<rq::ReqResult>>> = Rc::default();
    let done = Rc::new(RefCell::new(false));
    let (o2, d2) = (out.clone(), done.clone());
    let h: rdil_net::Fields = headers.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
    let p: rdil_net::Fields = params.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
    rq::make_request(cx, id, &h, &p, move |_, res| {
        *o2.borrow_mut() = Some(res.clone());
        *d2.borrow_mut() = true;
    });
    check(pump_until(cx, &done, 4000), "make_request came back");
    let got = out.borrow_mut().take().unwrap_or_default();
    got
}

rdil_test!(ReqUnit, registry, {
    let mut cx = cx();
    let cx = &mut cx;
    check(rq::find_request("ok").is_some_and(|d| std::ptr::eq(d, req::GetOk::descriptor())), "an id finds its descriptor");
    check(rq::find_request("nosuchid").is_none(), "an id nothing declared finds nothing");
    fake::reset();
    let got = by_id(cx, "ok", &[("X-Api-Key", "from-the-map")], &[]);
    check(got.success, "make_request: it worked");
    check_eq(&text(&got.body), "hello", "make_request: the raw body is the payload");
    check_eq(&seen_header("X-Api-Key"), "from-the-map", "make_request: a declared header");
    check_eq(&seen_header("Apply-X"), "mine", "make_request: and the declared default");
    fake::reset();
    let got = by_id(cx, "ok", &[("X-Made-Up", "yes")], &[]);
    check(got.success, "an unknown header is not an error");
    check_eq(&seen_header("X-Made-Up"), "yes", "and it reached the server as it stands");
    fake::reset();
    let got = by_id(cx, "query", &[], &[("nosuchparam", "1")]);
    check(got.failure == Failure::UnknownField, "Failure::UnknownField");
    check_n(seen_requests(), 0, "and it never went out");
    check(got.message.contains("nosuchparam"), "the message names it");
    fake::reset();
    let got = by_id(cx, "query", &[], &[("q", "x"), ("page", "not a number")]);
    check(got.failure == Failure::BadField, "Failure::BadField");
    check_n(seen_requests(), 0, "and it never went out");
    for bad in ["99999999999999999999", "-99999999999999999999", " 5", "5 ", "+", ""] {
        fake::reset();
        let got = by_id(cx, "query", &[], &[("q", "x"), ("page", bad)]);
        expect2!(got.failure == Failure::BadField, format!("page \"{bad}\" is a bad field"));
        check_n(seen_requests(), 0, "and it never went out");
    }
    fake::reset();
    let got = by_id(cx, "query", &[], &[("q", "x"), ("ratio", " 0.5")]);
    check(got.failure == Failure::BadField, "ratio \" 0.5\" is a bad field");
    fake::reset();
    let got = by_id(cx, "query", &[], &[("q", "x"), ("page", "-9223372036854775808")]);
    check(got.success, "...and was taken");
    check(seen_url().contains("page=-9223372036854775808"), "...exactly as written");
    fake::reset();
    let got = by_id(cx, "query", &[("q", "x")], &[("q", "y")]);
    check(got.failure == Failure::UnknownField, "a param set as a header is refused");
    fake::reset();
    let got = by_id(cx, "nosuchid", &[], &[]);
    check(got.failure == Failure::NotSendable, "Failure::NotSendable");
    fake::reset();
    let got = by_id(cx, "common", &[], &[]);
    check(got.failure == Failure::NotSendable, "a block with no url cannot be sent");
    check_n(seen_requests(), 0, "and nothing went out");
    {
        fake::reset();
        let mut p = rq::prepare_request("person");
        check(p.valid(), "prepare_request found the id");
        p.set_param("Number", "9 9");
        check(p.failure() == Failure::None, "and took the value");
        let done = Rc::new(RefCell::new(false));
        let d2 = done.clone();
        rq::make_prepared(cx, &p, move |_, _| *d2.borrow_mut() = true);
        check(pump_until(cx, &done, 4000), "the prepared request came back");
        check(seen_url().contains("people/9%209/person"), "the interpolation and the escaping are the same either way");
        check(!rq::prepare_request("nosuchid").valid(), "prepare_request on an unknown id is not valid");
    }
    fake::reset();
    let got = rq::make_request_blocking("ok", &Vec::new(), &Vec::new());
    check(got.success, "make_request_blocking worked");
    check_eq(&text(&got.body), "hello", "and brought the body");
});

rdil_test!(ReqUnit, json_untyped, {
    let mut cx = cx();
    let res = fetch!(&mut cx, req::Raw::new(), req::RawResult);
    check(res.success, "the document arrived");
    check_eq(res.json["hello"].str(), "world", "a member of the document");
    check_n(res.json["n"].to_int(0), 7, "...and a number, as a number");
    check_n(res.json["deep"]["list"][0].to_int(0), 1, "nesting survives");
    check_eq(&res.json["nothing"]["at"]["all"].to_string_or("-"), "-", "and reading what is not there cannot fail");
    check(!res.body.is_empty(), "the raw body is kept beside the mapping");
});

rdil_test!(ReqUnit, json_object, {
    let mut cx = cx();
    let res = fetch!(&mut cx, req::GetPerson::new(), req::GetPersonResult);
    let p = &res.value;
    check(res.success, "the answer mapped");
    check_n(p.age, 42, "int (a field here: DIL's set_age() setter is a C++ matter)");
    check_eq(&p.name, "Ada", "string, into a plain field");
    check(p.score > 1.49 && p.score < 1.51, "real");
    check(p.active, "bool");
    check_eq(&p.nickname, "unset", "a `: null` member the answer does not have is left alone");
    check_n(p.rank, 9, "...and one with a default takes it");
    check_eq(&p.home.city, "Lisbon", "a nested object");
    check_eq(&p.home.zip, "1000-001", "...and its second member");
    check_n(p.tags.len() as i64, 2, "a list of objects");
    check_eq(&p.tags[0].name, "red", "an element's member, at a relative path");
    check_n(p.tags[1].weight, 2, "...and the second element's");
    check_n(p.words.len() as i64, 2, "list<string>");
    check_eq(&p.words[1], "two", "...in order");
    check(res.status == 200, "the facts are the ones every result carries");
    check(res.total_ms >= 0, "...including the timings");
});

rdil_test!(ReqUnit, json_lenient, {
    let mut cx = cx();
    let cx = &mut cx;
    let res = fetch!(cx, req::Loose::new(), req::LooseResult);
    check(res.success, "a server that quotes its numbers still maps");
    check_n(res.value.age, 42, "\"42\" as an int");
    check_eq(&res.value.name, "7", "7 as a string");
    check(res.value.score > 1.49 && res.value.score < 1.51, "\"1.5\" as a real");
    check(res.value.active, "1 as a bool");
    check_n(res.value.rank, 9, "a null takes the default, like an absent member");
    check_eq(&res.value.home.zip, "none", "...and so does an absent one");
    check_n(res.value.tags.len() as i64, 0, "an empty list is a list");
    let nres = fetch!(cx, req::LooseNull::new(), req::LooseNullResult);
    check(!nres.success, "a null for a required member is a missing member");
    check(nres.failure == Failure::MissingMember, "...by that name");
    let mres = fetch!(cx, req::NoMember::new(), req::NoMemberResult);
    check(!mres.success, "a required member that is not there fails");
    check(mres.failure == Failure::MissingMember, "MissingMember");
    check(mres.message.contains("age"), "...and the message names it");
    check(mres.status == 200, "the answer still says what the server said");
    let bres = fetch!(cx, req::BadMember::new(), req::BadMemberResult);
    check(!bres.success, "an object where an int was declared fails");
    check(bres.failure == Failure::BadMember, "BadMember");
    check(bres.message.contains("app::Person.age"), "...and the message names the member");
    check(bres.message.contains("object"), "...and what was there instead");
    let jres = fetch!(cx, req::BadJson::new(), req::BadJsonResult);
    check(!jres.success, "a body that is not json fails");
    check(jres.failure == Failure::BadJson, "BadJson");
    check(jres.message.contains("1:"), "...and says where the parse stopped");
    let ores = fetch!(cx, req::NotObject::new(), req::NotObjectResult);
    check(!ores.success, "a document that is a list where an object was declared fails");
    check(ores.failure == Failure::BadMember, "BadMember, naming the result");
    let qres = fetch!(cx, req::QuietPerson::new(), req::QuietPersonResult);
    check(qres.success, "`discard body` still maps");
    check_eq(&qres.value.name, "Ada", "...into the same object");
    check(qres.body.is_empty(), "...and the raw body is not kept");
});

rdil_test!(ReqUnit, json_owned, {
    let mut cx = cx();
    let res = fetch!(&mut cx, req::GetHello::new(), req::GetHelloResult);
    check(res.success, "a `type \"Hello\"` result maps");
    check_eq(&res.value.hello, "world", "a member of the struct rdilc wrote");
    check_n(res.value.n, 7, "...and another");
    check_n(res.value.deep.list.len() as i64, 3, "a struct inside the struct");
    check_eq(&res.value.deep.list[2], "3", "...whose numbers read as strings");
});

rdil_test!(ReqUnit, quoted_number_is_whole_and_in_range, {
    use rdil_net::req::map as jmap;
    let mut ctx = jmap::Ctx::default();
    check(jmap::as_int(&rdil_json::Value::from("42"), "x", &mut ctx) == Some(42), "\"42\" is 42");
    let mut ctx = jmap::Ctx::default();
    check(jmap::as_int(&rdil_json::Value::from("99999999999999999999"), "x", &mut ctx).is_none(), "past int64 is refused");
    let mut ctx = jmap::Ctx::default();
    check(jmap::as_int(&rdil_json::Value::from(" 7"), "x", &mut ctx).is_none(), "a leading blank is refused");
    let mut ctx = jmap::Ctx::default();
    check(jmap::as_real(&rdil_json::Value::from(" 1.5"), "x", &mut ctx).is_none(), "a leading blank before a real too");
});

rdil_test!(ReqUnit, int_edges, {
    let d = req::IntEdges::descriptor();
    let bag = rq::Bag::new(d);
    let (hi, lo, odd) = (bag.index_of("hi"), bag.index_of("lo"), bag.index_of("odd"));
    check(hi.is_some() && lo.is_some() && odd.is_some(), "the three int fields are there");
    let (Some(hi), Some(lo), Some(odd)) = (hi, lo, odd) else { return };
    check_eq(d.fields[hi].def.unwrap_or(""), "9223372036854775807", "INT64_MAX is a default");
    check_eq(d.fields[lo].def.unwrap_or(""), "-9223372036854775808", "INT64_MIN is a default");
    check_eq(d.fields[odd].def.unwrap_or(""), "9007199254740993", "2^53 + 1 keeps its last digit");
    let r = req::IntEdgesResult::default();
    check(r.value.hi == i64::MAX, "a member's INT64_MAX default");
    check(r.value.lo == i64::MIN, "a member's INT64_MIN default");
});

rdil_test!(ReqUnit, json_array, {
    let mut cx = cx();
    let cx = &mut cx;
    let res = fetch!(cx, req::ListPeople::new(), req::ListPeopleResult);
    check(res.success, "the rows arrived");
    check_n(res.rows.len() as i64, 2, "two of them");
    check_eq(&res.rows[0].id, "a", "the first row's key");
    check_eq(&res.rows[1].name, "Bob", "the second row's name");
    check_n(res.rows[1].age, 40, "...and its number");
    let nres = fetch!(cx, req::NoArray::new(), req::NoArrayResult);
    check(!nres.success, "an array that is not where the path says fails");
    check(nres.failure == Failure::MissingMember, "MissingMember, naming the path");
    check(nres.message.contains("/people"), "...and the path is in it");
    let bres = fetch!(cx, req::BadRow::new(), req::BadRowResult);
    check(!bres.success, "one row that will not map fails the answer");
    check(bres.failure == Failure::MissingMember, "...as a missing member");
    check_n(bres.rows.len() as i64, 0, "and half a list is not handed over");
});

rdil_test!(ReqUnit, json_model, {
    let mut cx = cx();
    let cx = &mut cx;
    *app::contacts_now() = app::Contacts::default();
    let fres = fetch!(cx, req::FillContacts::new(), req::FillContactsResult);
    check(fres.success, "the rows reached the model");
    check_n(fres.row_count as i64, 2, "...and the result says how many");
    {
        let c = app::contacts_now();
        check_n(c.rows.len() as i64, 2, "the model holds them");
        check_eq(&c.rows[0].name, "Ann", "in the answer's order");
        check_eq(&c.log, "assign;", "with no key, every row is replaced");
    }
    app::contacts_now().log.clear();
    let mres = fetch!(cx, req::MergeContacts::new(), req::MergeContactsResult);
    check(mres.success, "the merge ran");
    let c = app::contacts_now();
    check_n(c.rows.len() as i64, 2, "two rows after it");
    check_eq(&c.rows[0].id, "b", "the row that survived is first");
    check_eq(&c.rows[0].name, "Bobby", "...and was updated in place");
    check_eq(&c.rows[1].id, "c", "the new one is second");
    check_eq(&c.log, "move 1->0;set 0;insert 1;remove 2,1;", "a key merges rather than replacing");
});

rdil_test!(ReqUnit, merge_model_index_matches_scan, {
    let mut seed: u32 = 12345;
    let mut next = || {
        seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
        ((seed >> 16) & 0x7fff) as usize
    };
    for round in 0..300 {
        let (old, fresh) = (next() % 12, next() % 12);
        let mut a = app::Contacts::default();
        for i in 0..old {
            a.rows.push(app::Contact { id: ((b'a' + (next() % 8) as u8) as char).to_string(), name: format!("old{i}"), ..Default::default() });
        }
        let mut b = app::Contacts { rows: a.rows.clone(), ..Default::default() };
        let answer: Vec<app::Contact> = (0..fresh)
            .map(|i| app::Contact { id: ((b'a' + (next() % 8) as u8) as char).to_string(), name: format!("new{i}"), ..Default::default() })
            .collect();
        rq::merge_model(&mut a, answer.clone(), |c: &app::Contact| c.id.clone());
        rq::merge_model_eq(&mut b, answer, |c: &app::Contact| c.id.clone());
        expect2!(a.log == b.log, format!("round {round}: the same steps: {} / {}", a.log, b.log));
        expect2!(a.rows.len() == fresh, format!("round {round}: the answer's rows"));
        let same = a.rows.len() == b.rows.len() && a.rows.iter().zip(&b.rows).all(|(x, y)| x.id == y.id && x.name == y.name);
        expect2!(same, format!("round {round}: the same rows"));
        if a.log != b.log || !same {
            break;
        }
    }
});

rdil_test!(ReqUnit, json_into_and_blocking, {
    let mut cx = cx();
    let cx = &mut cx;
    let mine = Rc::new(RefCell::new(app::Person { nickname: "kept".into(), name: "was here".into(), ..Default::default() }));
    let out: Rc<RefCell<req::GetPersonResult>> = Rc::default();
    let done = Rc::new(RefCell::new(false));
    let (o2, d2) = (out.clone(), done.clone());
    req::GetPerson::new().send_into(cx, mine.clone(), move |_, res| {
        *o2.borrow_mut() = res.clone();
        *d2.borrow_mut() = true;
    }, None);
    check(pump_until(cx, &done, 4000), "send_into came back");
    check(out.borrow().success, "...having mapped");
    check_n(mine.borrow().age, 42, "the app's own object was filled");
    check_eq(&mine.borrow().name, "Ada", "...member by member");
    check_eq(&mine.borrow().nickname, "kept", "and what the answer does not name is untouched");
    check_n(out.borrow().value.age, 0, "Result::value stays empty: the object is where it went");
    let br = req::GetPerson::new().send_blocking();
    check(br.success, "send_blocking mapped too");
    check_eq(&br.value.name, "Ada", "...into its own Result");
    let lr = req::ListPeople::new().send_blocking();
    check_n(lr.rows.len() as i64, 2, "and so did a blocking array");
    let rres = by_id(cx, "getperson", &[], &[]);
    check(rres.success, "...and sent it");
    check(text(&rres.body).contains("\"age\":42"), "...giving back the body itself");
});

rdil_test!(ReqUnit, bodies, {
    let mut cx = cx();
    let cx = &mut cx;
    {
        let mut r = req::PostJson::new();
        r.set_name("Ann");
        let got = fetch!(cx, r, req::PostJsonResult);
        check(got.success, "...and came back");
        check_eq(&got.text, "{\"age\":7,\"name\":\"Ann\",\"ok\":true,\"size\":1.5,\"tag\":[\"red\",\"green\"]}", "`body json` writes the post params as one document");
        check_eq(&seen_header("Content-Type"), "application/json", "...as application/json");
    }
    {
        let mut r = req::PostRaw::new();
        r.set_Number("42");
        let got = fetch!(cx, r, req::PostRawResult);
        check_eq(&got.text, "hello 42", "`body raw` is the block's text, interpolated");
        check_eq(&seen_header("Content-Type"), "text/plain; charset=utf-8", "...with the type the block stated");
    }
    {
        let got = fetch!(cx, req::PostRawPlain::new(), req::PostRawPlainResult);
        check_eq(&got.text, "plain", "...and is what the block wrote");
        check_eq(&seen_header("Content-Type"), "text/plain; charset=utf-8", "...with text/plain by default");
    }
    {
        let path = write_file("upload.txt", b"the file's own bytes");
        let mut r = req::PostFile::new();
        r.set_Path(path);
        let got = fetch!(cx, r, req::PostFileResult);
        check_eq(&got.text, "the file's own bytes", "`body file` sends the file as it is read");
        check_eq(&seen_header("Content-Type"), "text/plain; charset=utf-8", "...with the content type guessed from the extension");
    }
    {
        let before = seen_requests();
        let mut r = req::PostFile::new();
        r.set_Path(format!("{}/there-is-no-such-file.bin", work_dir()));
        let got = fetch!(cx, r, req::PostFileResult);
        check(!got.success, "...and it failed");
        check(got.failure == Failure::FileWrite, "...with Failure::FileWrite");
        check(got.message.contains("not there"), "...saying the file is not there");
        check_n(seen_requests(), before, "...having sent nothing");
    }
    {
        let photo = write_file("photo.png", b"\x89PNG-not-really");
        let mut r = req::PostMultipart::new();
        r.set_photo(photo);
        let got = fetch!(cx, r, req::PostMultipartResult);
        check(got.success, "...and came back");
        check(seen_header("Content-Type").starts_with("multipart/form-data; boundary="), "...as multipart/form-data with a boundary");
        check(got.text.contains("name=\"note\""), "a post param is a form part");
        check(got.text.contains("from DIL"), "...carrying its value");
        check(got.text.contains("name=\"photo\""), "a file field is a file part");
        check(got.text.contains("filename=\"photo.png\""), "...named after the file");
        check(got.text.contains("Content-Type: image/png"), "...with the type the .req stated");
        check(got.text.contains("PNG-not-really"), "...and the file's own bytes");
    }
    {
        let mut r = req::PostMultipart::new();
        r.set_photo(format!("{}/no-photo-here.png", work_dir()));
        let got = fetch!(cx, r, req::PostMultipartResult);
        check(got.failure == Failure::FileWrite, "...with Failure::FileWrite");
        check(got.message.contains("photo"), "...naming the field");
    }
    {
        let got = fetch!(cx, req::PutRaw::new(), req::PutRawResult);
        check_eq(&got.text, "put me", "...and carried it");
        check(fake::seen().method == Method::Put, "...as a PUT");
    }
    {
        let mut r = req::PostJson::new();
        r.set_name("x");
        let b = built(r.build());
        check_eq(&b.headers.value("Content-Type"), "application/json", "build() forms the body too");
        check(body(&b).contains("\"name\":\"x\""), "...with what was set in it");
    }
});

rdil_test!(ReqUnit, files, {
    let mut cx = cx();
    let cx = &mut cx;
    let dir = format!("{}/out", work_dir());
    {
        let mut r = req::GetFile::new();
        r.set_Dir(dir.clone());
        let got = fetch!(cx, r, req::GetFileResult);
        check(got.success, "...having worked");
        check_eq(&got.filename, "getfile-answer.bin", "the name is the template, interpolated");
        check_eq(&got.path, &format!("{dir}/getfile-answer.bin"), "...under the directory it named");
        check_n(file_size(&got.path), 4096, "...and the bytes are on disk");
        check(got.body.is_empty(), "a file result never holds the body in memory");
        check_n(got.received, 4096, "...but it says how much went past");
    }
    {
        let deep = format!("{dir}/a/b");
        let mut r = req::GetFile::new();
        r.set_Dir(deep.clone());
        let got = fetch!(cx, r, req::GetFileResult);
        check(got.success, "...made it");
        check_n(file_size(&format!("{deep}/getfile-answer.bin")), 4096, "...and wrote the file there");
    }
    {
        let mut r = req::NamedFile::new();
        r.set_Dir(dir.clone());
        r.set_Leaf("a/b:c");
        let got = fetch!(cx, r, req::NamedFileResult);
        check_eq(&got.filename, "a_b_c.bin", "...with its separators turned into underscores");
        check_n(file_size(&got.path), 64, "...and the file is where the name says");
    }
    for (a, b, leaf, want) in [("..", "", "x.bin", "/__/x.bin"), (".", ".", "x.bin", "/__/x.bin"), ("..", "x", "y.bin", "/..x/y.bin"), ("sub", "", "..", "/sub/__"), ("sub", "", ".", "/sub/_")] {
        let mut r = req::DotFile::new();
        r.set_Dir(dir.clone());
        r.set_A(a);
        r.set_B(b);
        r.set_Leaf(leaf);
        let got = fetch!(cx, r, req::DotFileResult);
        check(got.success, "...having worked");
        check_eq(&got.path, &format!("{dir}{want}"), "the dots a value made are no directory step");
    }
    {
        check(!rq::dirs().cache.is_empty(), "the platform named a cache directory");
        let got = fetch!(cx, req::CacheFile::new(), req::CacheFileResult);
        check(got.success, "...having worked");
        check(got.path.starts_with(&rq::dirs().cache), "...under the platform's own cache directory");
        check_n(file_size(&got.path), 1024, "...with the bytes in it");
        let _ = std::fs::remove_file(&got.path);
    }
    {
        let blocker = write_file("blocker", b"not a directory");
        let mut r = req::BadDir::new();
        r.set_Dir(format!("{blocker}/under-a-file"));
        let before = seen_requests();
        let got = fetch!(cx, r, req::BadDirResult);
        check(!got.success, "...and it failed");
        check(got.failure == Failure::FileWrite, "...with Failure::FileWrite");
        check_n(seen_requests(), before, "...before anything went on the wire");
    }
    {
        let mut r = req::MissingFile::new();
        r.set_Dir(dir.clone());
        let got = fetch!(cx, r, req::MissingFileResult);
        check(!got.success, "...and it failed");
        check(got.failure == Failure::HttpStatus, "...as an http status, not a write");
        check_n(got.status as i64, 404, "...saying which");
        check(got.path.is_empty(), "...and nothing was written");
        check_n(file_size(&format!("{dir}/never.bin")), -1, "...not even a part of a file");
    }
    {
        let mut r = req::GetFile::new();
        r.set_Dir(dir.clone());
        r.set_Name("blocking.bin");
        let got = r.send_blocking();
        check(got.success, "send_blocking() wrote the file");
        check_eq(&got.filename, "getfile-blocking.bin", "...under the name it was given");
        check_n(file_size(&got.path), 4096, "...with the bytes in it");
    }
});

rdil_test!(ReqUnit, progress, {
    let mut cx = cx();
    let cx = &mut cx;
    {
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicI32::new(0));
        let last = std::sync::Arc::new(std::sync::Mutex::new(-2.0f32));
        let (c2, l2) = (calls.clone(), last.clone());
        let done = Rc::new(RefCell::new(false));
        let d2 = done.clone();
        req::GetBytes::new().send(cx, move |_, _| *d2.borrow_mut() = true, Some(rdil_net::progress_handler(move |_, p| {
            c2.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            *l2.lock().unwrap_or_else(|e| e.into_inner()) = p.fraction();
        })));
        check(pump_until(cx, &done, 4000), "a request with a progress handler came back");
        check(calls.load(std::sync::atomic::Ordering::SeqCst) > 0, "...and the progress handler ran");
        let l = *last.lock().unwrap_or_else(|e| e.into_inner());
        check((0.0..=1.0).contains(&l), "...with a fraction between 0 and 1");
    }
    {
        let path = write_file("big-upload.bin", &vec![b'u'; 200000]);
        let mut r = req::PostFile::new();
        r.set_Path(path);
        let most = std::sync::Arc::new(std::sync::atomic::AtomicI64::new(0));
        let m2 = most.clone();
        let done = Rc::new(RefCell::new(false));
        let d2 = done.clone();
        r.send(cx, move |_, _| *d2.borrow_mut() = true, Some(rdil_net::progress_handler(move |_, p| {
            m2.fetch_max(p.sent, std::sync::atomic::Ordering::SeqCst);
        })));
        check(pump_until(cx, &done, 4000), "the upload came back");
        check_n(most.load(std::sync::atomic::Ordering::SeqCst), 200000, "...and progress saw every byte of it go");
    }
});

rdil_test!(ReqUnit, bits, {
    let mut cx = cx();
    let cx = &mut cx;
    check_eq(rq::failure_name(Failure::Timeout), "timeout", "failure_name");
    check(rq::failure_of(rdil_net::Error::Timeout) == Failure::Timeout, "failure_of folds an Error");
    check(rq::failure_of(rdil_net::Error::None) == Failure::None, "...and None stays None");
    check_eq(rq::field_type_name(rq::FieldType::StringList), "list<string>", "field_type_name");
    let o = rq::Outcome { failure: Failure::Timeout, message: "took too long".into(), ..rq::Outcome::new() };
    check(o.summary().contains("timeout"), "summary() names the failure");
    check(o.summary().contains("took too long"), "...and says what happened");
    let keep = rq::dirs();
    rq::set_dirs(rq::Dirs { cache: "/tmp/cache".into(), ..Default::default() });
    check_eq(&rq::dirs().cache, "/tmp/cache", "set_dirs");
    rq::set_dirs(keep);
    {
        let mut r = Request::new(Method::Get, "http://fake.invalid/ok");
        r.tls.allow_cleartext = true;
        let frame = std::thread::current().id();
        let ran_on: std::sync::Arc<std::sync::Mutex<Option<std::thread::ThreadId>>> = Default::default();
        let ro = ran_on.clone();
        r.on_worker = Some(std::sync::Arc::new(move |res: &mut rdil_net::Response| {
            *ro.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::thread::current().id());
            res.body.extend_from_slice(b" and then some");
        }));
        let saw = Rc::new(RefCell::new(String::new()));
        let done = Rc::new(RefCell::new(false));
        let (s2, d2) = (saw.clone(), done.clone());
        rdil_net::send(cx, r, move |_, res| {
            *s2.borrow_mut() = res.text();
            *d2.borrow_mut() = true;
        });
        check(pump_until(cx, &done, 4000), "the request came back");
        let w = *ran_on.lock().unwrap_or_else(|e| e.into_inner());
        check(w.is_some(), "the worker step ran");
        check(w != Some(frame), "...on the worker, not on this thread");
        check_eq(&saw.borrow(), "hello and then some", "...and what it left is what the handler saw");
    }
    let mut big = Request::new(Method::Get, "http://fake.invalid/big/10000000");
    big.tls.allow_cleartext = true;
    let res = rdil_net::send_blocking(&big, Default::default());
    check(res.ok(), "the big body arrived");
    check(res.receiving_ms > 0.0, "receiving_ms is the time the body itself took");
    check(res.receiving_ms <= res.elapsed_ms + 1.0, "...and it is part of elapsed_ms");
});

rdil_test_main!();
