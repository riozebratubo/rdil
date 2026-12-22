//! DIL's tests/net-http/ws_dtest.cpp: WebSocket's codec against RFC 6455's own examples,
//! then the whole client against servers/ws_server.py, directly and through
//! servers/proxy_server.py's NTLM proxy with CONNECT.
//!
//! By default the connection is rdil's own framing over std's sockets (what Android runs
//! over java.net.Socket). With RDIL_WS_WINHTTP=1 it is WinHTTP's WebSocket, what Windows
//! runs; the tests WinHTTP answers its own way skip, as DIL's -WinHttp run does.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-net-http/ws

use rdil_net::cookies::Jar;
use rdil_net::ws::{self, frame, Message, Options, Socket, State};
use rdil_net::Error;
use rdil_test::{compare, rdil_suite_hooks, rdil_test, rdil_test_main, skip, verify, verify2};
use rdil_test_net_http::{cx, read_log, start_server, stop_servers, until, work_dir};
use rdil_ui::Cx;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

const WS: u16 = 18190;
const NTLM: u16 = 18183;

fn winhttp() -> bool {
    std::env::var("RDIL_WS_WINHTTP").is_ok_and(|v| v == "1")
}

fn init_suite() {
    let log = work_dir().join("ws.log");
    let _ = std::fs::remove_file(&log);
    start_server("ws_server.py", &["--port".into(), WS.to_string(), "--log".into(), log.to_string_lossy().into_owned(), "--seconds".into(), "300".into()], &[WS]);
    let plog = work_dir().join("proxy.log");
    start_server("proxy_server.py", &["--origin".into(), "18180".into(), "--proxy".into(), "basic:18181".into(), "--proxy".into(), "digest:18182".into(), "--proxy".into(), format!("ntlm:{NTLM}"), "--proxy".into(), "negotiate:18184".into(), "--proxy".into(), "none:18185".into(), "--log".into(), plog.to_string_lossy().into_owned(), "--seconds".into(), "300".into()], &[NTLM]);
    if !winhttp() {
        ws::use_plain_sockets();
    }
}

rdil_suite_hooks!(Ws, Some(init_suite), Some(stop_servers), None, None);

fn at(path: &str) -> String {
    format!("ws://127.0.0.1:{WS}{path}")
}

fn via_proxy(path: &str) -> String {
    format!("ws://ws.test:{WS}{path}")
}

fn plain() -> Options {
    let mut o = Options::default();
    o.tls.allow_cleartext = true;
    o
}

fn server_log() -> String {
    read_log("ws.log")
}

#[derive(Default)]
struct Seen {
    opened: bool,
    protocol: String,
    got: Vec<Message>,
    closed: bool,
    code: i32,
    reason: String,
    errors: Vec<String>,
}

struct Watch {
    s: Socket,
    w: Rc<RefCell<Seen>>,
}

impl Watch {
    fn new(cx: &mut Cx, url: &str, o: Options) -> Watch {
        let s = Socket::open(cx, url, o);
        let w: Rc<RefCell<Seen>> = Rc::default();
        let (a, b, c, d) = (w.clone(), w.clone(), w.clone(), w.clone());
        s.on_open(cx, move |_, p| {
            let mut x = a.borrow_mut();
            x.opened = true;
            x.protocol = p.to_string();
        });
        s.on_message(cx, move |_, m| b.borrow_mut().got.push(m.clone()));
        s.on_close(cx, move |_, code, r| {
            let mut x = c.borrow_mut();
            x.closed = true;
            x.code = code;
            x.reason = r.to_string();
        });
        s.on_error(cx, move |_, _, m| d.borrow_mut().errors.push(m.to_string()));
        Watch { s, w }
    }
}

fn unhex(h: &str) -> Vec<u8> {
    (0..h.len() / 2).map(|i| u8::from_str_radix(&h[i * 2..i * 2 + 2], 16).unwrap_or(0)).collect()
}

//-----------------------------------------------------------------------------
// The codec
//-----------------------------------------------------------------------------

rdil_test!(WsCodec, rfc6455_examples, {
    compare!(frame::accept_for("dGhlIHNhbXBsZSBub25jZQ=="), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
    compare!(frame::encode(frame::TEXT, b"Hello", true, Some([0x37, 0xfa, 0x21, 0x3d])), unhex("818537fa213d7f9f4d5158"));
    let frames = [unhex("810548656c6c6f"), unhex("010348656c"), unhex("80026c6f")].concat();
    for cut in 0..=frames.len() {
        let mut r = frame::FrameReader::default();
        r.add(&frames[..cut]);
        let mut seen = Vec::new();
        while let Ok(Some(f)) = r.next(1 << 20) {
            seen.push(f);
        }
        r.add(&frames[cut..]);
        while let Ok(Some(f)) = r.next(1 << 20) {
            seen.push(f);
        }
        compare!(seen.len(), 3);
        compare!(seen[0].payload.clone(), b"Hello".to_vec());
        verify!(!seen[1].fin && seen[1].op == frame::TEXT);
        verify!(seen[2].fin && seen[2].op == frame::CONTINUATION);
    }
    let big = frame::encode(frame::BINARY, &vec![b'x'; 70000], true, None);
    compare!(big[1], 0x80 | 127);
    let mid = frame::encode(frame::BINARY, &[b'x'; 300], true, None);
    compare!(mid[1], 0x80 | 126);
});

rdil_test!(WsCodec, bad_frames, {
    let bad = |bytes: Vec<u8>, want: i32| {
        let mut r = frame::FrameReader::default();
        r.add(&bytes);
        matches!(r.next(1000), Err((code, _)) if code == want)
    };
    verify!(bad(unhex("8185000000004142434445"), ws::PROTOCOL_ERROR));
    verify!(bad([unhex("097e0100"), vec![b'x'; 256]].concat(), ws::PROTOCOL_ERROR));
    verify!(bad(unhex("c10141"), ws::PROTOCOL_ERROR));
    verify!(bad(unhex("837e0400"), ws::PROTOCOL_ERROR));
    verify!(bad(unhex("827e2710"), ws::TOO_BIG));
});

rdil_test!(WsCodec, huge_length_without_a_ceiling_waits, {
    let mut r = frame::FrameReader::default();
    r.add(&[unhex("827fffffffffffffffff"), b"abcdef".to_vec()].concat());
    verify!(matches!(r.next(usize::MAX), Ok(None)));
});

rdil_test!(WsCodec, utf8, {
    verify!(frame::valid_utf8(b"plain"));
    verify!(frame::valid_utf8("caf\u{e9} \u{1f600}".as_bytes()));
    verify!(!frame::valid_utf8(b"\xc3"));
    verify!(!frame::valid_utf8(b"\xc0\xaf"));
    verify!(!frame::valid_utf8(b"\xed\xa0\x80"));
    verify!(!frame::valid_utf8(b"\xff"));
    compare!(rdil_net::md::sha1(b"abc").len(), 20);
});

rdil_test!(WsCodec, close_reason_cut_between_characters, {
    let reason = format!("{}\u{e9}tail", "a".repeat(122));
    let cut = frame::utf8_prefix(&reason, 123);
    compare!(cut.len(), 122);
    compare!(frame::utf8_prefix(&format!("{}\u{1f600}", "a".repeat(121)), 123).len(), 121);
    compare!(frame::utf8_prefix("done", 123), "done");
    compare!(frame::utf8_prefix(&"b".repeat(123), 123).len(), 123);
});

rdil_test!(WsCodec, close_codes, {
    for c in [1000, 1001, 1002, 1003, 1007, 1008, 1009, 1010, 1011, 1012, 1013, 1014, 3000, 4999] {
        verify2!(frame::valid_close_code(c), c.to_string());
    }
    for c in [0, 999, 1004, 1005, 1006, 1015, 1016, 2000, 2999, 5000, 65535] {
        verify2!(!frame::valid_close_code(c), c.to_string());
    }
});

//-----------------------------------------------------------------------------
// Against the server
//-----------------------------------------------------------------------------

rdil_test!(Ws, echo_text_and_binary, {
    let mut cx = cx();
    let w = Watch::new(&mut cx, &at("/echo"), plain());
    verify!(w.s.send_text("queued before it opened"));
    verify!(until(&mut cx, 3000, |_| w.w.borrow().opened));
    compare!(w.s.state(), State::Open);
    compare!(w.s.handshake_status(), 101);
    w.s.send_text("h\u{e9}llo");
    w.s.send_binary(&[0, 1, 2, 3]);
    verify!(until(&mut cx, 3000, |_| w.w.borrow().got.len() >= 3));
    {
        let x = w.w.borrow();
        compare!(x.got[0].text(), "queued before it opened");
        compare!(x.got[1].text(), "h\u{e9}llo");
        verify!(!x.got[1].binary);
        verify!(x.got[2].binary);
        compare!(x.got[2].data.clone(), vec![0u8, 1, 2, 3]);
    }
    w.s.close(ws::NORMAL, "done");
    verify!(until(&mut cx, 3000, |_| w.w.borrow().closed));
    compare!(w.w.borrow().code, ws::NORMAL);
    verify!(w.w.borrow().errors.is_empty());
    compare!(w.s.state(), State::Closed);
    verify!(until(&mut cx, 1000, |_| server_log().contains("close 1000 done")));
});

rdil_test!(Ws, handler_replacing_itself_survives_the_call, {
    let mut cx = cx();
    let s = Socket::open(&mut cx, &at("/echo"), plain());
    let opened = Rc::new(RefCell::new(false));
    let o2 = opened.clone();
    s.on_open(&mut cx, move |_, _| *o2.borrow_mut() = true);
    let second = Rc::new(RefCell::new(0));
    let seen_alive = Rc::new(RefCell::new(false));
    let guard = Rc::new(String::from("alive"));
    let (s2, sec, sa, g) = (s.clone(), second.clone(), seen_alive.clone(), guard.clone());
    s.on_message(&mut cx, move |cx, _| {
        let sec2 = sec.clone();
        s2.on_message(cx, move |_, _| *sec2.borrow_mut() += 1);
        *sa.borrow_mut() = g.as_str() == "alive";
    });
    drop(guard);
    verify!(until(&mut cx, 3000, |_| *opened.borrow()));
    s.send_text("one");
    s.send_text("two");
    verify!(until(&mut cx, 3000, |_| *second.borrow() >= 1));
    verify!(*seen_alive.borrow());
    s.close(ws::NORMAL, "done");
});

rdil_test!(Ws, subprotocol, {
    let mut cx = cx();
    let mut o = plain();
    o.protocols = vec!["chat.v1".into(), "chat.v2".into()];
    o.origin = "https://app.example".into();
    let w = Watch::new(&mut cx, &at("/proto"), o);
    verify!(until(&mut cx, 3000, |_| w.w.borrow().opened));
    compare!(w.w.borrow().protocol.clone(), "chat.v2");
    compare!(w.s.protocol(), "chat.v2");
    verify!(until(&mut cx, 1000, |_| server_log().contains("open /proto origin=https://app.example")));
});

rdil_test!(Ws, refused_handshake, {
    let mut cx = cx();
    let w = Watch::new(&mut cx, &at("/reject"), plain());
    verify!(until(&mut cx, 3000, |_| w.w.borrow().closed));
    verify!(!w.w.borrow().opened);
    compare!(w.w.borrow().code, ws::ABNORMAL);
    compare!(w.w.borrow().errors.len(), 1);
    compare!(w.s.handshake_status(), 403);
});

rdil_test!(Ws, server_closes, {
    let mut cx = cx();
    let w = Watch::new(&mut cx, &at("/close"), plain());
    verify!(until(&mut cx, 3000, |_| w.w.borrow().closed));
    compare!(w.w.borrow().code, 4000);
    compare!(w.w.borrow().reason.clone(), "bye");
    verify!(w.w.borrow().errors.is_empty());
});

rdil_test!(Ws, fragments_reassembled, {
    let mut cx = cx();
    let w = Watch::new(&mut cx, &at("/big"), plain());
    verify!(until(&mut cx, 3000, |_| !w.w.borrow().got.is_empty()));
    let x = w.w.borrow();
    compare!(x.got[0].data.len(), 300000);
    verify!(x.got[0].binary);
    compare!(x.got[0].data[0], b'a');
    compare!(x.got[0].data[299999], b'c');
});

rdil_test!(Ws, server_ping_is_answered, {
    let mut cx = cx();
    let w = Watch::new(&mut cx, &at("/ping"), plain());
    verify!(until(&mut cx, 3000, |_| !w.w.borrow().got.is_empty()));
    compare!(w.w.borrow().got[0].text(), "pong:are you there");
});

rdil_test!(Ws, client_ping, {
    if winhttp() {
        skip!("WinHTTP offers no way to send a ping of the app's");
    }
    let mut cx = cx();
    let w = Watch::new(&mut cx, &at("/echo"), plain());
    verify!(until(&mut cx, 3000, |_| w.w.borrow().opened));
    verify!(w.s.ping(b"hello?"));
    verify!(until(&mut cx, 3000, |_| server_log().contains("ping hello?")));
});

rdil_test!(Ws, bad_utf8_closes_1007, {
    if winhttp() {
        skip!("WinHTTP hands text over without checking it");
    }
    let mut cx = cx();
    let w = Watch::new(&mut cx, &at("/badutf8"), plain());
    verify!(until(&mut cx, 3000, |_| w.w.borrow().closed));
    compare!(w.w.borrow().code, ws::INVALID_PAYLOAD);
    compare!(w.w.borrow().errors.len(), 1);
});

rdil_test!(Ws, masked_server_frame_closes_1002, {
    if winhttp() {
        skip!("WinHTTP checks frames itself, and says so its own way");
    }
    let mut cx = cx();
    let w = Watch::new(&mut cx, &at("/masked"), plain());
    verify!(until(&mut cx, 3000, |_| w.w.borrow().closed));
    compare!(w.w.borrow().code, ws::PROTOCOL_ERROR);
});

rdil_test!(Ws, close_with_a_reserved_code_closes_1002, {
    if winhttp() {
        skip!("WinHTTP refuses the code itself, and reports 1006");
    }
    let mut cx = cx();
    let w = Watch::new(&mut cx, &at("/badclose"), plain());
    verify!(until(&mut cx, 3000, |_| w.w.borrow().closed));
    compare!(w.w.borrow().code, ws::PROTOCOL_ERROR);
    compare!(w.w.borrow().errors.len(), 1);
});

rdil_test!(Ws, close_waits_five_seconds_at_most, {
    let mut cx = cx();
    let w = Watch::new(&mut cx, &at("/silent"), plain());
    verify!(until(&mut cx, 3000, |_| w.w.borrow().opened));
    let t0 = Instant::now();
    w.s.close(ws::NORMAL, "hello?");
    verify!(until(&mut cx, 8000, |_| w.w.borrow().closed));
    let s = t0.elapsed().as_secs_f64();
    verify2!((4.5..7.0).contains(&s), s.to_string());
    verify!(w.w.borrow().errors.is_empty());
});

rdil_test!(Ws, keepalive_pings_while_quiet, {
    if winhttp() {
        skip!("WinHTTP keeps the connection alive itself");
    }
    let mut cx = cx();
    let mark = server_log().len();
    let mut o = plain();
    o.ping_interval_ms = 250;
    let w = Watch::new(&mut cx, &at("/echo"), o);
    verify!(until(&mut cx, 3000, |_| w.w.borrow().opened));
    let t0 = Instant::now();
    until(&mut cx, 1100, |_| false);
    let s = t0.elapsed().as_secs_f64();
    std::thread::sleep(std::time::Duration::from_millis(100));
    let log = server_log();
    let n = log[mark.min(log.len())..].matches("ping \n").count() as f64;
    let want = s / 0.25;
    verify2!(n >= want - 2.0 && n <= want + 2.0, format!("{n} keep-alive pings in {s} s at 250 ms"));
});

rdil_test!(Ws, an_unanswered_handshake_times_out, {
    let mut cx = cx();
    let l = std::net::TcpListener::bind("127.0.0.1:0");
    verify!(l.is_ok());
    let l = l.expect("bound");
    let port = l.local_addr().map(|a| a.port()).unwrap_or(0);
    let mut o = plain();
    o.connect_timeout_ms = 600;
    let t0 = Instant::now();
    {
        let w = Watch::new(&mut cx, &format!("ws://127.0.0.1:{port}/"), o);
        verify!(until(&mut cx, 5000, |_| w.w.borrow().closed));
        let s = t0.elapsed().as_secs_f64();
        verify2!((0.5..2.5).contains(&s), format!("broken off after {s} s"));
        verify!(!w.w.borrow().opened);
        verify!(!w.w.borrow().errors.is_empty());
    }
    drop(l);
});

rdil_test!(Ws, cookies_both_ways, {
    let mut cx = cx();
    let jar = Jar::make(&mut cx, "");
    jar.set_from("http://127.0.0.1/", "sid=42");
    let mut o = plain();
    o.cookie_jar = Some(jar.clone());
    let w = Watch::new(&mut cx, &at("/cookie"), o.clone());
    verify!(until(&mut cx, 3000, |_| !w.w.borrow().got.is_empty()));
    compare!(w.w.borrow().got[0].text(), "sid=42");
    let set = Watch::new(&mut cx, &at("/setcookie"), o);
    verify!(until(&mut cx, 3000, |_| set.w.borrow().opened));
    verify!(jar.header_for("http://127.0.0.1/").contains("ws=1"));
});

rdil_test!(Ws, dropping_the_handle_closes, {
    let mut cx = cx();
    verify!(until(&mut cx, 8000, |_| ws::open_count() == 0));
    let before = ws::open_count();
    {
        let w = Watch::new(&mut cx, &at("/echo"), plain());
        verify!(until(&mut cx, 3000, |_| w.w.borrow().opened));
        compare!(ws::open_count(), before + 1);
    }
    verify!(until(&mut cx, 3000, |_| server_log().contains("close 1001")));
    verify!(until(&mut cx, 3000, |_| ws::open_count() == before));
});

rdil_test!(Ws, cleartext_must_be_asked_for, {
    let mut cx = cx();
    let w = Watch::new(&mut cx, &at("/echo"), Options::default());
    verify!(until(&mut cx, 3000, |_| w.w.borrow().closed));
    compare!(w.w.borrow().errors.len(), 1);
    verify!(!w.w.borrow().opened);
});

rdil_test!(Ws, a_line_break_in_the_handshake_is_refused, {
    let mut cx = cx();
    let mut bad: Vec<(&str, Options)> = Vec::new();
    let mut o = plain();
    o.headers.set("X-Token", "abc\r\nX-Injected: 1");
    bad.push(("a header value", o));
    let mut o = plain();
    o.origin = "https://a.example\r\nX-Injected: 1".into();
    bad.push(("the origin", o));
    let mut o = plain();
    o.protocols = vec!["chat".into(), "v2\r\nX-Injected: 1".into()];
    bad.push(("a subprotocol", o));
    let mut o = plain();
    o.protocols = vec!["two words".into()];
    bad.push(("a subprotocol that is no token", o));
    for (what, o) in bad {
        let w = Watch::new(&mut cx, &at("/echo"), o);
        verify2!(until(&mut cx, 3000, |_| w.w.borrow().closed), what);
        compare!(w.w.borrow().errors.len(), 1);
        verify2!(!w.w.borrow().opened, what);
    }
});

rdil_test!(Ws, a_space_and_utf8_in_the_path_are_escaped_on_the_wire, {
    let mut cx = cx();
    let w = Watch::new(&mut cx, &at("/echo room/\u{e9}?q=a b"), plain());
    verify!(until(&mut cx, 3000, |_| w.w.borrow().opened));
    verify2!(until(&mut cx, 3000, |_| server_log().contains("open /echo%20room/%C3%A9?q=a%20b ")), server_log());
});

rdil_test!(Ws, through_an_ntlm_proxy, {
    let mut cx = cx();
    let mut o = plain();
    o.proxy = format!("http://DOM%5Calice:s3cret@127.0.0.1:{NTLM}");
    let w = Watch::new(&mut cx, &via_proxy("/echo"), o);
    verify!(until(&mut cx, 5000, |_| w.w.borrow().opened));
    w.s.send_text("tunnelled");
    verify!(until(&mut cx, 3000, |_| !w.w.borrow().got.is_empty()));
    compare!(w.w.borrow().got[0].text(), "tunnelled");
});

rdil_test!(Ws, proxy_refuses, {
    let mut cx = cx();
    let mut o = plain();
    o.proxy = format!("127.0.0.1:{NTLM}");
    let w = Watch::new(&mut cx, &via_proxy("/echo"), o);
    verify!(until(&mut cx, 5000, |_| w.w.borrow().closed));
    compare!(w.s.handshake_status(), 407);
});

#[allow(dead_code)]
fn unused(_: Error) {}

rdil_test_main!();
