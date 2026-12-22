//! DIL's tests/runtime-dyn DynNet and DynSign's key gate: documents fetched through rdil-net
//! from a backend that is not a network (DIL's dyn_net_fake.cpp), the signature checked
//! where it travels -- the X-Dil-Signature header, or "<url>.sig" -- and plain http refused.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-runtime-dyn/dyn_net

use rdil_dyn::{build_signed, clear_trusted_key, fetch, set_trusted_key, verify_signature};
use rdil_net::backend::{Backend, Transfer};
use rdil_net::Request;
use rdil_test::screen::Screen;
use rdil_test::*;
use rdil_test_runtime_dyn::dyn_screen::DynScreen;
use rdil_ui::dynamic::{BuildLimits, BuildReport, Tree};
use std::cell::RefCell;
use std::rc::Rc;

const DOC: &str = r#"{"type":"Text","text":"signed"}"#;
const SIG: &str = "RYiAKxWzCWADwybmBnrbbG6arJfbbiXzTnghgy8XFCV9gOwls8ds+ink46Rn98hq7RTq81jGRur5UYEf2SZLDw==";
const PEM: &str = "-----BEGIN PUBLIC KEY-----\nMCowBQYDK2VwAyEA11qYAYKxCrfVS/7TyWQHOg7hcvPapiMlrwIaaPcHURo=\n-----END PUBLIC KEY-----\n";

fn b64(s: &str) -> Vec<u8> {
    const A: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let (mut acc, mut bits, mut out) = (0u32, 0, Vec::new());
    for c in s.chars().filter(|&c| c != '=') {
        acc = (acc << 6) | A.find(c).unwrap_or(0) as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}

fn perform(r: &Request, t: &mut dyn Transfer) {
    let path = r.url.split("://").nth(1).and_then(|u| u.find('/').map(|i| u[i..].to_string())).unwrap_or_default();
    let path = path.split(['?', '#']).next().unwrap_or("").to_string();
    let (mut status, mut body, mut sig) = (200, Vec::new(), None);
    match path.as_str() {
        "/header.json" => {
            body = DOC.as_bytes().to_vec();
            sig = Some(SIG);
        }
        "/beside.json" | "/unsigned.json" => body = DOC.as_bytes().to_vec(),
        "/beside.json.sig" => body = b64(SIG),
        "/forged.json" => {
            body = br#"{"type":"Text","text":"forged"}"#.to_vec();
            sig = Some(SIG);
        }
        "/big.json" => body = format!(r#"{{"type":"Text","text":"{}"}}"#, "x".repeat(4000)).into_bytes(),
        _ => status = 404,
    }
    let out = t.out();
    out.status = status;
    out.status_text = if status == 404 { "Not Found".into() } else { "OK".into() };
    if let Some(s) = sig {
        out.headers.add("X-Dil-Signature", s);
    }
    t.answering();
    if !body.is_empty() {
        t.push(&body);
    }
}

fn install() {
    rdil_net::backend::set(Some(Backend { perform, log_enabled: || false, log: |_| {}, reachability: |_| false, watch_reachability: |_| {}, unwatch_reachability: || {}, reachability_foreground: |_| {} }));
}

type Fetched = Rc<RefCell<Option<(Option<Tree>, BuildReport)>>>;

/// GETs https://docs.example<path>, running frames until it answers.
fn fetch_now(s: &mut Screen<DynScreen>, url: &str, lim: BuildLimits) -> (Option<Tree>, BuildReport) {
    let got: Fetched = Rc::new(RefCell::new(None));
    let g = got.clone();
    fetch(s.cx(), url, Box::new(move |_cx, t, r| *g.borrow_mut() = Some((t, r))), None, lim);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while got.borrow().is_none() && std::time::Instant::now() < until {
        // (a host's frame delivers what the network answered: a Screen asks for it)
        rdil_net::pump(s.cx());
        s.frames(1);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    got.borrow_mut().take().unwrap_or((None, BuildReport { errors: vec!["(test): no answer".into()], nodes: 0 }))
}

fn at(path: &str) -> String {
    format!("https://docs.example{path}")
}

rdil_test!(DynNet, fetch_checks_the_signature_where_it_travels, {
    install();
    let mut s: Screen<DynScreen> = Screen::new();
    clear_trusted_key();
    let (t, r) = fetch_now(&mut s, &at("/unsigned.json"), BuildLimits::default());
    verify2!(t.is_some(), r.summary());
    verify!(set_trusted_key(PEM));
    let (h, r) = fetch_now(&mut s, &at("/header.json"), BuildLimits::default());
    verify2!(h.is_some(), r.summary());
    let (b, r) = fetch_now(&mut s, &at("/beside.json"), BuildLimits::default()); // no header: <url>.sig
    verify2!(b.is_some(), r.summary());
    let (u, r) = fetch_now(&mut s, &at("/unsigned.json"), BuildLimits::default()); // .sig is a 404
    verify!(u.is_none());
    verify2!(r.summary().contains("(signature)"), r.summary());
    let (f, r) = fetch_now(&mut s, &at("/forged.json"), BuildLimits::default());
    verify!(f.is_none());
    verify2!(r.summary().contains("does not match"), r.summary());
    let (m, r) = fetch_now(&mut s, &at("/missing.json"), BuildLimits::default());
    verify!(m.is_none());
    verify2!(r.summary().contains("404"), r.summary());
    clear_trusted_key();
    let (big, r) = fetch_now(&mut s, &at("/big.json"), BuildLimits { max_bytes: 1024, ..BuildLimits::default() });
    verify!(big.is_none());
    verify2!(r.summary().contains("over the limit"), r.summary());
    // shown like any tree
    let host = s.host();
    s.cx().tree.set_host_content(host, h);
    s.frames(2);
    let it = s.cx().tree.host(host).content().and_then(|t| t.item(0)).expect("shown");
    compare!(s.cx().tree.text(it).map(|x| x.text.clone()), Some("signed".to_string()));
    rdil_net::backend::set(None);
});

rdil_test!(DynNet, the_signature_url_keeps_the_query_and_http_is_refused, {
    install();
    let mut s: Screen<DynScreen> = Screen::new();
    verify!(set_trusted_key(PEM));
    compare!(rdil_dyn::sig_url("https://d/beside.json?v=2"), "https://d/beside.json.sig?v=2".to_string());
    let (q, r) = fetch_now(&mut s, &at("/beside.json?v=2"), BuildLimits::default());
    verify2!(q.is_some(), r.summary());
    clear_trusted_key();
    let (p, r) = fetch_now(&mut s, "http://docs.example/unsigned.json", BuildLimits::default());
    verify!(p.is_none());
    verify2!(r.summary().contains("plain http"), r.summary());
    verify!(set_trusted_key(PEM));
    let (k, r) = fetch_now(&mut s, "http://docs.example/header.json", BuildLimits::default());
    verify!(k.is_none());
    verify2!(r.summary().contains("plain http"), r.summary());
    clear_trusted_key();
    rdil_net::backend::set(None);
});

rdil_test!(DynSign, a_trusted_key_gates_documents, {
    clear_trusted_key();
    let mut r0 = BuildReport::default();
    verify!(build_signed(DOC.as_bytes(), b"", &mut r0, None, &BuildLimits::default()).is_some()); // no key: anything builds
    verify!(!set_trusted_key("not a key"));
    verify!(set_trusted_key(PEM));
    let mut r1 = BuildReport::default();
    verify2!(build_signed(DOC.as_bytes(), SIG.as_bytes(), &mut r1, None, &BuildLimits::default()).is_some(), r1.summary());
    let mut r2 = BuildReport::default();
    let more = format!("{DOC} ");
    verify!(build_signed(more.as_bytes(), SIG.as_bytes(), &mut r2, None, &BuildLimits::default()).is_none()); // a byte more
    verify2!(r2.summary().contains("signature"), r2.summary());
    let mut r3 = BuildReport::default();
    verify!(build_signed(DOC.as_bytes(), b"", &mut r3, None, &BuildLimits::default()).is_none());
    verify!(set_trusted_key("11qYAYKxCrfVS/7TyWQHOg7hcvPapiMlrwIaaPcHURo="));
    verify!(verify_signature(DOC.as_bytes(), &b64(SIG)));
    clear_trusted_key();
});

rdil_test!(DynHost, an_address_loads_through_the_network, {
    install();
    clear_trusted_key();
    let mut s: Screen<DynScreen> = Screen::new();
    s.frames(2);
    let h = s.sourced();
    s.call_with(|k, cx, c| k.set_layout_source(cx, c, at("/header.json")));
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while s.cx().tree.host(h).status() != rdil_ui::dynamic::STATUS_READY && std::time::Instant::now() < until {
        rdil_net::pump(s.cx());
        s.frames(1);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    compare!(s.cx().tree.host(h).status(), rdil_ui::dynamic::STATUS_READY);
    s.frames(2);
    let it = s.cx().tree.host(h).content().and_then(|t| t.item(0)).expect("shown");
    compare!(s.cx().tree.text(it).map(|x| x.text.clone()), Some("signed".to_string()));
    compare!(s.loads(), 1);
    rdil_net::backend::set(None);
});

rdil_test_main!();
