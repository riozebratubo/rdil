//! A client (DIL's dil_net_client.cpp): what a group of requests to one place has in
//! common. A request keeps what it said for itself and takes the rest from here. Holds no
//! connections: cheap to make, copy and keep beside a screen.

use crate::{basic_auth, bearer_auth, cookies::Jar, AuthScheme, CacheMode, Handle, Headers, Method, Request, Response, Retry, Tls, Url};
use rdil_ui::Cx;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct Client {
    pub base_url: String,
    pub headers: Headers,
    pub user_agent: String,
    pub proxy: String,
    pub proxy_user: String,
    pub proxy_password: String,
    pub proxy_system_credentials: bool,
    pub connect_timeout_ms: i32,
    pub read_timeout_ms: i32,
    pub first_byte_timeout_ms: i32,
    pub stall_timeout_ms: i32,
    pub follow_redirects: bool,
    pub max_redirects: i32,
    pub use_cookies: bool,
    pub cookie_jar: Option<Arc<Jar>>,
    pub cache_mode: CacheMode,
    pub retry: Retry,
    pub tls: Tls,
    pub auth_scheme: AuthScheme,
    pub auth_user: String,
    pub auth_password: String,
}

impl Default for Client {
    fn default() -> Self {
        let r = Request::default();
        Client {
            base_url: String::new(),
            headers: Headers::default(),
            user_agent: String::new(),
            proxy: String::new(),
            proxy_user: String::new(),
            proxy_password: String::new(),
            proxy_system_credentials: false,
            connect_timeout_ms: r.connect_timeout_ms,
            read_timeout_ms: r.read_timeout_ms,
            first_byte_timeout_ms: 0,
            stall_timeout_ms: 0,
            follow_redirects: true,
            max_redirects: r.max_redirects,
            use_cookies: true,
            cookie_jar: None,
            cache_mode: CacheMode::Default,
            retry: Retry::default(),
            tls: Tls::default(),
            auth_scheme: AuthScheme::None,
            auth_user: String::new(),
            auth_password: String::new(),
        }
    }
}

impl Client {
    pub fn new(base: &str) -> Client {
        Client { base_url: base.to_string(), ..Client::default() }
    }

    pub fn base(mut self, url: &str) -> Client {
        self.base_url = url.to_string();
        self
    }
    pub fn header(mut self, name: &str, value: &str) -> Client {
        self.headers.set(name, value);
        self
    }
    pub fn agent(mut self, ua: &str) -> Client {
        self.user_agent = ua.to_string();
        self
    }
    pub fn timeout(mut self, connect_ms: i32, read_ms: i32) -> Client {
        self.connect_timeout_ms = connect_ms;
        self.read_timeout_ms = read_ms;
        self
    }
    pub fn retries(mut self, attempts: i32) -> Client {
        self.retry.attempts = attempts;
        self
    }
    pub fn basic(mut self, user: &str, password: &str) -> Client {
        self.headers.set("Authorization", &basic_auth(user, password));
        self
    }
    pub fn bearer(mut self, token: &str) -> Client {
        self.headers.set("Authorization", &bearer_auth(token));
        self
    }
    pub fn digest(mut self, user: &str, password: &str) -> Client {
        crate::digest::enable();
        self.auth_scheme = AuthScheme::Digest;
        self.auth_user = user.to_string();
        self.auth_password = password.to_string();
        self
    }
    pub fn any_auth(mut self, user: &str, password: &str) -> Client {
        crate::digest::enable();
        self.auth_scheme = AuthScheme::Any;
        self.auth_user = user.to_string();
        self.auth_password = password.to_string();
        self
    }
    pub fn phases(mut self, first_byte_ms: i32, stall_ms: i32) -> Client {
        crate::watchdog::enable();
        self.first_byte_timeout_ms = first_byte_ms;
        self.stall_timeout_ms = stall_ms;
        self
    }
    pub fn proxy_login(mut self, user: &str, password: &str) -> Client {
        crate::proxyauth::enable();
        self.proxy_user = user.to_string();
        self.proxy_password = password.to_string();
        self
    }
    pub fn pin(mut self, p: &str) -> Client {
        self.tls.pins.push(p.to_string());
        self
    }

    /// What the Client adds to a request.
    pub fn apply(&self, r: &mut Request) {
        if !self.base_url.is_empty() && Url::parse(&r.url).is_none() {
            if let Some(full) = Url::parse(&self.base_url).and_then(|b| Url::resolve(&b, &r.url)) {
                r.url = full.str();
            }
        }
        let own = r.headers.clone();
        for h in &self.headers {
            if !own.has(&h.name) {
                r.headers.add(&h.name, &h.value);
            }
        }
        if !self.user_agent.is_empty() && !r.headers.has("User-Agent") {
            r.headers.set("User-Agent", &self.user_agent);
        }
        let untouched = Request::default();
        if r.connect_timeout_ms == untouched.connect_timeout_ms {
            r.connect_timeout_ms = self.connect_timeout_ms;
        }
        if r.read_timeout_ms == untouched.read_timeout_ms {
            r.read_timeout_ms = self.read_timeout_ms;
        }
        if r.first_byte_timeout_ms == 0 {
            r.first_byte_timeout_ms = self.first_byte_timeout_ms;
        }
        if r.stall_timeout_ms == 0 {
            r.stall_timeout_ms = self.stall_timeout_ms;
        }
        if r.auth_scheme == AuthScheme::None && !r.headers.has("Authorization") {
            r.auth_scheme = self.auth_scheme;
            r.auth_user = self.auth_user.clone();
            r.auth_password = self.auth_password.clone();
        }
        if r.follow_redirects == untouched.follow_redirects {
            r.follow_redirects = self.follow_redirects;
        }
        if r.max_redirects == untouched.max_redirects {
            r.max_redirects = self.max_redirects;
        }
        if r.use_cookies == untouched.use_cookies {
            r.use_cookies = self.use_cookies;
        }
        if r.cookie_jar.is_none() {
            r.cookie_jar = self.cookie_jar.clone();
        }
        if r.cache_mode == CacheMode::Default {
            r.cache_mode = self.cache_mode;
        }
        if r.proxy.is_empty() {
            r.proxy = self.proxy.clone();
        }
        if r.proxy_user.is_empty() {
            r.proxy_user = self.proxy_user.clone();
            r.proxy_password = self.proxy_password.clone();
        }
        if self.proxy_system_credentials {
            r.proxy_system_credentials = true;
        }
        if !r.retry.on() && self.retry.on() {
            r.retry = self.retry;
        }
        r.tls.pins.extend(self.tls.pins.iter().cloned());
        if r.tls.ca_pem.is_empty() {
            r.tls.ca_pem = self.tls.ca_pem.clone();
        }
        if self.tls.allow_cleartext {
            r.tls.allow_cleartext = true;
        }
        if self.tls.report_peer_pin {
            r.tls.report_peer_pin = true;
        }
        if !self.tls.verify {
            r.tls.verify = false;
        }
    }

    pub fn send(&self, cx: &mut Cx, mut r: Request, on_done: impl FnOnce(&mut Cx, &Response) + 'static) -> Handle {
        self.apply(&mut r);
        crate::send(cx, r, on_done)
    }

    pub fn send_blocking(&self, mut r: Request) -> Response {
        self.apply(&mut r);
        crate::send_blocking(&r, Default::default())
    }

    pub fn get(&self, cx: &mut Cx, url: &str, on_done: impl FnOnce(&mut Cx, &Response) + 'static) -> Handle {
        self.send(cx, Request::new(Method::Get, url), on_done)
    }
    pub fn head(&self, cx: &mut Cx, url: &str, on_done: impl FnOnce(&mut Cx, &Response) + 'static) -> Handle {
        self.send(cx, Request::new(Method::Head, url), on_done)
    }
    pub fn del(&self, cx: &mut Cx, url: &str, on_done: impl FnOnce(&mut Cx, &Response) + 'static) -> Handle {
        self.send(cx, Request::new(Method::Delete, url), on_done)
    }
    pub fn post(&self, cx: &mut Cx, url: &str, body: impl Into<Vec<u8>>, content_type: &str, on_done: impl FnOnce(&mut Cx, &Response) + 'static) -> Handle {
        self.send(cx, Request::new(Method::Post, url).content(body, content_type), on_done)
    }
    pub fn put(&self, cx: &mut Cx, url: &str, body: impl Into<Vec<u8>>, content_type: &str, on_done: impl FnOnce(&mut Cx, &Response) + 'static) -> Handle {
        self.send(cx, Request::new(Method::Put, url).content(body, content_type), on_done)
    }
    pub fn patch(&self, cx: &mut Cx, url: &str, body: impl Into<Vec<u8>>, content_type: &str, on_done: impl FnOnce(&mut Cx, &Response) + 'static) -> Handle {
        self.send(cx, Request::new(Method::Patch, url).content(body, content_type), on_done)
    }
}
