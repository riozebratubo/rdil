//! DIL's tests/net-core/tcp_send_test.cpp and tcp_server_test.cpp: rdil-net's TCP socket
//! sends everything it is given, once each and in order, however the kernel takes it; a
//! server accepts, and both sides hear what the other says.
//!
//! DIL's send test also swaps Winsock's send() for one that refuses every seventh call
//! (import-table interposition, a C++ link trick): here the kernel's own refusals on an 8 MB
//! write are what exercise the queue. The slow-lookup case (a getaddrinfo stand-in) is not
//! carried over: std resolves names itself.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-net-core/tcp

use rdil_core::PostHost;
use rdil_net::sock;
use rdil_net::tcp::{Events, Options, Server, ServerOptions, Socket, State};
use rdil_test::{compare, rdil_test, rdil_test_main, verify, verify2};
use rdil_ui::Cx;
use std::cell::RefCell;
use std::io::Read;
use std::net::TcpListener;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn byte_at(i: usize) -> u8 {
    (i * 7 + i / 251) as u8
}

fn cx() -> Cx {
    let mut cx = Cx::new();
    cx.posted().set_wake(|| {});
    cx
}

fn pump_until(cx: &mut Cx, ms: u64, mut done: impl FnMut() -> bool) -> bool {
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_millis(ms) {
        rdil_net::pump(cx);
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    done()
}

fn round_trip(total: usize, chunk: usize, what: &str) {
    let mut cx = cx();
    let l = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = l.local_addr().map(|a| a.port()).unwrap_or(0);
    let got = Arc::new(AtomicUsize::new(0));
    let bad = Arc::new(AtomicBool::new(false));
    let (g, b) = (got.clone(), bad.clone());
    let reader = std::thread::spawn(move || {
        let Ok((mut c, _)) = l.accept() else { return };
        let mut buf = vec![0u8; 8192];
        let mut at = 0;
        while at < total {
            let n = match c.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            for &x in &buf[..n] {
                if x != byte_at(at) {
                    b.store(true, Ordering::SeqCst);
                }
                at += 1;
            }
            g.store(at, Ordering::SeqCst);
        }
    });
    let up = Rc::new(RefCell::new(false));
    let u2 = up.clone();
    let ev = Events { on_connected: Some(Box::new(move |_| *u2.borrow_mut() = true)), ..Events::default() };
    let s = Socket::connect(&mut cx, "127.0.0.1", port as i32, Options::default(), ev);
    verify2!(pump_until(&mut cx, 20000, || *up.borrow()), format!("{what}: connects"));
    let data: Vec<u8> = (0..total).map(byte_at).collect();
    let mut sent = true;
    for c in data.chunks(chunk) {
        sent = s.send(c) && sent;
    }
    verify2!(sent, format!("{what}: every write is taken"));
    pump_until(&mut cx, 20000, || got.load(Ordering::SeqCst) >= total);
    let _ = reader.join();
    s.close();
    verify2!(got.load(Ordering::SeqCst) == total, format!("{what}: every byte arrives ({} of {total})", got.load(Ordering::SeqCst)));
    verify2!(!bad.load(Ordering::SeqCst), format!("{what}: once each, in order"));
}

rdil_test!(Tcp, eight_mb_in_one_write, {
    round_trip(8 << 20, 8 << 20, "8 MB in one write");
});

rdil_test!(Tcp, two_mb_in_writes_of_10000, {
    round_trip(2 << 20, 10000, "2 MB in writes of 10,000");
});

rdil_test!(Tcp, a_hundred_writes_of_a_byte, {
    round_trip(100, 1, "100 writes of a byte");
});

rdil_test!(Tcp, server_and_client_talk, {
    let mut cx = cx();
    let accepted: Rc<RefCell<Vec<Arc<Socket>>>> = Rc::default();
    let heard_server: Rc<RefCell<Vec<u8>>> = Rc::default();
    let (acc, hs) = (accepted.clone(), heard_server.clone());
    let server = Server::listen(&mut cx, 0, ServerOptions::default(), move |cx, s| {
        let hs2 = hs.clone();
        let echo = s.clone();
        s.set_events(cx, Events {
            on_data: Some(Box::new(move |_, d| {
                hs2.borrow_mut().extend_from_slice(d);
                echo.send(d);
            })),
            ..Events::default()
        });
        acc.borrow_mut().push(s);
    });
    verify!(server.is_ok());
    let server = server.expect("listening");
    verify!(server.port() > 0);
    let heard: Rc<RefCell<Vec<u8>>> = Rc::default();
    let closed = Rc::new(RefCell::new(None::<String>));
    let (h2, c2) = (heard.clone(), closed.clone());
    let client = Socket::connect(&mut cx, "127.0.0.1", server.port(), Options::default(), Events {
        on_data: Some(Box::new(move |_, d| h2.borrow_mut().extend_from_slice(d))),
        on_closed: Some(Box::new(move |_, why| *c2.borrow_mut() = Some(why.to_string()))),
        ..Events::default()
    });
    verify!(pump_until(&mut cx, 5000, || client.state() == State::Connected && !accepted.borrow().is_empty()));
    verify!(client.send(b"hello, server"));
    verify!(pump_until(&mut cx, 5000, || heard.borrow().len() >= 13));
    compare!(heard_server.borrow().clone(), b"hello, server".to_vec());
    compare!(heard.borrow().clone(), b"hello, server".to_vec());
    verify!(client.peer().starts_with("127.0.0.1:"));
    accepted.borrow()[0].close();
    verify!(pump_until(&mut cx, 5000, || closed.borrow().is_some()));
    compare!(closed.borrow().clone().unwrap_or_default(), "");
    compare!(client.state(), State::Closed);
    server.close();
});

rdil_test!(Tcp, a_port_in_use_is_refused, {
    let mut cx = cx();
    let l = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = l.local_addr().map(|a| a.port() as i32).unwrap_or(0);
    let r = Server::listen(&mut cx, port, ServerOptions::default(), |_, _| {});
    verify!(r.is_err());
    verify!(Server::listen(&mut cx, 70000, ServerOptions::default(), |_, _| {}).is_err());
});

rdil_test!(Tcp, connection_refused_says_so, {
    let mut cx = cx();
    let port = TcpListener::bind("127.0.0.1:0").ok().and_then(|l| l.local_addr().ok()).map(|a| a.port() as i32).unwrap_or(1);
    let why = Rc::new(RefCell::new(None::<String>));
    let w2 = why.clone();
    let _s = Socket::connect(&mut cx, "127.0.0.1", port, Options { connect_timeout_ms: 2000, ..Options::default() }, Events { on_closed: Some(Box::new(move |_, w| *w2.borrow_mut() = Some(w.to_string()))), ..Events::default() });
    verify!(pump_until(&mut cx, 5000, || why.borrow().is_some()));
    verify!(!why.borrow().clone().unwrap_or_default().is_empty());
});

rdil_test!(Sock, blocking_stream_and_listener, {
    let l = sock::Listener::listen(0, "127.0.0.1");
    verify!(l.is_ok());
    let l = l.expect("listening");
    let port = l.local_port();
    let t = std::thread::spawn(move || {
        let mut c = l.accept(3000);
        let mut buf = [0u8; 5];
        let ok = c.read_exact(&mut buf);
        c.write_all(b"world");
        (ok, buf)
    });
    let s = sock::Stream::connect("127.0.0.1", port, 2000);
    verify!(s.is_ok());
    let mut s = s.expect("connected");
    verify!(s.peer_is_loopback());
    verify!(s.write_all(b"hello"));
    let mut back = [0u8; 5];
    verify!(s.read_exact(&mut back));
    compare!(&back, b"world");
    let (ok, buf) = t.join().expect("the server thread");
    verify!(ok);
    compare!(&buf, b"hello");
    let quiet = sock::Listener::listen(0, "127.0.0.1").expect("listening");
    let t0 = Instant::now();
    verify!(!quiet.accept(200).valid());
    verify!(t0.elapsed() >= Duration::from_millis(150));
});

rdil_test!(Sock, datagrams, {
    let a = sock::Datagram::open(0, false, false).expect("a");
    let b = sock::Datagram::open(0, false, false).expect("b");
    verify!(a.send_to("127.0.0.1", b.local_port(), b"ping"));
    let got = b.receive(2000);
    verify!(got.is_some());
    let (bytes, host, port) = got.unwrap_or_default();
    compare!(bytes, b"ping".to_vec());
    compare!(host, "127.0.0.1");
    compare!(port, a.local_port());
    verify!(b.receive(100).is_none());
});

rdil_test!(Udp, socket_and_interfaces, {
    let mut cx = cx();
    let got: Rc<RefCell<Vec<rdil_net::udp::Datagram>>> = Rc::default();
    let g2 = got.clone();
    let s = rdil_net::udp::Socket::open(&mut cx, &rdil_net::udp::Options { bind_address: "127.0.0.1".into(), ..Default::default() }, move |_, d| g2.borrow_mut().push(d.clone()));
    verify!(s.is_ok());
    let s = s.expect("open");
    let o = sock::Datagram::open(0, false, false).expect("sender");
    verify!(o.send_to("127.0.0.1", s.local_port(), b"hello udp"));
    verify!(pump_until(&mut cx, 3000, || !got.borrow().is_empty()));
    compare!(got.borrow()[0].bytes.clone(), b"hello udp".to_vec());
    compare!(got.borrow()[0].from_port, o.local_port());
    let ifs = rdil_net::udp::interfaces();
    verify!(ifs.iter().any(|i| i.loopback && i.address == "127.0.0.1"));
});

rdil_test_main!();
