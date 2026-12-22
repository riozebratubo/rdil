//! rdil-net on Windows: WinHTTP (DIL's dil_net_win32.cpp), through rdil_sys::winhttp.
//!
//! One hop, no redirect following (the core does that), WinHTTP's cookies off (the jar is
//! rdil's), gzip decompressed as HttpURLConnection does, the system's proxy or the
//! request's, chunked framing written here, pins and a request's own CA checked in the
//! SENDING_REQUEST callback before a byte of the request goes out.

use super::{Backend, Transfer};
use crate::{Error, Headers, Method, Request, Url};
use rdil_sys::winhttp as wh;
use std::sync::Arc;

const CHUNK: usize = 16 * 1024;

pub const BACKEND: Backend = Backend {
    perform,
    log_enabled: super::env_log_enabled,
    log: super::stderr_log,
    reachability: crate::status::win32::reachability,
    watch_reachability: crate::status::win32::watch,
    unwatch_reachability: crate::status::win32::unwatch,
    reachability_foreground: |_| {},
};

pub(crate) fn classify(code: u32) -> Error {
    match code {
        wh::ERROR_NAME_NOT_RESOLVED => Error::Resolve,
        wh::ERROR_CANNOT_CONNECT => Error::Connect,
        wh::ERROR_TIMEOUT => Error::Timeout,
        wh::ERROR_SECURE_FAILURE | wh::ERROR_CLIENT_AUTH_CERT_NEEDED => Error::Tls,
        wh::ERROR_OPERATION_CANCELLED => Error::Cancelled,
        wh::ERROR_UNRECOGNIZED_SCHEME | wh::ERROR_INVALID_URL => Error::BadUrl,
        wh::ERROR_NOT_ENOUGH_MEMORY => Error::Internal,
        _ => Error::Io,
    }
}

fn winhttp_text(code: u32) -> &'static str {
    match code {
        wh::ERROR_NAME_NOT_RESOLVED => "the host name could not be resolved",
        wh::ERROR_CANNOT_CONNECT => "the connection was refused",
        wh::ERROR_TIMEOUT => "the request timed out",
        wh::ERROR_SECURE_FAILURE => "the secure connection could not be trusted",
        wh::ERROR_OPERATION_CANCELLED => "the request was cancelled",
        wh::ERROR_CONNECTION_ERROR => "the connection was broken",
        wh::ERROR_INVALID_SERVER_RESPONSE => "the server's answer was not HTTP",
        wh::ERROR_UNRECOGNIZED_SCHEME => "that is not a scheme WinHTTP speaks",
        wh::ERROR_INVALID_URL => "that is not a URL WinHTTP accepts",
        wh::ERROR_CLIENT_AUTH_CERT_NEEDED => "the server asked for a client certificate",
        wh::ERROR_NOT_ENOUGH_MEMORY => "out of memory",
        _ => "",
    }
}

pub(crate) fn message_for(code: u32, doing: &str) -> String {
    let text = winhttp_text(code);
    let mut s = if doing.is_empty() { String::new() } else { format!("{doing}: ") };
    s.push_str(if text.is_empty() { "the request failed" } else { text });
    s.push_str(&format!(" (WinHTTP {code})"));
    s
}

pub(crate) fn secure_text(flags: u32) -> String {
    let mut parts = Vec::new();
    for (bit, what) in [
        (wh::FLAG_CERT_REV_FAILED, "revocation could not be checked"),
        (wh::FLAG_INVALID_CERT, "the certificate is not valid"),
        (wh::FLAG_CERT_REVOKED, "the certificate was revoked"),
        (wh::FLAG_INVALID_CA, "the issuer is not trusted"),
        (wh::FLAG_CERT_CN_INVALID, "the certificate is for another host"),
        (wh::FLAG_CERT_DATE_INVALID, "the certificate has expired"),
        (wh::FLAG_SECURITY_CHANNEL_ERROR, "the handshake failed"),
    ] {
        if flags & bit != 0 {
            parts.push(what);
        }
    }
    parts.join(", ")
}

fn fail(t: &mut dyn Transfer, e: Error, message: String) {
    let out = t.out();
    out.error = e;
    out.message = message;
    out.status = 0;
    out.body.clear();
}

/// What a request's TLS asks, checked against the server's certificate: the pins, a CA of
/// its own, and the peer's pins reported. Ok when nothing was asked. Fills `pins` with
/// what the server's are (for Response::peer_pin / peer_cert).
pub(crate) fn tls_check(r: &Request) -> Option<(wh::TlsCheck, Arc<std::sync::Mutex<(String, String)>>)> {
    let tls = r.tls.clone();
    let wants = !tls.pins.is_empty() || tls.report_peer_pin || !tls.ca_pem.is_empty();
    if !wants {
        return None;
    }
    let seen = Arc::new(std::sync::Mutex::new((String::new(), String::new())));
    let s2 = seen.clone();
    let f: wh::TlsCheck = Box::new(move |cert| {
        let Some(cert) = cert else {
            // only asked to report: let it be
            return if tls.pins.is_empty() && tls.ca_pem.is_empty() { Ok(()) } else { Err("the server's certificate could not be read".to_string()) };
        };
        if !tls.ca_pem.is_empty() {
            cert.chains_to_pem(&tls.ca_pem)?;
        }
        if !tls.pins.is_empty() || tls.report_peer_pin {
            let (spki, whole) = crate::md::pins_of(cert.der());
            let peer = if spki.is_empty() { whole.clone() } else { spki.clone() };
            *s2.lock().unwrap_or_else(|p| p.into_inner()) = (peer.clone(), whole.clone());
            if !tls.pins.is_empty() && !tls.pins.iter().any(|w| *w == spki || *w == whole) {
                return Err(format!("the server's certificate does not match any pin (it is {peer})"));
            }
        }
        Ok(())
    });
    Some((f, seen))
}

fn request_headers(r: &Request, chunked: bool) -> String {
    let mut text = String::new();
    for h in &r.headers {
        text.push_str(&h.name);
        text.push_str(": ");
        text.push_str(&h.value);
        text.push_str("\r\n");
    }
    if chunked && !r.headers.has("Transfer-Encoding") {
        text.push_str("Transfer-Encoding: chunked\r\n");
    }
    text
}

/// WINHTTP_QUERY_RAW_HEADERS_CRLF taken apart: the status line, then a header a line, a
/// continuation line belonging to the header above it.
pub(crate) fn parse_headers(raw: &str, out: &mut Headers) {
    let mut list: Vec<(String, String)> = Vec::new();
    let mut first = true;
    for line in raw.split("\r\n") {
        if line.is_empty() {
            continue;
        }
        if first {
            first = false;
            continue;
        }
        if line.starts_with([' ', '\t']) {
            let more = line.trim_start_matches([' ', '\t']);
            if let (Some(last), false) = (list.last_mut(), more.is_empty()) {
                last.1 = if last.1.is_empty() { more.to_string() } else { format!("{} {}", last.1, more) };
            }
            continue;
        }
        let Some(colon) = line.find(':') else { continue };
        list.push((line[..colon].to_string(), line[colon + 1..].trim_start_matches([' ', '\t']).to_string()));
    }
    for (n, v) in list {
        out.add(&n, &v);
    }
}


fn last_error() -> u32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32
}

fn perform(r: &Request, t: &mut dyn Transfer) {
    let Some(url) = Url::parse(&r.url).filter(|u| u.scheme == "http" || u.scheme == "https") else {
        return fail(t, Error::BadUrl, format!("not an http or https URL: {}", r.url));
    };
    let Some(sess) = wh::session(&r.proxy) else {
        return fail(t, Error::Internal, message_for(last_error(), "WinHTTP would not start"));
    };
    let mut target = if url.path.is_empty() { "/".to_string() } else { url.path.clone() };
    if !url.query.is_empty() {
        target.push('?');
        target.push_str(&url.query);
    }
    let length = t.length();
    let has_body = length != 0 || matches!(r.method, Method::Post | Method::Put | Method::Patch);
    let chunked = has_body && !(0..=0xffff_fff0).contains(&length);

    let req = match wh::Request::open(sess, &url.host, url.effective_port() as u16, r.method.name(), &target, url.secure()) {
        Ok(q) => q,
        Err(e) => return fail(t, classify(e), message_for(e, "opening the request")),
    };
    req.plain_features();
    req.timeouts(r.connect_timeout_ms.max(0), r.read_timeout_ms.max(0));
    if !r.tls.ca_pem.is_empty() || !r.tls.verify {
        let mut relax = wh::SECURITY_FLAG_IGNORE_UNKNOWN_CA;
        if !r.tls.verify {
            relax |= wh::SECURITY_FLAG_IGNORE_CERT_CN_INVALID | wh::SECURITY_FLAG_IGNORE_CERT_DATE_INVALID | wh::SECURITY_FLAG_IGNORE_CERT_WRONG_USAGE;
        }
        req.security_flags(relax);
    }
    let seen = tls_check(r).map(|(f, seen)| {
        req.set_tls_check(f);
        seen
    });
    let note_pins = |t: &mut dyn Transfer| {
        if let Some(s) = &seen {
            let g = s.lock().unwrap_or_else(|p| p.into_inner());
            if !g.0.is_empty() || !g.1.is_empty() {
                t.out().peer_pin = g.0.clone();
                t.out().peer_cert = g.1.clone();
            }
        }
    };

    // only now, with everything set, can a cancel close it
    let ab = req.aborter();
    t.abortable(Some(Arc::new(move || ab.abort())));
    // every exit: the registration comes down first, then the handle goes (drop)
    let result = run(r, t, &req, has_body, chunked, length, &url, &note_pins);
    t.abortable(None);
    drop(req);
    result
}

#[allow(clippy::too_many_arguments)]
fn run(r: &Request, t: &mut dyn Transfer, req: &wh::Request, has_body: bool, chunked: bool, length: i64, url: &Url, note_pins: &dyn Fn(&mut dyn Transfer)) {
    let headers = request_headers(r, chunked);
    let total = if chunked { 0 } else if has_body { length.max(0) as u32 } else { 0 };
    let proxy_creds = !r.proxy_user.is_empty() || r.proxy_system_credentials;
    if r.proxy_system_credentials {
        req.autologon_low();
    }
    let mut proxy_round = 0;
    loop {
        req.tls_recheck();
        if let Err(e) = req.send(&headers, total) {
            note_pins(t);
            if let Some(why) = req.tls_refused() {
                return fail(t, Error::Tls, why);
            }
            let kind = classify(e);
            let mut why = message_for(e, "sending the request");
            if kind == Error::Tls && req.secure_flags() != 0 {
                why = format!("the secure connection failed: {}", secure_text(req.secure_flags()));
            }
            return fail(t, kind, why);
        }
        if let Err(why) = req.tls_check_now() {
            note_pins(t);
            return fail(t, Error::Tls, why);
        }
        note_pins(t);

        if has_body {
            let mut block = vec![0u8; CHUNK];
            let mut sent = 0i64;
            loop {
                if t.cancelled() {
                    return fail(t, Error::Cancelled, "cancelled".to_string());
                }
                let n = t.pull(&mut block);
                if n == 0 && t.cancelled() {
                    return fail(t, Error::Cancelled, "cancelled".to_string());
                }
                let frame;
                let data: &[u8] = if chunked {
                    let mut f = format!("{n:x}\r\n").into_bytes();
                    f.extend_from_slice(&block[..n]);
                    f.extend_from_slice(b"\r\n");
                    frame = f;
                    &frame
                } else if n == 0 {
                    break;
                } else {
                    &block[..n]
                };
                if let Err(e) = req.write(data) {
                    return fail(t, classify(e), message_for(e, "sending the body"));
                }
                if n == 0 {
                    break; // the chunked terminator has gone out
                }
                sent += n as i64;
                t.sent(sent, length);
            }
        }

        if let Err(e) = req.receive() {
            if e == wh::ERROR_RESEND_REQUEST && proxy_creds && proxy_round < 5 && (!has_body || t.rewind()) {
                t.sent(0, length);
                proxy_round += 1;
                continue;
            }
            let kind = classify(e);
            let mut why = message_for(e, "waiting for the answer");
            if kind == Error::Tls && req.secure_flags() != 0 {
                why = format!("the secure connection failed: {}", secure_text(req.secure_flags()));
            }
            return fail(t, kind, why);
        }
        let status = req.status_code();
        t.out().status = status;
        if status <= 0 {
            return fail(t, Error::Io, "no status line came back".to_string());
        }
        if status == 407 && proxy_creds && proxy_round < 5 {
            let mut scheme = 0;
            if let Some((supported, _, by)) = req.auth_schemes() {
                if by == wh::AUTH_TARGET_PROXY {
                    let named = !r.proxy_user.is_empty();
                    scheme = if supported & wh::AUTH_SCHEME_NEGOTIATE != 0 {
                        wh::AUTH_SCHEME_NEGOTIATE
                    } else if supported & wh::AUTH_SCHEME_NTLM != 0 {
                        wh::AUTH_SCHEME_NTLM
                    } else if named && supported & wh::AUTH_SCHEME_DIGEST != 0 {
                        wh::AUTH_SCHEME_DIGEST
                    } else if named && supported & wh::AUTH_SCHEME_BASIC != 0 {
                        wh::AUTH_SCHEME_BASIC
                    } else {
                        0
                    };
                }
            }
            if scheme != 0 && (!has_body || t.rewind()) {
                let who = (!r.proxy_user.is_empty()).then_some((r.proxy_user.as_str(), r.proxy_password.as_str()));
                if req.set_proxy_credentials(scheme, who) {
                    t.out().status = 0;
                    t.out().headers.clear();
                    t.sent(0, length);
                    proxy_round += 1;
                    continue;
                }
            }
        }
        break;
    }

    t.out().status_text = req.query_text(wh::QUERY_STATUS_TEXT);
    let raw = req.query_text(wh::QUERY_RAW_HEADERS_CRLF);
    parse_headers(&raw, &mut t.out().headers);
    t.out().url = url.str();

    let total_in = super::content_length(&t.out().headers);
    t.answering();
    t.received(0, total_in);
    if r.method != Method::Head {
        let mut block = vec![0u8; CHUNK];
        let mut got = 0i64;
        loop {
            if t.cancelled() {
                break;
            }
            let n = match req.read(&mut block) {
                Ok(n) => n,
                Err(e) => {
                    let out = t.out();
                    out.error = classify(e);
                    out.message = message_for(e, "reading the answer");
                    out.body.clear();
                    break;
                }
            };
            if n == 0 {
                break;
            }
            got += n as i64;
            if !t.push(&block[..n]) {
                break;
            }
            t.received(got, total_in);
        }
    }
}
