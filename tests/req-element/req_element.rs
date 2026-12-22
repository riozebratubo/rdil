//! DIL's tests/net-req/req_element_dtest.cpp: req_element.dil driven through rdil-test's
//! Screen, real time between frames for an answer that comes back off a worker, against
//! the fake backend. Same screen, same checks.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-req-element/req_element

use rdil_net::fake;
use rdil_net::req::Node;
use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, rdil_test, rdil_test_main};
use rdil_test_req_element::req_element::ReqElement;
use rdil_ui::generated::NoUp;
use std::time::{Duration, Instant};

/// The Requests outside the repeated block, in the order they are written.
const OK: usize = 0;
const SLOW: usize = 4;
const NOWHERE: usize = 3;

fn screen() -> Screen<ReqElement> {
    Screen::with_setup(ScreenOptions::default(), |cx| {
        fake::install();
        rdil_test_req_element::dil_init_modules(cx);
    })
}

fn node(s: &Screen<ReqElement>, n: usize) -> &Node {
    s.request_node(n).expect("a Request at that place")
}

fn anything_busy(s: &Screen<ReqElement>) -> bool {
    (0..=5).any(|i| node(s, i).busy())
}

/// Frames, each after what the workers posted (a host's loop runs posted tasks between
/// frames; the Screen leaves that to the suite).
fn frames(s: &mut Screen<ReqElement>, n: usize) {
    for _ in 0..n {
        rdil_net::pump(s.cx());
        s.frame();
    }
}

/// Frames in real time until `done`, or `ms`.
fn wait_until(s: &mut Screen<ReqElement>, ms: u64, done: impl Fn(&Screen<ReqElement>) -> bool) -> bool {
    let until = Instant::now() + Duration::from_millis(ms);
    loop {
        frames(s, 1);
        if done(s) {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn settle(s: &mut Screen<ReqElement>, ms: u64) {
    wait_until(s, ms, |s| !anything_busy(s));
    frames(s, 3); // the frame the handler runs in, and the one that shows it
}

fn call(s: &mut Screen<ReqElement>, f: fn(&mut ReqElement, &mut rdil_ui::Cx, &rdil_ui::Ctx, &mut dyn rdil_test_req_element::req_element::ReqElementUp)) {
    s.between(|k, cx, c| f(k, cx, c, &mut NoUp));
}

fn seen_url() -> String {
    fake::seen().url
}

rdil_test!(ReqElement, whole_flow, {
    let mut s = screen();
    frames(&mut s, 2);

    // before anything has been asked for
    expect2!(s.line() == "idle", "nothing asked for yet");
    expect2!(!node(&s, OK).busy(), "not busy before send()");
    expect2!(s.text("#busyLine") == "resting", "a binding on `busy` reads false");
    expect2!(node(&s, OK).status() == 0, "no status yet");

    // plain text back, with a field bound to a property
    fake::reset();
    s.between(|k, cx, c| k.set_target(cx, c, "dil".into()));
    frames(&mut s, 2);
    call(&mut s, ReqElement::fn_fire);
    frames(&mut s, 1);
    expect2!(node(&s, OK).busy(), "busy the moment send() ran");
    expect2!(s.text("#busyLine") == "asking", "and the binding that watches it followed");
    settle(&mut s, 500);
    expect2!(s.line() == "hello", format!("the body came back as text ({})", s.line()));
    expect2!(s.code() == 200, "`status`, read bare inside the handler");
    expect2!(s.finishes() == 1, "onFinished ran once");
    expect2!(s.failures() == 0, "onFailed did not run");
    expect2!(!node(&s, OK).busy(), "busy cleared when it landed");
    expect2!(s.text("#busyLine") == "resting", "...and the binding followed it back down");
    expect2!(seen_url().contains("who=dil"), format!("the bound property went on the wire ({})", seen_url()));
    expect2!(!s.text("#urlLine").is_empty(), "a binding read the url it ended up at");

    // a mapped answer, read a member at a time
    call(&mut s, ReqElement::fn_fire_person);
    settle(&mut s, 500);
    expect2!(s.who() == "Ada", "result.name");
    expect2!(s.age() == 42, "result.age");
    expect2!(s.score() > 1.49 && s.score() < 1.51, "result.score");
    expect2!(s.active(), "result.active");
    expect2!(s.city() == "Lisbon", "result.city");

    // an answer that is not a 2xx
    call(&mut s, ReqElement::fn_fire_missing);
    settle(&mut s, 500);
    expect2!(s.failed() == "HttpStatus", format!("a 404 is a failure, named by the enum ({})", s.failed()));
    expect2!(s.code() == 404, "...and the status is the one that came back");
    expect2!(s.line() == "hello", "onFinished did not run");

    // nowhere at all, compared against the enum
    let was = s.failures();
    call(&mut s, ReqElement::fn_fire_nowhere);
    settle(&mut s, 500);
    expect2!(s.failures() == was + 1, "onFailed ran for a request that went nowhere");
    expect2!(node(&s, NOWHERE).failure() != 0, "a failure was recorded");
    let why = s.text("#whyLine");
    expect2!(why == "offline" || why == "other", "the binding comparing failure to ReqFailure ran");

    // a required field, and a mangled name
    fake::reset();
    call(&mut s, ReqElement::fn_fire_seen);
    settle(&mut s, 500);
    expect2!(s.line() == "seen", "the required field was set, so it went");
    expect2!(fake::seen().headers.value("X-Who") == "dil", "the mangled name reached the wire as declared");
    expect2!(seen_url().contains("n=7"), format!("and the int field with it ({})", seen_url()));

    // cancel(): the request stops and neither handler runs
    let (fin, fail) = (s.finishes(), s.failures());
    call(&mut s, ReqElement::fn_fire_slow);
    frames(&mut s, 2);
    expect2!(node(&s, SLOW).busy(), "the slow one is in flight");
    call(&mut s, ReqElement::fn_stop_slow);
    frames(&mut s, 2);
    expect2!(!node(&s, SLOW).busy(), "cancel() clears busy at once");
    settle(&mut s, 800);
    std::thread::sleep(Duration::from_millis(400));
    frames(&mut s, 3);
    expect2!(s.finishes() == fin, "a cancelled request does not finish");
    expect2!(s.failures() == fail, "...and does not fail either");

    // a second send() supersedes the first
    s.between(|k, cx, c| k.set_wait(cx, c, "120".into()));
    frames(&mut s, 2);
    call(&mut s, ReqElement::fn_fire_slow);
    frames(&mut s, 2);
    call(&mut s, ReqElement::fn_fire_slow);
    settle(&mut s, 1200);
    std::thread::sleep(Duration::from_millis(200));
    frames(&mut s, 3);
    expect2!(s.finishes() == fin + 1, "two sends, one answer");
    expect2!(s.failures() == fail, "and the one that was superseded said nothing");
    expect2!(s.line() == "slow done", "the second one is what landed");

    // one per copy of a repeated block
    s.between(|k, cx, c| k.set_fire_repeats(cx, c, true));
    wait_until(&mut s, 1500, |s| !s.rep_line().is_empty());
    expect2!(s.rep_line() == "rep hello", format!("the copy's own Request sent and landed ({})", s.rep_line()));

    // result.count and result.length
    call(&mut s, ReqElement::fn_fire_count);
    wait_until(&mut s, 1500, |s| s.count() != 0);
    expect2!(s.count() == 2, "result.count: the rows an array result mapped");
    call(&mut s, ReqElement::fn_fire_bytes);
    wait_until(&mut s, 1500, |s| s.length() != 0);
    expect2!(s.length() == 5, "result.length: the bytes that came back");

    // a bound field is what it is when send() runs
    fake::reset();
    call(&mut s, ReqElement::fn_fire_fresh);
    settle(&mut s, 500);
    expect2!(seen_url().contains("who=fresh"), format!("a property written just before send() went on the wire ({})", seen_url()));
});

// A Request inside a `visible: false` item: its onFinished runs all the same.
rdil_test!(ReqElement, a_hidden_request_still_finishes, {
    let mut s = screen();
    frames(&mut s, 2);
    fake::reset();
    call(&mut s, ReqElement::fn_fire_hidden);
    wait_until(&mut s, 1500, |s| s.hidden_done() > 0);
    frames(&mut s, 3);
    expect2!(s.hidden_done() == 1, format!("onFinished ran once ({})", s.hidden_done()));
});

rdil_test_main!();
