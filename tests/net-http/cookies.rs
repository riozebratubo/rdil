//! DIL's tests/net-http/cookies_dtest.cpp: cookie jars of the app's own, and
//! the public suffix list. The list against its own project's test vectors
//! (psl_test_vectors_ascii.txt, copied), the jars against the route server in
//! `rdil_test_net_http::fake2`: two jars side by side, a request with no jar still using
//! the process's, a Client's jar reaching its requests, persistence under a key of the
//! jar's own, and Domain= on a public suffix refused.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-net-http/cookies

use rdil_net::cookies::{self, Jar};
use rdil_net::{percent_decode, percent_encode, Client, Method, Request, Url};
use rdil_test::{compare, expect2, rdil_test, rdil_test_main, verify, verify2};
use rdil_test_net_http::{cx, fake2, work_dir};
use rdil_ui::Cx;
use std::sync::Arc;

/// The server: /set?<Set-Cookie line> sets that cookie, /seen answers 200.
fn routes() {
    fake2::reset();
    fake2::on("/set", |r, out| {
        let u = Url::parse(&r.url).unwrap_or_default();
        out.status = 200;
        out.headers.add("Set-Cookie", &percent_decode(&u.query));
    });
    fake2::on("/seen", |_, out| out.status = 200);
}

fn cookie_sent() -> String {
    fake2::last().headers.value("Cookie")
}

fn get_req(url: &str, jar: Option<&Arc<Jar>>) -> Request {
    let mut r = Request::new(Method::Get, url);
    r.cookie_jar = jar.cloned();
    r
}

fn set_url(host: &str, line: &str) -> String {
    format!("https://{host}/set?{}", percent_encode(line))
}

fn jar(cx: &mut Cx) -> Arc<Jar> {
    Jar::make(cx, "")
}

/// The expiry a jar gave the one cookie called `name`; -1 when it holds none.
fn expiry_of(jar: &Jar, name: &str) -> i64 {
    jar.all().into_iter().find(|c| c.name == name).map_or(-1, |c| c.expires)
}

rdil_test!(Psl, project_test_vectors, {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/psl_test_vectors_ascii.txt")).unwrap_or_default();
    verify2!(!text.is_empty(), "the vectors are beside this file");
    let mut n = 0;
    let words: Vec<&str> = text.split_whitespace().collect();
    for pair in words.chunks(2) {
        let [domain, want] = pair else { break };
        n += 1;
        let got = cookies::registrable_domain(domain);
        let exp = if *want == "null" { "" } else { want };
        expect2!(got == exp, format!("{domain} -> '{got}', the list's tests say '{exp}'"));
    }
    verify!(n > 70);
});

rdil_test!(Psl, suffixes, {
    compare!(cookies::public_suffix("www.example.co.uk"), "co.uk");
    compare!(cookies::registrable_domain("www.example.co.uk"), "example.co.uk");
    verify!(cookies::is_public_suffix("co.uk"));
    verify!(cookies::is_public_suffix("github.io")); // PRIVATE section too
    verify!(cookies::is_public_suffix("COM.")); // case and a trailing dot
    verify!(!cookies::is_public_suffix("example.com"));
    verify!(!cookies::is_public_suffix("user.github.io"));
    verify!(cookies::is_public_suffix("anything.ck")); // *.ck
    verify!(!cookies::is_public_suffix("www.ck")); // !www.ck
    compare!(cookies::registrable_domain("www.ck"), "www.ck");
    compare!(cookies::public_suffix("host.nosuchtld"), "nosuchtld"); // "*"
    compare!(cookies::public_suffix(".bad"), "");
    compare!(cookies::public_suffix("a..b"), "");
});

rdil_test!(Cookies, public_suffix_domain_refused, {
    let mut cx = cx();
    let cx = &mut cx;
    routes();
    let j = jar(cx);
    fake2::fetch(cx, &get_req(&set_url("shop.example.co.uk", "a=1; Domain=co.uk"), Some(&j)));
    compare!(j.count(), 0); // would have gone to every *.co.uk
    fake2::fetch(cx, &get_req(&set_url("me.github.io", "b=1; Domain=github.io"), Some(&j)));
    compare!(j.count(), 0);
    fake2::fetch(cx, &get_req(&set_url("shop.example.co.uk", "c=1; Domain=example.co.uk"), Some(&j)));
    compare!(j.count(), 1); // a registrable domain is fine
    fake2::fetch(cx, &get_req("https://other.example.co.uk/seen", Some(&j)));
    compare!(cookie_sent(), "c=1");
    // Domain= naming the host itself, when the host is a suffix: kept, but host-only.
    fake2::fetch(cx, &get_req(&set_url("github.io", "d=1; Domain=github.io"), Some(&j)));
    let d = j.all().into_iter().find(|c| c.name == "d");
    verify!(d.is_some());
    verify!(d.is_some_and(|c| c.host_only));
});

rdil_test!(Cookies, two_digit_years, {
    let mut cx = cx();
    let j = jar(&mut cx);
    j.set_from("https://a.test/", "x=1; Expires=Wednesday, 21-Oct-37 07:28:00 GMT");
    compare!(expiry_of(&j, "x"), 2139722880); // 2037-10-21 07:28:00 UTC
    j.set_from("https://a.test/", "y=1; Expires=Wed, 21 Oct 2037 07:28:00 GMT");
    compare!(expiry_of(&j, "y"), 2139722880);
    // Already past, by either spelling: a deletion, so nothing is kept.
    j.set_from("https://a.test/", "z=1; Expires=Wed, 21-Oct-15 07:28:00 GMT");
    compare!(expiry_of(&j, "z"), -1);
    j.set_from("https://a.test/", "x=1; Expires=Sunday, 06-Nov-94 08:49:37 GMT");
    compare!(expiry_of(&j, "x"), -1);
});

rdil_test!(Cookies, epoch_expires_deletes, {
    let mut cx = cx();
    let j = jar(&mut cx);
    j.set_from("https://a.test/", "sid=abc; Expires=Wed, 21 Oct 2037 07:28:00 GMT");
    compare!(expiry_of(&j, "sid"), 2139722880);
    j.set_from("https://a.test/", "sid=; Expires=Thu, 01 Jan 1970 00:00:00 GMT");
    compare!(expiry_of(&j, "sid"), -1);
    compare!(j.header_for("https://a.test/"), "");
    // Set at the epoch when it was not held: nothing to keep.
    j.set_from("https://a.test/", "new=1; Expires=Thu, 01 Jan 1970 00:00:00 GMT");
    compare!(expiry_of(&j, "new"), -1);
    // Not a date: the attribute is ignored, and the cookie lasts the session.
    j.set_from("https://a.test/", "s=1; Expires=someday");
    compare!(expiry_of(&j, "s"), 0);
});

rdil_test!(Cookies, max_age_that_is_not_a_number_is_ignored, {
    let mut cx = cx();
    let j = jar(&mut cx);
    // Not digits: ignored, so Expires decides, rather than "0 -- gone now".
    j.set_from("https://a.test/", "a=1; Max-Age=soon; Expires=Wed, 21 Oct 2037 07:28:00 GMT");
    compare!(expiry_of(&j, "a"), 2139722880);
    // Too large to add to now: held to a hundred years, not wrapped negative.
    j.set_from("https://a.test/", "b=1; Max-Age=9223372036854775807");
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    verify!(expiry_of(&j, "b") > now + 50 * 365 * 86400);
    // A negative one still deletes.
    j.set_from("https://a.test/", "b=1; Max-Age=-1");
    compare!(expiry_of(&j, "b"), -1);
});

rdil_test!(Cookies, longer_paths_go_first, {
    let mut cx = cx();
    let j = jar(&mut cx);
    j.set_from("https://a.test/", "id=root; Path=/");
    j.set_from("https://a.test/", "id=deep; Path=/app/admin");
    j.set_from("https://a.test/", "id=app; Path=/app");
    j.set_from("https://a.test/", "z=1; Path=/app");
    compare!(j.header_for("https://a.test/app/admin/page"), "id=deep; id=app; z=1; id=root");
    compare!(j.header_for("https://a.test/other"), "id=root");
});

rdil_test!(Cookies, plain_http_leaves_secure_cookies_alone, {
    let mut cx = cx();
    let j = jar(&mut cx);
    j.set_from("https://www.a.test/", "sid=good; Secure; Path=/");
    j.set_from("http://www.a.test/", "sid=evil; Path=/");
    j.set_from("http://www.a.test/", "sid=evil2; Path=/app");
    j.set_from("http://a.test/", "sid=evil3; Domain=a.test; Path=/");
    compare!(j.header_for("https://www.a.test/app"), "sid=good");
    compare!(j.count(), 1);
    // A name of its own over http is fine, and https may still replace it.
    j.set_from("http://www.a.test/", "theme=dark; Path=/");
    j.set_from("https://www.a.test/", "sid=new; Secure; Path=/");
    compare!(j.header_for("https://www.a.test/"), "sid=new; theme=dark");
    // An unrelated host's same name is no shadow.
    j.set_from("http://other.test/", "sid=x; Path=/");
    compare!(j.header_for("http://other.test/"), "sid=x");
});

rdil_test!(Cookies, jars_are_apart, {
    let mut cx = cx();
    let cx = &mut cx;
    routes();
    let (alice, bob) = (jar(cx), jar(cx));
    fake2::fetch(cx, &get_req(&set_url("api.test", "sid=alice"), Some(&alice)));
    fake2::fetch(cx, &get_req(&set_url("api.test", "sid=bob"), Some(&bob)));
    fake2::fetch(cx, &get_req("https://api.test/seen", Some(&alice)));
    compare!(cookie_sent(), "sid=alice");
    fake2::fetch(cx, &get_req("https://api.test/seen", Some(&bob)));
    compare!(cookie_sent(), "sid=bob");
    // No jar named, and the process jar never enabled: nothing sent, nothing kept.
    fake2::fetch(cx, &get_req(&set_url("api.test", "sid=nobody"), None));
    fake2::fetch(cx, &get_req("https://api.test/seen", None));
    compare!(cookie_sent(), "");
    compare!(cookies::count(), 0);
});

rdil_test!(Cookies, process_jar_is_the_default, {
    let mut cx = cx();
    let cx = &mut cx;
    routes();
    cookies::enable(cx, false);
    cookies::clear();
    let own = jar(cx);
    fake2::fetch(cx, &get_req(&set_url("api.test", "p=1"), None));
    compare!(cookies::count(), 1);
    compare!(own.count(), 0);
    verify!(cookies::process_jar().count() == 1);
    fake2::fetch(cx, &get_req("https://api.test/seen", Some(&own)));
    compare!(cookie_sent(), ""); // the own jar is empty
    fake2::fetch(cx, &get_req("https://api.test/seen", None));
    compare!(cookie_sent(), "p=1");
    cookies::clear();
});

rdil_test!(Cookies, client_names_a_jar, {
    let mut cx = cx();
    let cx = &mut cx;
    routes();
    let mut c = Client::new("https://svc.test/");
    c.cookie_jar = Some(jar(cx));
    c.send_blocking(Request::new(Method::Get, &format!("set?{}", percent_encode("t=9"))));
    c.send_blocking(Request::new(Method::Get, "seen"));
    compare!(cookie_sent(), "t=9");
    // A request's own jar wins over the Client's.
    let mine = jar(cx);
    let mut r = Request::new(Method::Get, "seen");
    r.cookie_jar = Some(mine);
    c.send_blocking(r);
    compare!(cookie_sent(), "");
});

rdil_test!(Cookies, persisted_under_its_own_key, {
    let mut cx = cx();
    let cx = &mut cx;
    let dir = work_dir().join("net2-cookies");
    let _ = std::fs::create_dir_all(&dir);
    let store = dir.join("cookies.settings");
    let _ = std::fs::remove_file(&store);
    rdil_ui::settings::open(cx, &store);
    routes();
    {
        let j = Jar::make(cx, "app.work.cookies");
        fake2::fetch(cx, &get_req(&set_url("work.test", "w=1; Max-Age=3600"), Some(&j)));
        fake2::fetch(cx, &get_req(&set_url("work.test", "session=1"), Some(&j))); // not persisted
        rdil_core::frame::run_frame_tasks(cx); // the flush hook
        verify!(j.flush(cx));
        compare!(j.persist_key(), "app.work.cookies");
    }
    let saved = rdil_ui::settings::get_string(cx, "app.work.cookies", "");
    verify2!(saved.contains("w\t1\twork.test"), format!("saved: {saved:?}"));
    verify!(!saved.contains("session"));
    verify!(rdil_ui::settings::get_string(cx, "dil.net.cookies", "").is_empty());
    // A new jar under the same key reads it back.
    let again = Jar::make(cx, "app.work.cookies");
    compare!(again.count(), 1);
    fake2::fetch(cx, &get_req("https://work.test/seen", Some(&again)));
    compare!(cookie_sent(), "w=1");
});

rdil_test_main!();
