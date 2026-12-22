//! Documents from the network (DIL's dil_dyn_net.cpp): a capped GET, the signature the
//! response carries or the one beside the document, and the build.

use crate::sign::has_trusted_key;
use rdil_net::{Method, Request, Response, chunk_handler};
use rdil_ui::Cx;
use rdil_ui::ItemId;
use rdil_ui::dynamic::{BuildLimits, BuildReport, Store, Tree, build};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

/// A fetched document built, or None and why.
pub type Loaded = Box<dyn FnOnce(&mut Cx, Option<Tree>, BuildReport)>;

/// build(), when the signature verifies or no key is set; else None and why.
pub fn build_signed(text: &[u8], signature: &[u8], report: &mut BuildReport, store: Option<Rc<RefCell<Store>>>, limits: &BuildLimits) -> Option<Tree> {
    if has_trusted_key() && !crate::sign::verify_signature(text, signature) {
        report.errors.push(if signature.is_empty() { "(signature): the document is not signed, and a key is set".into() } else { "(signature): it does not match the document and the key".into() });
        return None;
    }
    build(text, report, store, limits)
}

fn failure(r: &Response) -> String {
    if r.error != rdil_net::Error::None {
        return if r.message.is_empty() { "no answer".into() } else { r.message.clone() };
    }
    format!("HTTP {}{}", r.status, if r.status_text.is_empty() { String::new() } else { format!(" {}", r.status_text) })
}

fn fail(cx: &mut Cx, done: Loaded, why: String) {
    done(cx, None, BuildReport { errors: vec![why], nodes: 0 });
}

#[derive(Default)]
struct Capped {
    body: Vec<u8>,
    over: bool,
    handle: Option<rdil_net::Handle>,
}

/// A GET whose body is kept as it arrives and broken off the moment it passes `cap`: a
/// server cannot make it hold more than that.
fn get_capped(cx: &mut Cx, url: &str, cap: usize, done: impl FnOnce(&mut Cx, &Response, Vec<u8>, bool) + 'static) {
    let st = Arc::new(Mutex::new(Capped::default()));
    let mut r = Request::new(Method::Get, url);
    let st2 = st.clone();
    r.on_chunk = Some(chunk_handler(move |_cx, data| {
        let mut s = st2.lock().unwrap_or_else(|e| e.into_inner());
        if s.over {
            return;
        }
        if s.body.len() + data.len() > cap {
            s.over = true;
            s.body = Vec::new();
            if let Some(h) = &s.handle {
                h.cancel();
            }
            return;
        }
        s.body.extend_from_slice(data);
    }));
    let st3 = st.clone();
    let h = rdil_net::send(cx, r, move |cx, resp| {
        let (body, over) = {
            let mut s = st3.lock().unwrap_or_else(|e| e.into_inner());
            s.handle = None;
            (std::mem::take(&mut s.body), s.over)
        };
        done(cx, resp, body, over);
    });
    st.lock().unwrap_or_else(|e| e.into_inner()).handle = Some(h);
}

/// The detached signature beside a document: "<path>.sig", the query and fragment kept
/// after it ("home.json?v=2" -> "home.json.sig?v=2").
pub fn sig_url(url: &str) -> String {
    match url.find(['?', '#']) {
        None => format!("{url}.sig"),
        Some(cut) => format!("{}.sig{}", &url[..cut], &url[cut..]),
    }
}

/// GETs `url` and builds what comes back, on the frame thread. The signature is the
/// response's X-Dil-Signature header (base64), or else `url` + ".sig", fetched only when a
/// key is set.
pub fn fetch(cx: &mut Cx, url: &str, done: Loaded, store: Option<Rc<RefCell<Store>>>, limits: BuildLimits) {
    // plain http carries a document anyone on the way may rewrite: refused, in the
    // document's words, before anything is sent
    if url.starts_with("http://") {
        fail(cx, done, format!("(network): {url}: a document over plain http is refused; use https"));
        return;
    }
    let cap = limits.max_bytes;
    let u = url.to_string();
    get_capped(cx, url, cap, move |cx, r, body, over| {
        if over {
            fail(cx, done, format!("(document): over the limit of {cap} bytes"));
            return;
        }
        if !r.ok() {
            fail(cx, done, format!("(network): {u}: {}", failure(r)));
            return;
        }
        let header = r.header("X-Dil-Signature");
        if !has_trusted_key() || !header.is_empty() {
            let mut rep = BuildReport::default();
            let t = build_signed(&body, header.as_bytes(), &mut rep, store, &limits);
            done(cx, t, rep);
            return;
        }
        // no header: the signature beside the document, 64 bytes raw or its base64
        let where_ = sig_url(&u);
        let w2 = where_.clone();
        get_capped(cx, &where_, 1024, move |cx, s, sig, sig_over| {
            if sig_over {
                fail(cx, done, format!("(signature): {w2}: not a signature (over 1024 bytes)"));
                return;
            }
            if !s.ok() {
                fail(cx, done, format!("(signature): {w2}: {}", failure(s)));
                return;
            }
            let mut rep = BuildReport::default();
            let t = build_signed(&body, &sig, &mut rep, store, &limits);
            done(cx, t, rep);
        });
    });
}

/// `Host { source: "https://..." }`: lets the Host fetch (what rdilc calls when `source` may
/// be an address).
pub fn allow_network(cx: &mut Cx, host: ItemId) {
    cx.tree.allow_host_network(host, |cx, id, url, seq| {
        fetch(cx, url, Box::new(move |_cx, t, r| rdil_ui::dynamic::finish_load(id, t, r, seq)), None, BuildLimits::default());
    });
}
