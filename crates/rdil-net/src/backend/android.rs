//! Android's backend (DIL's dil_net_android.cpp): java.net.HttpURLConnection through JNI,
//! on the worker that performs the hop (attached to the VM by `Env::here`).
//!
//! One hop, no redirects followed (the core follows them), no platform cache. Pins are
//! checked inside the handshake by dil.DilPinning (dex, java/dil) when the build carries
//! it, so a wrong pin refuses the connection before a header leaves; without the dex a
//! bodiless request is checked after the handshake and before anything else is read, and a
//! request with a body is refused (Unsupported) rather than sent unchecked. `verify: false`
//! is dil.DilTrustAll's. A custom CA is a KeyStore of its own (all of java.security).
//!
//! A request with proxy credentials goes to h1 over java.net.Socket (socket_android.rs)
//! once the app has enabled proxy auth, as DIL's: HttpURLConnection does not answer NTLM.

use super::{Backend, Transfer};
use crate::{base64_encode, Error, Method, Request, Response};
use rdil_sys::android::jni::{self, Env, Global, Obj, Ref, Val};
use std::sync::{Arc, OnceLock};

pub const BACKEND: Backend = Backend {
    perform,
    log_enabled: super::env_log_enabled,
    log,
    reachability: crate::status::android::reachability,
    watch_reachability: crate::status::android::watch,
    unwatch_reachability: crate::status::android::unwatch,
    reachability_foreground: crate::status::android::foreground,
};

const CHUNK: usize = 16 * 1024;

/// The embedded dex (build.rs); empty without a JDK.
static NET_DEX: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/net.dex"));

fn log(text: &str) {
    rdil_sys::android::ndk::log_write(rdil_sys::android::ndk::Priority::Info, "dilnet", text);
}

/// What a Java exception means here.
pub(crate) fn classify(t: &jni::Thrown) -> Error {
    let is = |needle: &str| t.type_name.contains(needle);
    if is("UnknownHostException") {
        Error::Resolve
    } else if is("SocketTimeoutException") || is("ConnectTimeoutException") {
        Error::Timeout
    } else if is("ConnectException") || is("NoRouteToHostException") || is("PortUnreachableException") {
        Error::Connect
    } else if is("SSL") || is("CertificateException") || is("CertPathValidatorException") {
        Error::Tls
    } else if is("MalformedURLException") || is("URISyntaxException") {
        Error::BadUrl
    } else if is("UnknownServiceException") || is("SecurityException") {
        Error::Unsupported
    } else {
        Error::Io
    }
}

/// The last exception's kind and text, or `none` when nothing was thrown.
fn thrown_or(none: (Error, &str)) -> (Error, String) {
    match jni::take_thrown() {
        Some(t) => (classify(&t), t.message),
        None => (none.0, none.1.to_string()),
    }
}

fn fail(out: &mut Response, e: Error, message: impl Into<String>) {
    out.error = e;
    out.message = message.into();
    out.status = 0;
    out.status_text.clear();
    out.body.clear();
}

/// A class of the embedded dex, loaded once a process.
pub(crate) fn dex_class(env: &Env, name: &'static str, file: &'static str) -> Option<Obj> {
    static CACHE: OnceLock<std::sync::Mutex<Vec<(&'static str, Option<Global>)>>> = OnceLock::new();
    if NET_DEX.is_empty() {
        return None;
    }
    let m = CACHE.get_or_init(Default::default);
    let mut c = m.lock().unwrap_or_else(|p| p.into_inner());
    if let Some((_, g)) = c.iter().find(|(n, _)| *n == name) {
        return g.as_ref().and_then(|g| env.local(g));
    }
    let a = rdil_sys::android::glue::activity()?;
    let cls = env.dex_class(&a.object, a.sdk, NET_DEX, name, file);
    let g = cls.as_ref().and_then(|cl| env.global(cl));
    c.push((name, g));
    cls
}

/// The leaf certificate's pins: ("sha256/<spki>", "cert-sha256/<der>").
pub(crate) fn leaf_pins(env: &Env, leaf: &dyn Ref) -> Option<(String, String)> {
    let der = env.obj(leaf, c"getEncoded", c"()[B", &[]).map(|d| env.read_bytes(&d, usize::MAX));
    let cert = der.filter(|d| !d.is_empty()).map(|d| format!("cert-sha256/{}", base64_encode(&crate::md::sha256(&d)))).unwrap_or_default();
    let spki = env
        .obj(leaf, c"getPublicKey", c"()Ljava/security/PublicKey;", &[])
        .and_then(|k| env.obj(&k, c"getEncoded", c"()[B", &[]))
        .map(|d| env.read_bytes(&d, usize::MAX))
        .filter(|d| !d.is_empty())
        .map(|d| format!("sha256/{}", base64_encode(&crate::md::sha256(&d))))
        .unwrap_or_default();
    (!spki.is_empty() || !cert.is_empty()).then_some((spki, cert))
}

/// The server's leaf pins, read off a connected HttpsURLConnection.
fn peer_pins(env: &Env, conn: &Obj) -> Result<(String, String), String> {
    let Some(https) = env.class(c"javax/net/ssl/HttpsURLConnection") else { return Err("this platform does not offer the server's certificate".into()) };
    if !env.is_instance_of(conn, &https) {
        return Err("not an https connection, so there is no certificate to pin".into());
    }
    let Some(certs) = env.obj(conn, c"getServerCertificates", c"()[Ljava/security/cert/Certificate;", &[]) else {
        return Err(jni::take_thrown().map_or_else(|| "the server sent no certificate chain".to_string(), |t| t.message));
    };
    if env.array_len(&certs) == 0 {
        return Err("the server's certificate chain is empty".into());
    }
    let Some(leaf) = env.element(&certs, 0) else { return Err("the server's certificate could not be read".into()) };
    leaf_pins(env, &leaf).ok_or_else(|| "the server's certificate could not be hashed".to_string())
}

/// An SSLSocketFactory trusting the PEM's certificates (and only them).
pub(crate) fn ca_socket_factory(env: &Env, pem: &str) -> Result<Obj, String> {
    let why = |none: &str| jni::take_thrown().map_or_else(|| none.to_string(), |t| t.message);
    let certfac = env.class(c"java/security/cert/CertificateFactory").ok_or("this platform does not offer the pieces a custom CA needs")?;
    let x509 = env.jstring("X.509").ok_or("no memory")?;
    let factory = env.s_obj(&certfac, c"getInstance", c"(Ljava/lang/String;)Ljava/security/cert/CertificateFactory;", &[Val::L(&x509)]).ok_or_else(|| why("no X.509 certificate factory"))?;
    let raw = env.bytes(pem.as_bytes()).ok_or("out of memory reading the CA")?;
    let bais = env.class(c"java/io/ByteArrayInputStream").ok_or("no ByteArrayInputStream")?;
    let stream = env.new_object(&bais, c"([B)V", &[Val::L(&raw)]).ok_or("no ByteArrayInputStream")?;
    let all = env.obj(&factory, c"generateCertificates", c"(Ljava/io/InputStream;)Ljava/util/Collection;", &[Val::L(&stream)]).ok_or_else(|| why("the CA is not a certificate"))?;
    let certs = env.obj(&all, c"toArray", c"()[Ljava/lang/Object;", &[]).ok_or_else(|| why("the CA is not a certificate"))?;
    if env.array_len(&certs) == 0 {
        return Err("the CA is not a certificate".into());
    }
    let ks_cls = env.class(c"java/security/KeyStore").ok_or("no key store")?;
    let ks_type = env.s_obj(&ks_cls, c"getDefaultType", c"()Ljava/lang/String;", &[]).ok_or_else(|| why("no key store"))?;
    let ks = env.s_obj(&ks_cls, c"getInstance", c"(Ljava/lang/String;)Ljava/security/KeyStore;", &[Val::L(&ks_type)]).ok_or_else(|| why("no key store"))?;
    if !env.void(&ks, c"load", c"(Ljava/io/InputStream;[C)V", &[Val::Null, Val::Null]) {
        return Err(why("the key store could not be made"));
    }
    for i in 0..env.array_len(&certs) {
        let one = env.element(&certs, i).ok_or("a certificate could not be read")?;
        let alias = env.jstring(&format!("dil-ca{i}")).ok_or("no memory")?;
        if !env.void(&ks, c"setCertificateEntry", c"(Ljava/lang/String;Ljava/security/cert/Certificate;)V", &[Val::L(&alias), Val::L(&one)]) {
            return Err(why("a certificate could not be kept"));
        }
    }
    let tmf_cls = env.class(c"javax/net/ssl/TrustManagerFactory").ok_or("no trust manager factory")?;
    let algo = env.s_obj(&tmf_cls, c"getDefaultAlgorithm", c"()Ljava/lang/String;", &[]).ok_or_else(|| why("no trust manager factory"))?;
    let tmf = env.s_obj(&tmf_cls, c"getInstance", c"(Ljava/lang/String;)Ljavax/net/ssl/TrustManagerFactory;", &[Val::L(&algo)]).ok_or_else(|| why("no trust manager factory"))?;
    if !env.void(&tmf, c"init", c"(Ljava/security/KeyStore;)V", &[Val::L(&ks)]) {
        return Err(why("the trust manager factory refused the key store"));
    }
    let managers = env.obj(&tmf, c"getTrustManagers", c"()[Ljavax/net/ssl/TrustManager;", &[]).ok_or_else(|| why("the trust manager factory gave nothing back"))?;
    let ssl_cls = env.class(c"javax/net/ssl/SSLContext").ok_or("no TLS context")?;
    let tls = env.jstring("TLS").ok_or("no memory")?;
    let ctx = env.s_obj(&ssl_cls, c"getInstance", c"(Ljava/lang/String;)Ljavax/net/ssl/SSLContext;", &[Val::L(&tls)]).ok_or_else(|| why("no TLS context"))?;
    if !env.void(&ctx, c"init", c"([Ljavax/net/ssl/KeyManager;[Ljavax/net/ssl/TrustManager;Ljava/security/SecureRandom;)V", &[Val::Null, Val::L(&managers), Val::Null]) {
        return Err(why("the TLS context refused the CA"));
    }
    env.obj(&ctx, c"getSocketFactory", c"()Ljavax/net/ssl/SSLSocketFactory;", &[]).ok_or_else(|| why("no socket factory"))
}

/// "host:port" / "http://host:port/" -> the address.
fn parse_proxy(text: &str) -> Option<(String, i32)> {
    let mut rest = text.split_once("://").map_or(text, |(_, r)| r);
    if let Some(s) = rest.find('/') {
        rest = &rest[..s];
    }
    let (host, port) = rest.rsplit_once(':')?;
    let port: i32 = port.parse().ok().filter(|p| (1..=65535).contains(p))?;
    (!host.is_empty() && port.to_string().len() == rest.len() - host.len() - 1).then(|| (host.to_string(), port))
}

fn disconnect(env: &Env, conn: &Obj) {
    env.void(conn, c"disconnect", c"()V", &[]);
}

/// Takes a disconnect away from the Transfer when the hop is over.
struct Abortable<'a> {
    t: &'a mut dyn Transfer,
    set: bool,
}

impl Drop for Abortable<'_> {
    fn drop(&mut self) {
        if self.set {
            self.t.abortable(None); // no abort can be running after this
        }
    }
}

fn perform(r: &Request, t: &mut dyn Transfer) {
    let Some(env) = Env::here() else {
        return fail(t.out(), Error::Internal, "no JVM: the activity is gone, or rdil's host has not started");
    };
    if !r.proxy_user.is_empty() {
        if crate::detail::proxy_auth_enabled() && super::socket_android::proxy_path(r, t) {
            return;
        }
        if super::env_log_enabled() {
            log("proxy credentials were given, but proxy auth was never enabled: HttpURLConnection will not answer the proxy with them");
        }
    }
    let Some(url_text) = env.jstring(&r.url) else { return fail(t.out(), Error::Internal, "no memory") };
    let Some(url_cls) = env.class(c"java/net/URL") else { return fail(t.out(), Error::Internal, "java.net is not reachable from this process") };
    let Some(url) = env.new_object(&url_cls, c"(Ljava/lang/String;)V", &[Val::L(&url_text)]) else {
        let (e, m) = thrown_or((Error::BadUrl, ""));
        let m = if m.is_empty() { format!("not a URL: {}", r.url) } else { m };
        return fail(t.out(), e, m);
    };
    let conn = if r.proxy.is_empty() {
        env.obj(&url, c"openConnection", c"()Ljava/net/URLConnection;", &[])
    } else {
        let Some((host, port)) = parse_proxy(&r.proxy) else { return fail(t.out(), Error::BadUrl, format!("not a proxy address: {}", r.proxy)) };
        let made = (|| {
            let isa_cls = env.class(c"java/net/InetSocketAddress")?;
            let h = env.jstring(&host)?;
            let addr = env.new_object(&isa_cls, c"(Ljava/lang/String;I)V", &[Val::L(&h), Val::I(port)])?;
            let ty_cls = env.class(c"java/net/Proxy$Type")?;
            let http = env.s_get_obj(&ty_cls, c"HTTP", c"Ljava/net/Proxy$Type;")?;
            let proxy_cls = env.class(c"java/net/Proxy")?;
            env.new_object(&proxy_cls, c"(Ljava/net/Proxy$Type;Ljava/net/SocketAddress;)V", &[Val::L(&http), Val::L(&addr)])
        })();
        let Some(proxy) = made else {
            let (_, m) = thrown_or((Error::Unsupported, "this platform does not offer a per-request proxy"));
            return fail(t.out(), Error::BadUrl, m);
        };
        env.obj(&url, c"openConnection", c"(Ljava/net/Proxy;)Ljava/net/URLConnection;", &[Val::L(&proxy)])
    };
    let Some(conn) = conn else {
        let (e, m) = thrown_or((Error::Internal, "openConnection() gave nothing back"));
        return fail(t.out(), e, m);
    };
    let Some(http_cls) = env.class(c"java/net/HttpURLConnection") else { return fail(t.out(), Error::Internal, "java.net is not reachable from this process") };
    if !env.is_instance_of(&conn, &http_cls) {
        return fail(t.out(), Error::BadUrl, format!("not an http or https URL: {}", r.url));
    }
    // a disconnect from another thread breaks a blocked read
    let t = {
        let g = env.global(&conn).map(Arc::new);
        let set = g.is_some();
        if let Some(g) = g {
            t.abortable(Some(Arc::new(move || {
                if let Some(e) = Env::here() {
                    e.void(&*g, c"disconnect", c"()V", &[]);
                }
            })));
        }
        Abortable { t, set }
    };
    let t = &mut *t.t;
    let https = env.class(c"javax/net/ssl/HttpsURLConnection");
    let is_https = https.as_ref().is_some_and(|h| env.is_instance_of(&conn, h));
    let body_coming = t.length() != 0 || matches!(r.method, Method::Post | Method::Put | Method::Patch);
    let set_ssl = |f: &Obj| env.void(&conn, c"setSSLSocketFactory", c"(Ljavax/net/ssl/SSLSocketFactory;)V", &[Val::L(f)]);

    // Pins checked inside the handshake (dil.DilPinning), when the build carries the dex.
    let mut pinned_in_handshake = false;
    if !r.tls.pins.is_empty() && is_https {
        let pin_cls = dex_class(&env, "dil.DilPinning", "dil_net_pinning.dex");
        if let Some(pin_cls) = pin_cls {
            let Some(pins) = env.strings(&r.tls.pins) else { return fail(t.out(), Error::Internal, "no memory for the pins") };
            let Some(ca) = env.jstring(&r.tls.ca_pem) else { return fail(t.out(), Error::Internal, "no memory") };
            let Some(factory) = env.s_obj(&pin_cls, c"socketFactory", c"([Ljava/lang/String;ZLjava/lang/String;)Ljavax/net/ssl/SSLSocketFactory;", &[Val::L(&pins), Val::Z(r.tls.verify), Val::L(&ca)]) else {
                let (_, m) = thrown_or((Error::Tls, "the pinned TLS context could not be made"));
                return fail(t.out(), Error::Tls, m);
            };
            if !set_ssl(&factory) {
                let (_, m) = thrown_or((Error::Tls, "the pinned TLS context could not be used"));
                return fail(t.out(), Error::Tls, m);
            }
            pinned_in_handshake = true;
        } else if body_coming {
            return fail(t.out(), Error::Unsupported, "pinning a request that has a body needs rdil's embedded dex, which this build does not carry: without it the request's headers would reach the server before its certificate is checked");
        }
    }
    if !r.tls.ca_pem.is_empty() && !pinned_in_handshake {
        if !is_https {
            return fail(t.out(), Error::Tls, "a custom CA needs an https URL");
        }
        match ca_socket_factory(&env, &r.tls.ca_pem) {
            Ok(f) => {
                if !set_ssl(&f) {
                    let (_, m) = thrown_or((Error::Tls, "the custom CA could not be used"));
                    return fail(t.out(), Error::Tls, m);
                }
            }
            Err(why) => return fail(t.out(), Error::Tls, format!("the custom CA could not be used: {why}")),
        }
    }
    if !r.tls.verify && is_https {
        let Some(trust) = dex_class(&env, "dil.DilTrustAll", "dil_net_trustall.dex") else {
            return fail(t.out(), Error::Unsupported, "turning certificate verification off needs rdil's embedded dex, which this build does not carry");
        };
        if r.tls.ca_pem.is_empty() && !pinned_in_handshake {
            let Some(f) = env.s_obj(&trust, c"socketFactory", c"()Ljavax/net/ssl/SSLSocketFactory;", &[]) else {
                let (_, m) = thrown_or((Error::Tls, "no TLS context"));
                return fail(t.out(), Error::Tls, m);
            };
            set_ssl(&f);
        }
        let ok = env.s_obj(&trust, c"hostnameVerifier", c"()Ljavax/net/ssl/HostnameVerifier;", &[]).is_some_and(|v| env.void(&conn, c"setHostnameVerifier", c"(Ljavax/net/ssl/HostnameVerifier;)V", &[Val::L(&v)]));
        if !ok {
            let (_, m) = thrown_or((Error::Tls, "the hostname check could not be turned off"));
            return fail(t.out(), Error::Tls, m);
        }
    }

    let Some(method) = env.jstring(r.method.name()) else { return fail(t.out(), Error::Internal, "no memory") };
    if !env.void(&conn, c"setRequestMethod", c"(Ljava/lang/String;)V", &[Val::L(&method)]) {
        let m = jni::take_thrown().map(|t| t.message).unwrap_or_default();
        disconnect(&env, &conn);
        return fail(t.out(), Error::Unsupported, format!("{} is not a method java.net will send: {m}", r.method.name()));
    }
    env.void(&conn, c"setConnectTimeout", c"(I)V", &[Val::I(r.connect_timeout_ms.max(0))]);
    env.void(&conn, c"setReadTimeout", c"(I)V", &[Val::I(r.read_timeout_ms.max(0))]);
    env.void(&conn, c"setInstanceFollowRedirects", c"(Z)V", &[Val::Z(false)]); // the core follows
    env.void(&conn, c"setUseCaches", c"(Z)V", &[Val::Z(false)]); // the core's cache, not the platform's
    for h in r.headers.iter() {
        if let (Some(n), Some(v)) = (env.jstring(&h.name), env.jstring(&h.value)) {
            // a header the platform reserves throws; not fatal
            env.void(&conn, c"setRequestProperty", c"(Ljava/lang/String;Ljava/lang/String;)V", &[Val::L(&n), Val::L(&v)]);
        }
    }
    let _ = jni::take_thrown();

    let wants_pins = !r.tls.pins.is_empty() || r.tls.report_peer_pin;
    let check_pins = |t: &mut dyn Transfer| -> bool {
        if !wants_pins {
            return true;
        }
        let out = t.out();
        let (spki, cert) = match peer_pins(&env, &conn) {
            Ok(p) => p,
            Err(trouble) => {
                if r.tls.pins.is_empty() {
                    return true; // only asked to report; nothing to enforce
                }
                fail(out, Error::Tls, trouble);
                return false;
            }
        };
        out.peer_pin = if spki.is_empty() { cert.clone() } else { spki.clone() };
        out.peer_cert = cert.clone();
        if r.tls.pins.is_empty() || r.tls.pins.iter().any(|w| *w == spki || *w == cert) {
            return true;
        }
        let pin = out.peer_pin.clone();
        fail(out, Error::Tls, format!("the server's certificate does not match any pin (it is {pin})"));
        false
    };

    if body_coming {
        let length = t.length();
        env.void(&conn, c"setDoOutput", c"(Z)V", &[Val::Z(true)]);
        if length >= 0 {
            env.void(&conn, c"setFixedLengthStreamingMode", c"(J)V", &[Val::J(length)]);
        } else {
            env.void(&conn, c"setChunkedStreamingMode", c"(I)V", &[Val::I(0)]);
        }
        let _ = jni::take_thrown();
        let Some(stream) = env.obj(&conn, c"getOutputStream", c"()Ljava/io/OutputStream;", &[]) else {
            let (e, m) = thrown_or((Error::Io, "the request body had nowhere to go"));
            disconnect(&env, &conn);
            return fail(t.out(), e, m);
        };
        if !check_pins(t) {
            disconnect(&env, &conn);
            return;
        }
        let Some(block) = env.zeroed_bytes(CHUNK) else {
            disconnect(&env, &conn);
            return fail(t.out(), Error::Internal, "no memory for a transfer buffer");
        };
        let mut buf = vec![0u8; CHUNK];
        let mut sent = 0i64;
        let mut trouble: Option<(Error, String)> = None;
        loop {
            if t.cancelled() {
                trouble = Some((Error::Cancelled, "cancelled".into()));
                break;
            }
            let n = t.pull(&mut buf);
            if n == 0 {
                if t.cancelled() {
                    trouble = Some((Error::Cancelled, "cancelled".into()));
                }
                break;
            }
            if !env.write_region(&block, &buf[..n]) || !env.void(&stream, c"write", c"([BII)V", &[Val::L(&block), Val::I(0), Val::I(n as i32)]) {
                trouble = Some(thrown_or((Error::Io, "the request body could not be written")));
                break;
            }
            sent += n as i64;
            t.sent(sent, length);
        }
        if trouble.is_none() {
            env.void(&stream, c"flush", c"()V", &[]);
            let _ = jni::take_thrown();
        }
        env.void(&stream, c"close", c"()V", &[]);
        if let Some((e, m)) = trouble {
            disconnect(&env, &conn);
            return fail(t.out(), e, m);
        }
    } else if wants_pins {
        if !env.void(&conn, c"connect", c"()V", &[]) {
            let (e, m) = thrown_or((Error::Io, "the connection could not be made"));
            disconnect(&env, &conn);
            return fail(t.out(), e, m);
        }
        if !check_pins(t) {
            disconnect(&env, &conn);
            return;
        }
    }

    let code = env.int(&conn, c"getResponseCode", c"()I", &[]);
    let Some(code) = code.filter(|c| *c > 0) else {
        let (e, m) = thrown_or((Error::Io, "no status line came back"));
        disconnect(&env, &conn);
        return fail(t.out(), e, m);
    };
    {
        let out = t.out();
        out.status = code;
        out.status_text = env.string(&conn, c"getResponseMessage", &[]).unwrap_or_default();
        if let Some(u) = env.obj(&conn, c"getURL", c"()Ljava/net/URL;", &[]) {
            out.url = env.text_of(&u);
        }
        for i in 0.. {
            let key = env.obj(&conn, c"getHeaderFieldKey", c"(I)Ljava/lang/String;", &[Val::I(i)]);
            let value = env.obj(&conn, c"getHeaderField", c"(I)Ljava/lang/String;", &[Val::I(i)]);
            if jni::take_thrown().is_some() {
                break;
            }
            match (key, value) {
                (None, None) => break, // past the end
                (None, _) => continue, // the status line
                (Some(k), v) => out.headers.add(&env.text(&k), &v.map(|v| env.text(&v)).unwrap_or_default()),
            }
        }
    }
    let total = super::content_length(&t.out().headers);
    t.answering();
    t.received(0, total);
    if r.method != Method::Head {
        let stream = if code >= 400 { env.obj(&conn, c"getErrorStream", c"()Ljava/io/InputStream;", &[]) } else { env.obj(&conn, c"getInputStream", c"()Ljava/io/InputStream;", &[]) };
        if stream.is_none() {
            if let Some(th) = jni::take_thrown() {
                t.out().message = th.message;
            }
        }
        if let (Some(stream), Some(block)) = (stream, env.zeroed_bytes(CHUNK)) {
            let mut buf = vec![0u8; CHUNK];
            let mut got = 0i64;
            loop {
                if t.cancelled() {
                    break;
                }
                let Some(n) = env.int(&stream, c"read", c"([B)I", &[Val::L(&block)]) else {
                    let (e, m) = thrown_or((Error::Io, "the answer could not be read"));
                    let out = t.out();
                    out.error = e;
                    out.message = m;
                    out.body.clear();
                    break;
                };
                if n < 0 {
                    break; // end of stream
                }
                if n == 0 {
                    continue;
                }
                if !env.read_region(&block, &mut buf, n as usize) {
                    let out = t.out();
                    out.error = Error::Internal;
                    out.message = "the answer's bytes could not be copied".into();
                    break;
                }
                got += n as i64;
                if !t.push(&buf[..n as usize]) {
                    break; // the core is done with this transfer; it says why
                }
                t.received(got, total);
            }
            env.void(&stream, c"close", c"()V", &[]);
        }
    }
    disconnect(&env, &conn);
    let _ = jni::take_thrown();
}
