//! java.net.Socket under h1 (DIL's dil_net_socket_android.cpp): what a request with proxy
//! credentials goes through on Android once proxy auth is enabled (HttpURLConnection does
//! not answer NTLM or Digest proxies), and what a WebSocket rides on. TLS is the platform's
//! SSLSocket over the plain one (inside a CONNECT tunnel when there is a proxy), its
//! hostname checked with the default HostnameVerifier, its pins read off the session.

use super::h1::{self, Connector, Fail, Proxy, Stream};
use super::{Abort, Transfer};
use crate::{Error, Request, Response, Tls};
use rdil_sys::android::jni::{self, Env, Global, Obj, Val};
use std::sync::{Arc, Mutex};

const BLOCK: usize = 16 * 1024;

fn thrown(none: (Error, &str)) -> Fail {
    match jni::take_thrown() {
        Some(t) => (super::android::classify(&t), t.message),
        None => (none.0, none.1.to_string()),
    }
}

#[derive(Default)]
struct Shut {
    closed: bool,
    /// handed to an SSLSocket, which closes it with itself
    released: bool,
}

/// A socket's two streams, and a buffer each way.
pub struct JStream {
    sock: Arc<Global>,
    input: Arc<Global>,
    output: Arc<Global>,
    buf: Global,
    wbuf: Global,
    shut: Arc<Mutex<Shut>>,
}

impl JStream {
    fn new(env: &Env, socket: &Obj) -> Option<JStream> {
        let input = env.obj(socket, c"getInputStream", c"()Ljava/io/InputStream;", &[])?;
        let output = env.obj(socket, c"getOutputStream", c"()Ljava/io/OutputStream;", &[])?;
        let buf = env.zeroed_bytes(BLOCK)?;
        let wbuf = env.zeroed_bytes(BLOCK)?;
        Some(JStream { sock: Arc::new(env.global(socket)?), input: Arc::new(env.global(&input)?), output: Arc::new(env.global(&output)?), buf: env.global(&buf)?, wbuf: env.global(&wbuf)?, shut: Default::default() })
    }

    fn release(&self) {
        self.shut.lock().unwrap_or_else(|p| p.into_inner()).released = true;
    }

    fn closed(&self) -> bool {
        self.shut.lock().unwrap_or_else(|p| p.into_inner()).closed
    }

    fn failed(&self, none: &str) -> Fail {
        let f = thrown((Error::Io, none));
        if self.closed() { (Error::Cancelled, "closed".into()) } else { f }
    }
}

fn close_socket(sock: &Global, shut: &Mutex<Shut>) {
    let mut s = shut.lock().unwrap_or_else(|p| p.into_inner());
    if s.closed || s.released {
        return;
    }
    s.closed = true;
    if let Some(env) = Env::here() {
        env.void(sock, c"close", c"()V", &[]);
        let _ = jni::take_thrown();
    }
}

impl Stream for JStream {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, Fail> {
        let env = Env::here().ok_or((Error::Internal, "no JVM".to_string()))?;
        let want = buf.len().min(BLOCK) as i32;
        let Some(got) = env.int(&*self.input, c"read", c"([BII)I", &[Val::L(&self.buf), Val::I(0), Val::I(want)]) else {
            return Err(self.failed("the socket could not be read"));
        };
        if got < 0 {
            return Ok(0);
        }
        if !env.read_region(&self.buf, buf, got as usize) {
            return Err((Error::Internal, "the bytes could not be copied".into()));
        }
        Ok(got as usize)
    }

    fn write(&mut self, data: &[u8]) -> Result<(), Fail> {
        let env = Env::here().ok_or((Error::Internal, "no JVM".to_string()))?;
        for part in data.chunks(BLOCK) {
            if !env.write_region(&self.wbuf, part) || !env.void(&*self.output, c"write", c"([BII)V", &[Val::L(&self.wbuf), Val::I(0), Val::I(part.len() as i32)]) {
                return Err(self.failed("the socket could not be written"));
            }
        }
        env.void(&*self.output, c"flush", c"()V", &[]);
        let _ = jni::take_thrown();
        Ok(())
    }

    fn close(&mut self) {
        close_socket(&self.sock, &self.shut);
    }

    fn closer(&self) -> Abort {
        let (sock, shut) = (self.sock.clone(), self.shut.clone());
        Arc::new(move || close_socket(&sock, &shut))
    }

    /// The same socket with buffers of its own: a socket's two streams may be read and
    /// written from two threads (a WebSocket's reader and writer).
    fn try_clone(&self) -> Option<Box<dyn Stream>> {
        let env = Env::here()?;
        let (buf, wbuf) = (env.zeroed_bytes(BLOCK)?, env.zeroed_bytes(BLOCK)?);
        Some(Box::new(JStream { sock: self.sock.clone(), input: self.input.clone(), output: self.output.clone(), buf: env.global(&buf)?, wbuf: env.global(&wbuf)?, shut: self.shut.clone() }))
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}

impl Drop for JStream {
    /// The last of the clones closes the socket.
    fn drop(&mut self) {
        if Arc::strong_count(&self.sock) == 1 {
            close_socket(&self.sock, &self.shut);
        }
    }
}

/// java.net.Socket's connector.
pub struct AndroidConnector;

impl Connector for AndroidConnector {
    fn connect(&mut self, host: &str, port: i32, connect_timeout_ms: i32, read_timeout_ms: i32) -> Result<Box<dyn Stream>, Fail> {
        let env = Env::here().ok_or((Error::Internal, "no JVM".to_string()))?;
        let made = (|| {
            let sock_cls = env.class(c"java/net/Socket")?;
            let isa_cls = env.class(c"java/net/InetSocketAddress")?;
            let s = env.new_object(&sock_cls, c"()V", &[])?;
            let h = env.jstring(host)?; // an IDN host: real UTF-8
            let a = env.new_object(&isa_cls, c"(Ljava/lang/String;I)V", &[Val::L(&h), Val::I(port)])?;
            Some((s, a))
        })();
        let Some((s, a)) = made else { return Err(thrown((Error::Internal, "no socket"))) };
        if !env.void(&s, c"connect", c"(Ljava/net/SocketAddress;I)V", &[Val::L(&a), Val::I(connect_timeout_ms.max(0))]) {
            return Err(thrown((Error::Connect, "the connection could not be made")));
        }
        env.void(&s, c"setSoTimeout", c"(I)V", &[Val::I(read_timeout_ms.max(0))]);
        env.void(&s, c"setTcpNoDelay", c"(Z)V", &[Val::Z(true)]);
        let _ = jni::take_thrown();
        JStream::new(&env, &s).map(|j| Box::new(j) as Box<dyn Stream>).ok_or((Error::Io, "the socket's streams could not be opened".into()))
    }

    fn secure(&mut self, plain: Box<dyn Stream>, host: &str, port: i32, tls: &Tls, _read_timeout_ms: i32, out: &mut Response) -> Result<Box<dyn Stream>, Fail> {
        let env = Env::here().ok_or((Error::Unsupported, "this platform offers no TLS sockets".to_string()))?;
        // the plain stream is ours: it is the only kind connect() makes
        let Some(j) = plain.as_any().and_then(|a| a.downcast_ref::<JStream>()) else { return Err((Error::Internal, "not a socket of this connector's".to_string())) };
        let factory = if !tls.ca_pem.is_empty() {
            super::android::ca_socket_factory(&env, &tls.ca_pem).map_err(|m| (Error::Tls, format!("the custom CA could not be used: {m}")))?
        } else if !tls.verify {
            super::android::dex_class(&env, "dil.DilTrustAll", "dil_net_trustall.dex")
                .and_then(|t| env.s_obj(&t, c"socketFactory", c"()Ljavax/net/ssl/SSLSocketFactory;", &[]))
                .ok_or((Error::Unsupported, "turning certificate verification off needs rdil's embedded dex, which this build does not carry".to_string()))?
        } else {
            let f = env.class(c"javax/net/ssl/SSLSocketFactory").and_then(|c| env.s_obj(&c, c"getDefault", c"()Ljavax/net/SocketFactory;", &[]));
            f.ok_or_else(|| thrown((Error::Tls, "no TLS socket factory")))?
        };
        let h = env.jstring(host).ok_or((Error::Internal, "no memory".to_string()))?;
        let Some(ssl) = env.obj(&factory, c"createSocket", c"(Ljava/net/Socket;Ljava/lang/String;IZ)Ljava/net/Socket;", &[Val::L(&*j.sock), Val::L(&h), Val::I(port), Val::Z(true)]) else {
            let (_, m) = thrown((Error::Tls, "TLS could not be started"));
            return Err((Error::Tls, m));
        };
        j.release();
        drop(plain);
        if !env.void(&ssl, c"startHandshake", c"()V", &[]) {
            let (e, m) = thrown((Error::Tls, "the TLS handshake failed"));
            env.void(&ssl, c"close", c"()V", &[]);
            let _ = jni::take_thrown();
            return Err((if e == Error::Timeout { e } else { Error::Tls }, m));
        }
        let secured = JStream::new(&env, &ssl).ok_or((Error::Io, "the secured socket's streams could not be opened".to_string()))?;
        let session = env.obj(&ssl, c"getSession", c"()Ljavax/net/ssl/SSLSession;", &[]);
        if tls.verify {
            let good = (|| {
                let s = session.as_ref()?;
                let https = env.class(c"javax/net/ssl/HttpsURLConnection")?;
                let hv = env.s_obj(&https, c"getDefaultHostnameVerifier", c"()Ljavax/net/ssl/HostnameVerifier;", &[])?;
                env.boolean(&hv, c"verify", c"(Ljava/lang/String;Ljavax/net/ssl/SSLSession;)Z", &[Val::L(&h), Val::L(s)])
            })();
            if good != Some(true) {
                let _ = jni::take_thrown();
                return Err((Error::Tls, format!("the server's certificate is not for {host}")));
            }
        }
        if !tls.pins.is_empty() || tls.report_peer_pin {
            let pins = session
                .as_ref()
                .and_then(|s| env.obj(s, c"getPeerCertificates", c"()[Ljava/security/cert/Certificate;", &[]))
                .filter(|c| env.array_len(c) > 0)
                .and_then(|c| env.element(&c, 0))
                .and_then(|leaf| super::android::leaf_pins(&env, &leaf));
            let _ = jni::take_thrown();
            if let Some((spki, whole)) = &pins {
                out.peer_pin = if spki.is_empty() { whole.clone() } else { spki.clone() };
                out.peer_cert = whole.clone();
            }
            if !tls.pins.is_empty() && !pins.as_ref().is_some_and(|(s, w)| tls.pins.iter().any(|p| p == s || p == w)) {
                return Err((Error::Tls, if pins.is_some() { format!("the server's certificate does not match any pin (it is {})", out.peer_pin) } else { "the server's certificate could not be read to check its pin".into() }));
            }
        }
        Ok(Box::new(secured))
    }
}

/// The proxy the system would use for `url` (ProxySelector), HTTP ones only.
pub fn system_proxy(url: &str) -> Option<Proxy> {
    let env = Env::here()?;
    let sel_cls = env.class(c"java/net/ProxySelector")?;
    let sel = env.s_obj(&sel_cls, c"getDefault", c"()Ljava/net/ProxySelector;", &[])?;
    let uri_cls = env.class(c"java/net/URI")?;
    let u = env.jstring(url)?;
    let uri = env.new_object(&uri_cls, c"(Ljava/lang/String;)V", &[Val::L(&u)])?;
    let list = env.obj(&sel, c"select", c"(Ljava/net/URI;)Ljava/util/List;", &[Val::L(&uri)])?;
    let n = env.int(&list, c"size", c"()I", &[]).unwrap_or(0);
    let isa_cls = env.class(c"java/net/InetSocketAddress")?;
    for i in 0..n {
        let found = (|| {
            let p = env.obj(&list, c"get", c"(I)Ljava/lang/Object;", &[Val::I(i)])?;
            let ty = env.obj(&p, c"type", c"()Ljava/net/Proxy$Type;", &[])?;
            if env.string(&ty, c"name", &[])? != "HTTP" {
                return None;
            }
            let addr = env.obj(&p, c"address", c"()Ljava/net/SocketAddress;", &[])?;
            if !env.is_instance_of(&addr, &isa_cls) {
                return None;
            }
            let host = env.string(&addr, c"getHostString", &[]).or_else(|| env.string(&addr, c"getHostName", &[]))?;
            let port = env.int(&addr, c"getPort", c"()I", &[])?;
            (!host.is_empty() && port > 0).then_some(Proxy { host, port })
        })();
        let _ = jni::take_thrown();
        if found.is_some() {
            return found;
        }
    }
    None
}

/// A request with proxy credentials, through h1 on these sockets. False when there is no
/// proxy to give them to (HttpURLConnection then sends it as it would anyway).
pub fn proxy_path(r: &Request, t: &mut dyn Transfer) -> bool {
    let p = if r.proxy.is_empty() {
        match system_proxy(&r.url) {
            Some(p) => p,
            None => return false, // no proxy: the credentials have nobody to go to
        }
    } else {
        match h1::parse_proxy(&r.proxy) {
            Some(p) => p,
            None => {
                let out = t.out();
                out.error = Error::BadUrl;
                out.message = format!("not a proxy address: {}", r.proxy);
                return true;
            }
        }
    };
    h1::perform(r, t, &mut AndroidConnector, &p);
    true
}

/// A WebSocket's connection (DIL's dil_net_ws_android.cpp): rdil's framing over these
/// sockets; the proxy is the options' or what ProxySelector says for the http(s) form.
pub(crate) fn ws_open(t: &crate::ws::Target, e: &mut crate::ws::OpenError, abort: &crate::ws::AbortSlot) -> Option<Box<dyn crate::ws::Conn>> {
    let proxy = if !t.options.proxy.is_empty() {
        match h1::parse_proxy(&t.options.proxy) {
            Some(p) => p,
            None => {
                e.err = Error::BadUrl;
                e.why = format!("not a proxy address: {}", t.options.proxy);
                return None;
            }
        }
    } else {
        // ProxySelector knows http and https, not ws and wss
        let as_http = format!("{}{}", if t.secure { "https" } else { "http" }, &t.url[if t.secure { 3 } else { 2 }..]);
        system_proxy(&as_http).unwrap_or_default()
    };
    crate::ws::open_over_stream(t, &mut AndroidConnector, &proxy, e, abort)
}
