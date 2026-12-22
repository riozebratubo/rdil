//! DIL's tests/net-http/ws_element_dtest.cpp: ws_element.dil's WebSocket { } driven through
//! rdil-test's Screen, real time between frames, against servers/ws_server.py.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-net-http/ws_element

use rdil_net::ws;
use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{rdil_suite_hooks, rdil_test, rdil_test_main, verify, verify2};
use rdil_test_net_http::screens::ws_element::WsElement;
use rdil_test_net_http::{start_server, stop_servers, work_dir};
use rdil_ui::generated::NoUp;
use std::time::{Duration, Instant};

const WS: u16 = 18290; // its own: the runner runs this crate's suites at once

fn init_suite() {
    let log = work_dir().join("ws-element.log");
    start_server("ws_server.py", &["--port".into(), WS.to_string(), "--log".into(), log.to_string_lossy().into_owned(), "--seconds".into(), "120".into()], &[WS]);
    if std::env::var("RDIL_WS_WINHTTP").map_or(true, |v| v != "1") {
        ws::use_plain_sockets();
    }
}

rdil_suite_hooks!(WsElement, Some(init_suite), Some(stop_servers), None, None);

fn screen() -> Screen<WsElement> {
    Screen::with_setup(ScreenOptions::default(), |cx| rdil_test_net_http::screens::dil_init_modules(cx))
}

/// Frames after what the workers posted (a host's loop runs posted tasks; the Screen
/// leaves that to the suite).
fn frames(s: &mut Screen<WsElement>, n: usize) {
    for _ in 0..n {
        rdil_net::pump(s.cx());
        s.frame();
    }
}

/// Real time between frames: the answers come back off the socket's threads.
fn settle(s: &mut Screen<WsElement>, done: impl Fn(&Screen<WsElement>) -> bool, ms: u64) -> bool {
    let until = Instant::now() + Duration::from_millis(ms);
    let ok = loop {
        frames(s, 1);
        if done(s) {
            break true;
        }
        if Instant::now() >= until {
            break false;
        }
        std::thread::sleep(Duration::from_millis(2));
    };
    frames(s, 2);
    ok
}

fn status_now(s: &mut Screen<WsElement>) -> i32 {
    let mut v = -1;
    s.between(|k, cx, c| v = k.fn_status_now(cx, c));
    v
}

fn say(s: &mut Screen<WsElement>, t: &str) -> bool {
    let mut v = false;
    s.between(|k, cx, c| v = k.fn_say(cx, c, &mut NoUp, t.to_string()));
    v
}

fn wait_open_count(want: i32, ms: u64) -> bool {
    let until = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < until {
        if ws::open_count() == want {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    ws::open_count() == want
}

rdil_test!(WsElement, open_send_receive_close, {
    let mut s = screen();
    frames(&mut s, 2);
    verify2!(status_now(&mut s) == 3, "closed until active");
    verify2!(s.opens() == 0, "nothing opened yet");
    s.between(|k, cx, c| k.fn_start(cx, c, &mut NoUp));
    frames(&mut s, 1);
    verify2!(status_now(&mut s) == 0, "connecting the moment active went true");
    // onOpened sends "hello from dil"; the echo comes back as a message.
    verify!(settle(&mut s, |s| s.received() >= 1, 3000));
    verify2!(s.opens() == 1, format!("opens {}", s.opens()));
    verify2!(s.last() == "hello from dil", format!("last {}", s.last()));
    verify2!(status_now(&mut s) == 1, "open");
    verify2!(s.last_status() == "open", format!("lastStatus {}", s.last_status()));
    verify!(say(&mut s, "again"));
    verify!(settle(&mut s, |s| s.received() >= 2, 3000));
    verify2!(s.last() == "again", format!("last {}", s.last()));
    // Bytes are base64 in DIL: "AAEC" is 00 01 02.
    let mut sent = false;
    s.between(|k, cx, c| sent = k.fn_say_bytes(cx, c, &mut NoUp, "AAEC".to_string()));
    verify!(sent);
    verify!(settle(&mut s, |s| s.last().starts_with("binary:"), 3000));
    verify2!(s.last() == "binary:AAEC", format!("last {}", s.last()));
    s.between(|k, cx, c| k.fn_stop(cx, c, &mut NoUp));
    verify!(settle(&mut s, |s| s.closes() >= 1, 3000));
    verify2!(s.code() == 1000, format!("code {}", s.code()));
    verify2!(s.last_status() == "closed", format!("lastStatus {}", s.last_status()));
    verify2!(s.errors().is_empty(), format!("errors {}", s.errors()));
    verify!(!say(&mut s, "too late"));
});

rdil_test!(WsElement, url_change_reconnects_and_errors_report, {
    let mut s = screen();
    frames(&mut s, 2);
    s.between(|k, cx, c| k.set_target(cx, c, format!("ws://127.0.0.1:{WS}/reject")));
    s.between(|k, cx, c| k.fn_start(cx, c, &mut NoUp));
    verify!(settle(&mut s, |s| s.closes() >= 1, 3000));
    verify2!(status_now(&mut s) == 4, "error");
    verify2!(s.last_status() == "error", format!("lastStatus {}", s.last_status()));
    verify2!(!s.errors().is_empty(), "an error was said");
    // A new url while active: a new connection.
    s.between(|k, cx, c| k.set_target(cx, c, format!("ws://127.0.0.1:{WS}/echo")));
    verify!(settle(&mut s, |s| s.received() >= 1, 3000));
    verify2!(s.opens() == 1, format!("opens {}", s.opens()));
    verify2!(status_now(&mut s) == 1, "open");
});

rdil_test!(WsElement, leaving_the_screen_closes, {
    // The screens of the tests before this one, closed by now.
    verify!(wait_open_count(0, 3000));
    let before = ws::open_count();
    {
        let mut s = screen();
        frames(&mut s, 2);
        s.between(|k, cx, c| k.fn_start(cx, c, &mut NoUp));
        verify!(settle(&mut s, |s| s.received() >= 1, 3000));
        verify2!(ws::open_count() == before + 1, format!("open_count {}", ws::open_count()));
    }
    verify!(wait_open_count(before, 3000));
});

rdil_test_main!();
