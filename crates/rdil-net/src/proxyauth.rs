//! Proxy authentication (DIL's dil_net_proxyauth.cpp): the credentials the app set for its
//! proxies, the notice that a proxy refused, and -- where the platform's stack cannot
//! answer a proxy itself -- the answers: Basic, Digest, NTLMv2 and Negotiate carrying
//! NTLM, strongest offered first ([`ProxyAuth`], used by the HTTP/1.1 client).

use crate::{base64_decode, base64_encode, detail, ntlm, Headers, Request, Response};
use rdil_ui::Cx;
use std::collections::BTreeMap;
use std::sync::Mutex;

/// A 407 that could not be answered, as the app's handler hears of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProxyChallenge {
    /// "host:port", or "" when it was the system's proxy
    pub proxy: String,
    pub url: String,
    pub schemes: Vec<String>,
    pub realm: String,
    pub refused: bool,
}

struct Offer {
    scheme: String,
    rest: String,
    realm: String,
}

fn is_blank(c: u8) -> bool {
    c == b' ' || c == b'\t'
}

/// The challenges in the Proxy-Authenticate values (RFC 9110 11.6.1).
fn offers(h: &Headers) -> Vec<Offer> {
    let mut out: Vec<Offer> = Vec::new();
    for v in h.all("Proxy-Authenticate") {
        let b = v.as_bytes();
        let n = b.len();
        let (mut i, mut have, mut fresh, mut from) = (0usize, false, false, 0usize);
        let close = |out: &mut Vec<Offer>, have: bool, from: usize, mut end: usize| {
            if !have {
                return;
            }
            while end > from && (is_blank(b[end - 1]) || b[end - 1] == b',') {
                end -= 1;
            }
            if let Some(last) = out.last_mut() {
                last.rest = if end > from { v[from..end].to_string() } else { String::new() };
            }
        };
        loop {
            while i < n && (is_blank(b[i]) || b[i] == b',') {
                if b[i] == b',' {
                    fresh = false;
                }
                i += 1;
            }
            if i >= n {
                break;
            }
            let start = i;
            while i < n && !is_blank(b[i]) && b[i] != b',' && b[i] != b'=' {
                i += 1;
            }
            if i == start {
                i += 1;
                continue;
            }
            let mut j = i;
            while j < n && is_blank(b[j]) {
                j += 1;
            }
            if have && fresh {
                let mut k = i;
                while k < n && b[k] == b'=' {
                    k += 1;
                }
                let mut m = k;
                while m < n && is_blank(b[m]) {
                    m += 1;
                }
                if m >= n || b[m] == b',' {
                    i = k;
                    fresh = false;
                    continue;
                }
            }
            if have && j < n && b[j] == b'=' {
                let name = v[start..i].to_ascii_lowercase();
                i = j + 1;
                while i < n && is_blank(b[i]) {
                    i += 1;
                }
                let mut val = Vec::new();
                if i < n && b[i] == b'"' {
                    i += 1;
                    while i < n && b[i] != b'"' {
                        if b[i] == b'\\' && i + 1 < n {
                            i += 1;
                        }
                        val.push(b[i]);
                        i += 1;
                    }
                    if i < n {
                        i += 1;
                    }
                } else {
                    let vs = i;
                    while i < n && b[i] != b',' && !is_blank(b[i]) {
                        i += 1;
                    }
                    val.extend_from_slice(&b[vs..i]);
                }
                if name == "realm" {
                    if let Some(last) = out.last_mut().filter(|l| l.realm.is_empty()) {
                        last.realm = String::from_utf8_lossy(&val).into_owned();
                    }
                }
                fresh = false;
                continue;
            }
            close(&mut out, have, from, start);
            out.push(Offer { scheme: v[start..i].to_string(), rest: String::new(), realm: String::new() });
            have = true;
            fresh = true;
            from = j;
            i = j;
        }
        close(&mut out, have, from, n);
    }
    out
}

fn find_offer<'a>(all: &'a [Offer], scheme: &str) -> Option<&'a Offer> {
    all.iter().find(|o| o.scheme.eq_ignore_ascii_case(scheme))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scheme {
    None,
    Basic,
    Digest,
    Ntlm,
    Negotiate,
}

/// One conversation's answers to 407.
pub struct ProxyAuth {
    user: String,
    domain: String,
    password: String,
    scheme: Scheme,
    step: i32,
    nc: i32,
}

impl ProxyAuth {
    /// "DOMAIN\user" names NTLM's domain.
    pub fn new(user: &str, password: &str) -> ProxyAuth {
        let (domain, user) = match user.find('\\') {
            Some(s) => (user[..s].to_string(), user[s + 1..].to_string()),
            None => (String::new(), user.to_string()),
        };
        ProxyAuth { user, domain, password: password.to_string(), scheme: Scheme::None, step: 0, nc: 0 }
    }

    /// The Proxy-Authorization for the next try, given the proxy's last 407; "" when there
    /// is nothing (more) to say.
    pub fn next(&mut self, proxy_407: &Headers, method: &str, uri: &str) -> String {
        if self.user.is_empty() {
            return String::new();
        }
        let all = offers(proxy_407);
        match self.scheme {
            Scheme::None => {}
            Scheme::Ntlm | Scheme::Negotiate => {
                if self.step != 1 {
                    return String::new();
                }
                let name = if self.scheme == Scheme::Ntlm { "ntlm" } else { "negotiate" };
                let Some(challenge) = find_offer(&all, name).filter(|o| !o.rest.is_empty()).and_then(|o| base64_decode(&o.rest)) else { return String::new() };
                let Some(reply) = ntlm::authenticate_message(&challenge, &self.user, &self.domain, &self.password, "DIL", None, None) else { return String::new() };
                self.step = 2;
                return format!("{} {}", if self.scheme == Scheme::Ntlm { "NTLM" } else { "Negotiate" }, base64_encode(&reply));
            }
            Scheme::Digest | Scheme::Basic => return String::new(),
        }
        let who = if self.domain.is_empty() { self.user.clone() } else { format!("{}\\{}", self.domain, self.user) };
        if find_offer(&all, "ntlm").is_some() {
            self.scheme = Scheme::Ntlm;
            self.step = 1;
            return format!("NTLM {}", base64_encode(&ntlm::negotiate_message()));
        }
        if find_offer(&all, "negotiate").is_some() {
            self.scheme = Scheme::Negotiate;
            self.step = 1;
            return format!("Negotiate {}", base64_encode(&ntlm::negotiate_message()));
        }
        if find_offer(&all, "digest").is_some() {
            let a = crate::digest::digest_proxy_answer(proxy_407, &who, &self.password, method, uri, &mut self.nc);
            if !a.is_empty() {
                self.scheme = Scheme::Digest;
                self.step = 1;
                return a;
            }
        }
        if find_offer(&all, "basic").is_some() {
            self.scheme = Scheme::Basic;
            self.step = 1;
            return format!("Basic {}", base64_encode(format!("{who}:{}", self.password).as_bytes()));
        }
        String::new()
    }

    /// NTLM and Negotiate need the next answer on the same connection.
    pub fn connection_bound(&self) -> bool {
        matches!(self.scheme, Scheme::Ntlm | Scheme::Negotiate)
    }

    pub fn has_credentials(&self) -> bool {
        !self.user.is_empty()
    }

    /// The schemes a 407 offered, as spelled, and the first realm.
    pub fn offered(proxy_407: &Headers) -> (Vec<String>, String) {
        let mut realm = String::new();
        let mut out = Vec::new();
        for o in offers(proxy_407) {
            if realm.is_empty() {
                realm = o.realm.clone();
            }
            out.push(o.scheme);
        }
        (out, realm)
    }
}

//-----------------------------------------------------------------------------
// What the app has set
//-----------------------------------------------------------------------------

struct Store {
    creds: BTreeMap<String, (String, String)>,
    handled: bool,
    pending: Vec<ProxyChallenge>,
    wake: Option<rdil_core::post::Poster<Cx>>,
}

static STORE: Mutex<Store> = Mutex::new(Store { creds: BTreeMap::new(), handled: false, pending: Vec::new(), wake: None });

fn store() -> std::sync::MutexGuard<'static, Store> {
    STORE.lock().unwrap_or_else(|p| p.into_inner())
}

/// "http://Proxy.Example:3128/" -> "proxy.example:3128".
fn key_of(proxy: &str) -> String {
    let mut s = proxy.split_once("://").map_or(proxy, |(_, r)| r);
    if let Some(at) = s.rfind('@') {
        s = &s[at + 1..];
    }
    if let Some(slash) = s.find('/') {
        s = &s[..slash];
    }
    s.to_ascii_lowercase()
}

fn fill(hop: &mut Request) {
    let s = store();
    let Some((u, p)) = s.creds.get(&key_of(&hop.proxy)).or_else(|| s.creds.get("")) else { return };
    hop.proxy_user = u.clone();
    hop.proxy_password = p.clone();
}

fn refused(hop: &Request, out: &Response) {
    let (schemes, realm) = ProxyAuth::offered(&out.headers);
    let c = ProxyChallenge { proxy: key_of(&hop.proxy), url: hop.url.clone(), schemes, realm, refused: !hop.proxy_user.is_empty() || hop.proxy_system_credentials };
    let wake = {
        let mut s = store();
        if !s.handled {
            return;
        }
        s.pending.push(c);
        s.wake.clone()
    };
    if let Some(w) = wake {
        w.post(deliver);
    }
}

type Handler = Box<dyn FnMut(&mut Cx, &ProxyChallenge)>;

#[derive(Default)]
struct Frame {
    handler: Option<Handler>,
}

fn deliver(cx: &mut Cx) {
    let now = std::mem::take(&mut store().pending);
    if now.is_empty() {
        return;
    }
    let Some(mut h) = cx.module::<Frame>().handler.take() else { return };
    for c in &now {
        h(cx, c);
    }
    let f = cx.module::<Frame>();
    if f.handler.is_none() {
        f.handler = Some(h);
    }
}

fn install() {
    detail::set_proxy_hooks(Some(detail::ProxyHooks { fill, refused }));
}

/// What answers a proxy where the platform cannot (Android's HTTP/1.1 path); elsewhere the
/// stored credentials only. Installed by the calls below.
pub fn enable() {
    install();
}

/// The answer for requests that name no proxy_user: the one for their proxy, or for ""
/// (any proxy). Kept in memory for the life of the process.
pub fn set_proxy_credentials(proxy: &str, user: &str, password: &str) {
    install();
    store().creds.insert(key_of(proxy), (user.to_string(), password.to_string()));
}

pub fn clear_proxy_credentials() {
    store().creds.clear();
}

/// Hears about a 407 that could not be answered, on the frame thread.
pub fn on_proxy_auth_required(cx: &mut Cx, handler: impl FnMut(&mut Cx, &ProxyChallenge) + 'static) {
    install();
    use rdil_core::PostHost;
    let p = cx.posted().poster();
    {
        let mut s = store();
        s.handled = true;
        s.wake = Some(p);
    }
    cx.module::<Frame>().handler = Some(Box::new(handler));
}
