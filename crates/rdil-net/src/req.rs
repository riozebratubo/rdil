//! The thin runtime under a compiled .req file (DIL's dil_net_req.h / .cpp,
//! dil_net_req_json.cpp, dil_net_req_map.cpp, dil_net_req_dirs.cpp, dil_net_req_model.h).
//!
//! rdilc turns each block of a .req into a struct with typed setters plus a static
//! [`RequestDesc`]. Nothing here speaks HTTP: a descriptor and its values become a
//! [`crate::Request`] and go through [`crate::send`], so a .req request is cancellable,
//! retryable and cookie-aware as a hand-written one is, and its handler runs on the frame
//! thread like every other completion.

use crate::{content_type_for_path, detail, percent_encode, AuthScheme, Error, Fields, Handle, Headers, Method, Multipart, ProgressHandler, Request, Response, Transform, Url};
use rdil_core::PostHost;
use rdil_ui::Cx;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldType {
    String,
    Int,
    Real,
    Bool,
    StringList,
    File,
}

pub fn field_type_name(t: FieldType) -> &'static str {
    match t {
        FieldType::String => "string",
        FieldType::Int => "int",
        FieldType::Real => "real",
        FieldType::Bool => "bool",
        FieldType::StringList => "list<string>",
        FieldType::File => "file",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Header,
    Query,
    Post,
    Interp,
}

/// One declared field.
#[derive(Clone, Copy, Debug)]
pub struct FieldDesc {
    /// the wire name, exactly as the .req wrote it
    pub name: &'static str,
    /// the default as text
    pub def: Option<&'static str>,
    /// a list<string>'s default
    pub def_list: Option<&'static [&'static str]>,
    pub ty: FieldType,
    pub place: Place,
    pub required: bool,
    pub omit: bool,
    /// a File field's `type "..."`; "" is guessed from the path
    pub ctype: &'static str,
    /// `param raw string`: into a url as given
    pub raw: bool,
}

impl FieldDesc {
    pub fn has_default(&self) -> bool {
        self.def.is_some() || self.def_list.is_some()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyKind {
    Form,
    Json,
    Multipart,
    Raw,
    File,
}

pub fn body_kind_name(k: BodyKind) -> &'static str {
    match k {
        BodyKind::Form => "form",
        BodyKind::Json => "json",
        BodyKind::Multipart => "multipart",
        BodyKind::Raw => "raw",
        BodyKind::File => "file",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResultKind {
    None,
    Text,
    Bytes,
    Json,
    JsonObject,
    JsonArray,
    JsonModel,
    File,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthKind {
    None,
    Basic,
    Bearer,
    Digest,
    Any,
}

/// What the .req said, as static data.
#[derive(Debug)]
pub struct RequestDesc {
    pub id: &'static str,
    pub name: &'static str,
    pub file: &'static str,
    pub line: i32,
    pub method: Method,
    pub base: &'static str,
    pub url: &'static str,
    /// sorted by name
    pub fields: &'static [FieldDesc],
    pub connect_timeout_ms: i32,
    pub read_timeout_ms: i32,
    pub first_byte_timeout_ms: i32,
    pub stall_timeout_ms: i32,
    pub retry_attempts: i32,
    pub max_redirects: i32,
    pub follow_redirects: bool,
    pub use_cookies: bool,
    pub discard_body: bool,
    pub proxy: &'static str,
    pub agent: &'static str,
    pub auth: AuthKind,
    pub auth_a: &'static str,
    pub auth_b: &'static str,
    pub tls_pins: &'static [&'static str],
    pub tls_ca_pem: &'static str,
    pub tls_cleartext: bool,
    pub body: BodyKind,
    pub body_text: &'static str,
    pub body_type: &'static str,
    pub result: ResultKind,
    pub file_dir: &'static str,
    pub file_name: &'static str,
}

impl RequestDesc {
    pub fn sendable(&self) -> bool {
        !self.url.is_empty()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Failure {
    #[default]
    None,
    BadUrl,
    Offline,
    Resolve,
    Connect,
    Timeout,
    Tls,
    Io,
    TooManyRedirects,
    Cancelled,
    Unsupported,
    Internal,
    HttpStatus,
    MissingField,
    UnknownField,
    BadField,
    BadJson,
    MissingMember,
    BadMember,
    FileWrite,
    NotSendable,
    BadTemplate,
}

pub fn failure_name(f: Failure) -> &'static str {
    match f {
        Failure::None => "none",
        Failure::BadUrl => "bad url",
        Failure::Offline => "offline",
        Failure::Resolve => "resolve",
        Failure::Connect => "connect",
        Failure::Timeout => "timeout",
        Failure::Tls => "tls",
        Failure::Io => "io",
        Failure::TooManyRedirects => "too many redirects",
        Failure::Cancelled => "cancelled",
        Failure::Unsupported => "unsupported",
        Failure::Internal => "internal",
        Failure::HttpStatus => "http status",
        Failure::MissingField => "missing field",
        Failure::UnknownField => "unknown field",
        Failure::BadField => "bad field",
        Failure::BadJson => "bad json",
        Failure::MissingMember => "missing member",
        Failure::BadMember => "bad member",
        Failure::FileWrite => "file write",
        Failure::NotSendable => "not sendable",
        Failure::BadTemplate => "bad template",
    }
}

pub fn failure_of(e: Error) -> Failure {
    match e {
        Error::None => Failure::None,
        Error::BadUrl => Failure::BadUrl,
        Error::Offline => Failure::Offline,
        Error::Resolve => Failure::Resolve,
        Error::Connect => Failure::Connect,
        Error::Timeout => Failure::Timeout,
        Error::Tls => Failure::Tls,
        Error::Io => Failure::Io,
        Error::TooManyRedirects => Failure::TooManyRedirects,
        Error::Cancelled => Failure::Cancelled,
        Error::Unsupported => Failure::Unsupported,
        Error::Internal => Failure::Internal,
    }
}

/// A failure and what it names.
pub type Why = (Failure, String);

//-----------------------------------------------------------------------------
// Logging
//-----------------------------------------------------------------------------

static LOGGING: AtomicBool = AtomicBool::new(false);
static SINK: Mutex<Option<fn(&str)>> = Mutex::new(None);

pub fn set_logging(on: bool) {
    LOGGING.store(on, Ordering::Relaxed);
}

/// Where the same lines go beside the platform's log (the preview panel's request log).
pub fn set_log_sink(sink: Option<fn(&str)>) {
    *lock(&SINK) = sink;
}

/// One line per request naming the block, what it resolved to and what came back: on with
/// debug.dil.req on Android and DIL_REQ_LOG elsewhere, with set_logging() or a sink, and
/// with the transport's own log (two switches for one request is one too many).
pub fn logging() -> bool {
    LOGGING.load(Ordering::Relaxed) || crate::backend::switched_on("DIL_REQ_LOG", "debug.dil.req") || lock(&SINK).is_some() || crate::logging()
}

fn log_line(text: &str) {
    crate::backend::log(text);
    let s = *lock(&SINK);
    if let Some(s) = s {
        s(text);
    }
}

//-----------------------------------------------------------------------------
// What comes back
//-----------------------------------------------------------------------------

/// The facts every result form carries.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    pub success: bool,
    pub status: i32,
    pub failure: Failure,
    pub message: String,
    pub total_ms: i64,
    pub receiving_ms: i64,
    pub sent: i64,
    pub received: i64,
    pub attempts: i32,
    pub url: String,
    pub headers: Headers,
    pub body: Vec<u8>,
}

impl Outcome {
    pub fn new() -> Outcome {
        Outcome { attempts: 1, ..Outcome::default() }
    }

    /// One line for a screen or a log.
    pub fn summary(&self) -> String {
        if self.failure == Failure::None {
            let mut s = format!("{}, {} bytes in {} ms", self.status, self.received, self.total_ms);
            if self.attempts > 1 {
                s.push_str(", after trying again");
            }
            return s;
        }
        let mut s = failure_name(self.failure).to_string();
        if self.failure == Failure::HttpStatus {
            s.push_str(&format!(" {}", self.status));
        }
        if !self.message.is_empty() {
            s.push_str(": ");
            s.push_str(&self.message);
        }
        s
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// What the id-keyed API gives back.
pub type ReqResult = Outcome;

//-----------------------------------------------------------------------------
// The values a caller sets
//-----------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
struct Slot {
    text: String,
    list: Vec<String>,
    set: bool,
}

/// One slot per declared field.
#[derive(Clone, Debug, Default)]
pub struct Bag {
    desc: Option<&'static RequestDesc>,
    slots: Vec<Slot>,
}

fn real_text(v: f64) -> String {
    if v.is_nan() {
        return "NaN".to_string();
    }
    if v.is_infinite() {
        return if v < 0.0 { "-Infinity" } else { "Infinity" }.to_string();
    }
    // %.*g, the shortest of 15..17 digits that reads back
    for prec in 15..=17 {
        let s = g_format(v, prec);
        if prec == 17 || rdil_sys::parse_f64(&s) == Some(v) {
            return s;
        }
    }
    v.to_string()
}

/// C's `%.*g`.
fn g_format(v: f64, digits: usize) -> String {
    if v == 0.0 {
        return if v.is_sign_negative() { "-0" } else { "0" }.to_string();
    }
    let sci = format!("{:.*e}", digits - 1, v);
    let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let trim = |s: &str| if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s.to_string() };
    if exp < -4 || exp >= digits as i32 {
        return format!("{}e{}{:02}", trim(mantissa), if exp < 0 { '-' } else { '+' }, exp.abs());
    }
    trim(&format!("{:.*}", (digits as i32 - 1 - exp).max(0) as usize, v))
}

fn parse_as(t: FieldType, input: &str) -> Result<String, String> {
    match t {
        FieldType::String | FieldType::StringList | FieldType::File => Ok(input.to_string()),
        FieldType::Int => {
            let b = input.as_bytes();
            let first = usize::from(!b.is_empty() && (b[0] == b'-' || b[0] == b'+'));
            if first >= b.len() || !b[first..].iter().all(u8::is_ascii_digit) {
                return Err(format!("\"{input}\" is not a whole number"));
            }
            input.trim_start_matches('+').parse::<i64>().map(|v| v.to_string()).map_err(|_| format!("\"{input}\" does not fit in 64 bits"))
        }
        FieldType::Real => {
            if input.is_empty() || input.starts_with(|c: char| c.is_ascii_whitespace()) {
                return Err(format!("\"{input}\" is not a number"));
            }
            match rdil_sys::parse_f64(input) {
                Some(v) => Ok(real_text(v)),
                None => Err(format!("\"{input}\" is not a number")),
            }
        }
        FieldType::Bool => match input {
            "true" | "1" => Ok("true".to_string()),
            "false" | "0" => Ok("false".to_string()),
            _ => Err(format!("\"{input}\" is not true or false")),
        },
    }
}

impl Bag {
    pub fn new(d: &'static RequestDesc) -> Bag {
        Bag { desc: Some(d), slots: vec![Slot::default(); d.fields.len()] }
    }

    /// What a generated setter calls (`i` is a constant there).
    pub fn put(&mut self, i: usize, v: String) {
        if let Some(s) = self.slots.get_mut(i) {
            s.text = v;
            s.set = true;
        }
    }

    pub fn put_list(&mut self, i: usize, v: Vec<String>) {
        if let Some(s) = self.slots.get_mut(i) {
            s.list = v;
            s.set = true;
        }
    }

    /// What make_request's two maps call.
    pub fn put_text(&mut self, name: &str, value: &str, header: bool) -> Result<(), Why> {
        let Some(at) = self.index_of(name) else { return Err((Failure::UnknownField, format!("\"{name}\" is not declared"))) };
        let f = self.desc.expect("a desc").fields[at];
        let is_header = f.place == Place::Header;
        if is_header != header {
            return Err((Failure::UnknownField, format!("\"{name}\" is declared as a {}, not as a {}", if is_header { "header" } else { "param" }, if header { "header" } else { "param" })));
        }
        let parsed = parse_as(f.ty, value).map_err(|bad| (Failure::BadField, format!("\"{name}\" is {}: {bad}", field_type_name(f.ty))))?;
        if f.ty == FieldType::StringList {
            let mut l = if self.slots[at].set { self.slots[at].list.clone() } else { Vec::new() };
            l.push(parsed);
            self.put_list(at, l);
        } else {
            self.put(at, parsed);
        }
        Ok(())
    }

    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.desc?.fields.binary_search_by(|f| f.name.cmp(name)).ok()
    }

    pub fn desc(&self) -> Option<&'static RequestDesc> {
        self.desc
    }

    pub fn is_set(&self, i: usize) -> bool {
        self.slots.get(i).is_some_and(|s| s.set)
    }

    pub fn text(&self, i: usize) -> &str {
        self.slots.get(i).map_or("", |s| &s.text)
    }

    pub fn list(&self, i: usize) -> &[String] {
        self.slots.get(i).map_or(&[], |s| &s.list)
    }

    /// What was set, or the declared default; None for unset with no default.
    pub fn effective(&self, i: usize) -> Option<String> {
        let s = self.slots.get(i)?;
        if s.set {
            return Some(s.text.clone());
        }
        self.desc?.fields[i].def.map(str::to_string)
    }
}

//-----------------------------------------------------------------------------
// Interpolation
//-----------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encode {
    Url,
    Raw,
    File,
}

/// Where {cache}, {files} and {external} point.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Dirs {
    pub cache: String,
    pub files: String,
    pub external: String,
}

static DIRS: Mutex<Option<Dirs>> = Mutex::new(None);

/// Overrides what the platform would say (a test, a tool).
pub fn set_dirs(d: Dirs) {
    *lock(&DIRS) = Some(d);
}

/// What the host said its directories are (the first request that interpolates one asks).
pub fn set_platform_dirs(cx: &Cx) {
    let mut g = lock(&DIRS);
    if g.is_none() {
        *g = Some(Dirs { cache: rdil_ui::screen::platform::cache_dir(cx).to_string(), files: rdil_ui::screen::platform::files_dir(cx).to_string(), external: String::new() });
    }
}

pub fn dirs() -> Dirs {
    lock(&DIRS).clone().unwrap_or_default()
}

/// mkdir -p.
pub fn make_directories(path: &str) -> bool {
    path.is_empty() || std::fs::create_dir_all(path).is_ok() || detail::path_kind(path) == 2
}

fn epoch_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

fn for_filename(v: &str) -> String {
    v.chars().map(|c| if (c as u32) < 0x20 || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c }).collect()
}

fn no_dot_segments(out: &mut [u8], values: &[(usize, usize)]) {
    let mut begin = 0;
    for i in 0..=out.len() {
        if i < out.len() && out[i] != b'/' && out[i] != b'\\' {
            continue;
        }
        let n = i - begin;
        if (n == 1 && out[begin] == b'.') || (n == 2 && out[begin] == b'.' && out[begin + 1] == b'.') {
            for &(a, b) in values {
                for k in a.max(begin)..b.min(i) {
                    out[k] = b'_';
                }
            }
        }
        begin = i + 1;
    }
}

fn encoded(v: &str, enc: Encode) -> String {
    match enc {
        Encode::Url => percent_encode(v),
        Encode::File => for_filename(v),
        Encode::Raw => v.to_string(),
    }
}

fn interp(d: &RequestDesc, b: &Bag, tmpl: &str, enc: Encode, expand: bool) -> Result<String, Why> {
    let mut out = String::new();
    let mut values = Vec::new();
    let t = tmpl.as_bytes();
    let mut p = 0;
    while p < t.len() {
        if t[p] == b'{' && t.get(p + 1) == Some(&b'{') {
            out.push('{');
            p += 2;
            continue;
        }
        if t[p] == b'}' && t.get(p + 1) == Some(&b'}') {
            out.push('}');
            p += 2;
            continue;
        }
        if t[p] != b'{' {
            let ch = tmpl[p..].chars().next().unwrap_or('?');
            out.push(ch);
            p += ch.len_utf8();
            continue;
        }
        let Some(close) = tmpl[p..].find('}').map(|c| c + p) else { return Err((Failure::BadTemplate, format!("unclosed {{ in \"{tmpl}\""))) };
        let name = &tmpl[p + 1..close];
        p = close + 1;
        match name {
            "id" => {
                out.push_str(&encoded(d.id, enc));
                continue;
            }
            "now" => {
                out.push_str(&epoch_ms().to_string());
                continue;
            }
            "cache" | "files" | "external" => {
                let dd = dirs();
                let dir = match name {
                    "cache" => dd.cache,
                    "files" => dd.files,
                    _ => dd.external,
                };
                if dir.is_empty() {
                    return Err((Failure::BadTemplate, format!("{{{name}}} has no directory: the platform did not name one, and dil::net::req::set_dirs() was not called")));
                }
                out.push_str(&dir);
                continue;
            }
            _ => {}
        }
        let Some(at) = b.index_of(name) else { return Err((Failure::BadTemplate, format!("{{{name}}} is neither a field of {} nor a builtin", d.name))) };
        let f = d.fields[at];
        if f.ty == FieldType::StringList {
            return Err((Failure::BadTemplate, format!("{{{name}}} is a list<string> and has no single value")));
        }
        let Some(mut v) = b.effective(at) else {
            if f.omit {
                continue;
            }
            return Err((Failure::MissingField, format!("\"{name}\" was never set")));
        };
        if expand && !b.is_set(at) {
            if let Some(def) = f.def {
                v = interp(d, b, def, Encode::Raw, false)?;
            }
        }
        let from = out.len();
        out.push_str(&if f.raw { v } else { encoded(&v, enc) });
        if enc == Encode::File {
            values.push((from, out.len()));
        }
    }
    if enc == Encode::File && !values.is_empty() {
        let mut bytes = out.into_bytes();
        no_dot_segments(&mut bytes, &values);
        out = String::from_utf8(bytes).unwrap_or_default();
    }
    Ok(out)
}

/// `{FieldName}` and the builtins {id}, {now}, {cache}, {files}, {external}; `{{` a brace.
pub fn interpolate(d: &RequestDesc, b: &Bag, tmpl: &str, enc: Encode) -> Result<String, Why> {
    interp(d, b, tmpl, enc, true)
}

fn json_string(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn json_real(v: &str) -> String {
    match rdil_sys::parse_f64(v) {
        Some(d) if d.is_finite() => v.to_string(),
        _ => "null".to_string(),
    }
}

fn header_safe(v: &str) -> bool {
    !v.contains(['\r', '\n'])
}

//-----------------------------------------------------------------------------
// Making the request
//-----------------------------------------------------------------------------

/// The Request a descriptor and its values come to.
pub fn build(d: &RequestDesc, b: &Bag) -> Result<Request, Why> {
    let mut out = Request::default();
    if !d.sendable() {
        return Err((Failure::NotSendable, format!("{} declares no url, so there is nowhere to send it", d.name)));
    }
    for (i, f) in d.fields.iter().enumerate() {
        if f.required && !b.is_set(i) {
            return Err((Failure::MissingField, format!("\"{}\" was never set", f.name)));
        }
    }
    let url = interpolate(d, b, d.url, Encode::Url)?;
    if !d.base.is_empty() {
        let base = interpolate(d, b, d.base, Encode::Url)?;
        let Some(parsed) = Url::parse(&base) else { return Err((Failure::BadUrl, format!("base is not an absolute URL: {base}"))) };
        let Some(full) = Url::resolve(&parsed, &url) else { return Err((Failure::BadUrl, format!("\"{url}\" does not resolve against {base}"))) };
        out.url = full.str();
    } else {
        let Some(parsed) = Url::parse(&url) else { return Err((Failure::BadUrl, format!("not an absolute URL, and the block declares no base: {url}"))) };
        out.url = parsed.str();
    }
    if out.url.bytes().any(|u| u < 0x20 || u == 0x7f || u == b' ') {
        return Err((Failure::BadUrl, format!("the url holds a control character or a space, which a request line cannot carry: {}", out.url)));
    }
    out.method = d.method;
    if d.auth != AuthKind::None {
        let a = interpolate(d, b, d.auth_a, Encode::Raw)?;
        let c = if d.auth != AuthKind::Bearer { interpolate(d, b, d.auth_b, Encode::Raw)? } else { String::new() };
        if !header_safe(&a) || !header_safe(&c) {
            return Err((Failure::BadField, "an auth value holds a CR or LF, which cannot go in a header".to_string()));
        }
        match d.auth {
            AuthKind::Basic => out = out.basic(&a, &c),
            AuthKind::Digest | AuthKind::Any => {
                crate::digest::enable();
                out.auth_scheme = if d.auth == AuthKind::Digest { AuthScheme::Digest } else { AuthScheme::Any };
                out.auth_user = a;
                out.auth_password = c;
            }
            _ => out = out.bearer(&a),
        }
    }
    let mut post_parts: Vec<(&FieldDesc, String)> = Vec::new();
    for (i, f) in d.fields.iter().enumerate() {
        if f.place == Place::Interp {
            continue;
        }
        if f.ty == FieldType::StringList {
            let values: Vec<String> = if b.is_set(i) {
                b.list(i).to_vec()
            } else if let Some(defs) = f.def_list {
                let mut v = Vec::new();
                for one in defs {
                    v.push(interpolate(d, b, one, Encode::Raw)?);
                }
                v
            } else {
                continue;
            };
            for v in values {
                match f.place {
                    Place::Header => {
                        if !header_safe(&v) {
                            return Err((Failure::BadField, format!("\"{}\" holds a CR or LF, which cannot go in a header", f.name)));
                        }
                        out.headers.add(f.name, &v);
                    }
                    Place::Post => post_parts.push((f, v)),
                    _ => out.add_param(f.name, &v),
                }
            }
            continue;
        }
        let v = if b.is_set(i) {
            b.text(i).to_string()
        } else if let Some(def) = f.def {
            interpolate(d, b, def, Encode::Raw)?
        } else {
            continue;
        };
        match f.place {
            Place::Header => {
                if !header_safe(&v) {
                    return Err((Failure::BadField, format!("\"{}\" holds a CR or LF, which cannot go in a header", f.name)));
                }
                out.headers.set(f.name, &v);
            }
            Place::Post => post_parts.push((f, v)),
            _ => out.add_param(f.name, &v),
        }
    }
    match d.body {
        BodyKind::Form => {
            let form: Fields = post_parts.iter().map(|(f, v)| (f.name.to_string(), v.clone())).collect();
            if !form.is_empty() {
                out = out.form(&form);
                if !d.body_type.is_empty() {
                    out.headers.set("Content-Type", d.body_type);
                }
            }
        }
        BodyKind::Json => {
            let mut body = String::from("{");
            let mut list_name = "";
            for (f, v) in &post_parts {
                if f.ty == FieldType::StringList {
                    if list_name != f.name {
                        if !list_name.is_empty() {
                            body.push(']');
                        }
                        if body.len() > 1 {
                            body.push(',');
                        }
                        list_name = f.name;
                        body.push_str(&json_string(f.name));
                        body.push_str(":[");
                    } else {
                        body.push(',');
                    }
                    body.push_str(&json_string(v));
                    continue;
                }
                if !list_name.is_empty() {
                    body.push(']');
                    list_name = "";
                }
                if body.len() > 1 {
                    body.push(',');
                }
                body.push_str(&json_string(f.name));
                body.push(':');
                match f.ty {
                    FieldType::Int | FieldType::Bool => body.push_str(v),
                    FieldType::Real => body.push_str(&json_real(v)),
                    _ => body.push_str(&json_string(v)),
                }
            }
            if !list_name.is_empty() {
                body.push(']');
            }
            body.push('}');
            out = out.content(body, if d.body_type.is_empty() { "application/json" } else { d.body_type });
        }
        BodyKind::Multipart => {
            let mut m = Multipart::new();
            for (f, v) in &post_parts {
                if f.ty != FieldType::File {
                    m = m.field(f.name, v);
                    continue;
                }
                if detail::path_kind(v) != 1 {
                    return Err((Failure::FileWrite, format!("\"{}\" names a file that is not there: {v}", f.name)));
                }
                m = m.file(f.name, v, f.ctype);
            }
            m.apply(&mut out);
            if !d.body_type.is_empty() {
                out.headers.set("Content-Type", &format!("{}; boundary={}", d.body_type, m.boundary()));
            }
        }
        BodyKind::Raw => {
            let text = interpolate(d, b, d.body_text, Encode::Raw)?;
            out = out.content(text, if d.body_type.is_empty() { "text/plain; charset=utf-8" } else { d.body_type });
        }
        BodyKind::File => {
            let path = interpolate(d, b, d.body_text, Encode::Raw)?;
            if detail::path_kind(&path) != 1 {
                return Err((Failure::FileWrite, format!("the body file is not there: {path}")));
            }
            let ct = if d.body_type.is_empty() { content_type_for_path(&path) } else { d.body_type.to_string() };
            out.upload_from = path;
            out.headers.set("Content-Type", &ct);
        }
    }
    if d.result == ResultKind::File {
        let dir = interpolate(d, b, d.file_dir, Encode::File)?;
        let name = interpolate(d, b, d.file_name, Encode::File)?;
        if name.is_empty() {
            return Err((Failure::FileWrite, "the file result's name came out empty".to_string()));
        }
        if !dir.is_empty() && !make_directories(&dir) {
            return Err((Failure::FileWrite, format!("cannot make the directory {dir}")));
        }
        out.download_to = if dir.is_empty() { name } else { format!("{dir}/{name}") };
    }
    out.connect_timeout_ms = d.connect_timeout_ms;
    out.read_timeout_ms = d.read_timeout_ms;
    out.first_byte_timeout_ms = d.first_byte_timeout_ms;
    out.stall_timeout_ms = d.stall_timeout_ms;
    if d.first_byte_timeout_ms > 0 || d.stall_timeout_ms > 0 {
        crate::watchdog::enable();
    }
    out.retry.attempts = d.retry_attempts;
    out.follow_redirects = d.follow_redirects;
    out.max_redirects = d.max_redirects;
    out.use_cookies = d.use_cookies;
    if !d.proxy.is_empty() {
        out.proxy = d.proxy.to_string();
    }
    if !d.agent.is_empty() && !out.headers.has("User-Agent") {
        out.headers.set("User-Agent", d.agent);
    }
    out.tls.pins.extend(d.tls_pins.iter().map(|p| p.to_string()));
    if !d.tls_ca_pem.is_empty() {
        out.tls.ca_pem = d.tls_ca_pem.to_string();
    }
    out.tls.allow_cleartext = d.tls_cleartext;
    Ok(out)
}

/// The facts of a finished Response.
pub fn fill(o: &mut Outcome, r: &Response, d: &RequestDesc) {
    o.status = r.status;
    o.url = r.url.clone();
    o.headers = r.headers.clone();
    o.body = r.body.clone();
    o.attempts = r.attempts;
    o.sent = r.uploaded;
    o.received = if r.downloaded != 0 { r.downloaded } else { r.body.len() as i64 };
    o.total_ms = (r.elapsed_ms + 0.5) as i64;
    o.receiving_ms = (r.receiving_ms + 0.5) as i64;
    if r.error != Error::None {
        o.success = false;
        o.failure = failure_of(r.error);
        o.message = r.message.clone();
    } else if !(200..300).contains(&r.status) {
        o.success = false;
        o.failure = Failure::HttpStatus;
        o.message = if r.status_text.is_empty() { "the server did not accept it".to_string() } else { r.status_text.clone() };
    } else {
        o.success = true;
        o.failure = Failure::None;
    }
    if logging() {
        log_line(&format!("req {} <- {}", d.name, o.summary()));
    }
}

pub mod helpers {
    //! What generated code calls (DIL's req::detail).
    use super::*;

    pub fn text_of_int(v: i64) -> String {
        v.to_string()
    }

    pub fn text_of_real(v: f64) -> String {
        real_text(v)
    }

    pub fn text_of_bool(v: bool) -> String {
        if v { "true" } else { "false" }.to_string()
    }

    /// The payload of a plain result; the body moved out when the block says `discard body`.
    pub fn take_body(o: &mut Outcome, discard: bool) -> Vec<u8> {
        if discard { std::mem::take(&mut o.body) } else { o.body.clone() }
    }

    /// What a `result file` left behind.
    #[derive(Clone, Debug, Default)]
    pub struct Fetched {
        pub path: String,
        pub filename: String,
        pub why: Failure,
        pub message: String,
    }

    pub fn take_file(res: &Response) -> Fetched {
        let path = res.saved_to.clone();
        let filename = path.rfind(['/', '\\']).map_or(path.clone(), |s| path[s + 1..].to_string());
        let mut f = Fetched { path, filename, ..Fetched::default() };
        if res.ok() && f.path.is_empty() {
            f.why = Failure::FileWrite;
            f.message = if res.message.is_empty() { "nothing was written".to_string() } else { res.message.clone() };
        } else if res.error == Error::Io && res.message.starts_with("cannot write ") {
            f.why = Failure::FileWrite;
            f.message = res.message.clone();
        }
        f
    }

    pub fn apply_file(o: &mut Outcome, f: &Fetched) {
        if f.why == Failure::None {
            return;
        }
        o.success = false;
        o.failure = f.why;
        o.message = f.message.clone();
    }
}

/// A request that never went out, delivered as every other completion is: on the next
/// frame, exactly once, with a Handle that names nothing.
fn fail_later(cx: &mut Cx, o: Outcome, on_done: impl FnOnce(&mut Cx, Outcome) + 'static) -> Handle {
    cx.posted().post_local(move |cx| on_done(cx, o));
    Handle::default()
}

/// Async, on the pool; the handler runs on the frame thread exactly once.
pub fn send(cx: &mut Cx, d: &'static RequestDesc, b: &Bag, on_done: impl FnOnce(&mut Cx, Outcome) + 'static, on_worker: Option<Transform>, on_progress: Option<ProgressHandler>) -> Handle {
    set_platform_dirs(cx);
    let mut r = match build(d, b) {
        Ok(r) => r,
        Err((why, message)) => {
            let o = Outcome { success: false, failure: why, message, ..Outcome::new() };
            if logging() {
                log_line(&format!("req {} -- {}", d.name, o.summary()));
            }
            return fail_later(cx, o, on_done);
        }
    };
    if logging() {
        log_line(&format!("req {} -> {} {}", d.name, r.method.name(), r.url));
    }
    r.on_worker = on_worker;
    r.on_progress = on_progress;
    crate::send(cx, r, move |cx, res| {
        let mut o = Outcome::new();
        fill(&mut o, res, d);
        on_done(cx, o);
    })
}

/// Blocking, on the calling thread.
pub fn send_blocking(d: &'static RequestDesc, b: &Bag, on_worker: Option<Transform>) -> Outcome {
    let mut o = Outcome::new();
    let mut r = match build(d, b) {
        Ok(r) => r,
        Err((why, message)) => {
            o.failure = why;
            o.message = message;
            return o;
        }
    };
    r.on_worker = on_worker;
    let res = crate::send_blocking(&r, Default::default());
    fill(&mut o, &res, d);
    o
}

//-----------------------------------------------------------------------------
// The registry
//-----------------------------------------------------------------------------

static REGISTRY: Mutex<Vec<&'static RequestDesc>> = Mutex::new(Vec::new());

/// The generated code registers its file's blocks at start-up.
pub fn register_requests(descs: &[&'static RequestDesc]) {
    let mut all = lock(&REGISTRY);
    for d in descs {
        match all.iter_mut().find(|h| h.id == d.id) {
            Some(h) => *h = d,
            None => all.push(d),
        }
    }
}

pub fn find_request(id: &str) -> Option<&'static RequestDesc> {
    lock(&REGISTRY).iter().find(|d| d.id == id).copied()
}

pub fn request_count() -> usize {
    lock(&REGISTRY).len()
}

pub fn request_at(i: usize) -> Option<&'static RequestDesc> {
    lock(&REGISTRY).get(i).copied()
}

/// Prepared but not sent.
#[derive(Clone, Debug, Default)]
pub struct Prepared {
    desc: Option<&'static RequestDesc>,
    bag: Bag,
    extra: Headers,
    why: Failure,
    msg: String,
}

impl Prepared {
    pub fn new(d: Option<&'static RequestDesc>) -> Prepared {
        match d {
            Some(d) => Prepared { desc: Some(d), bag: Bag::new(d), ..Prepared::default() },
            None => Prepared { why: Failure::NotSendable, msg: "no request is registered under that id".to_string(), ..Prepared::default() },
        }
    }

    pub fn valid(&self) -> bool {
        self.desc.is_some()
    }

    pub fn set_header(&mut self, name: &str, value: &str) -> &mut Prepared {
        if self.desc.is_none() {
            return self;
        }
        if !header_safe(name) || !header_safe(value) {
            if self.why == Failure::None {
                self.why = Failure::BadField;
                self.msg = "a header holds a CR or LF, which cannot go on a header line".to_string();
            }
            return self;
        }
        if self.bag.index_of(name).is_none() {
            self.extra.set(name, value);
            return self;
        }
        if let Err((w, m)) = self.bag.put_text(name, value, true) {
            if self.why == Failure::None {
                self.why = w;
                self.msg = m;
            }
        }
        self
    }

    pub fn set_param(&mut self, name: &str, value: &str) -> &mut Prepared {
        if self.desc.is_none() {
            return self;
        }
        if let Err((w, m)) = self.bag.put_text(name, value, false) {
            if self.why == Failure::None {
                self.why = w;
                self.msg = m;
            }
        }
        self
    }

    pub fn failure(&self) -> Failure {
        self.why
    }

    pub fn message(&self) -> &str {
        &self.msg
    }

    pub fn desc(&self) -> Option<&'static RequestDesc> {
        self.desc
    }

    pub fn bag(&self) -> &Bag {
        &self.bag
    }

    fn ready(&self) -> Result<Request, Outcome> {
        let bad = |failure, message: String| Outcome { success: false, failure, message, ..Outcome::new() };
        let Some(d) = self.desc else { return Err(bad(Failure::NotSendable, if self.msg.is_empty() { "no request is registered under that id".to_string() } else { self.msg.clone() })) };
        if self.why != Failure::None {
            return Err(bad(self.why, self.msg.clone()));
        }
        let mut r = build(d, &self.bag).map_err(|(w, m)| bad(w, m))?;
        for e in &self.extra {
            r.headers.set(&e.name, &e.value);
        }
        Ok(r)
    }
}

pub fn prepare_request(id: &str) -> Prepared {
    Prepared::new(find_request(id))
}

/// Sends a Prepared.
pub fn make_prepared(cx: &mut Cx, p: &Prepared, on_done: impl FnOnce(&mut Cx, &ReqResult) + 'static) -> Handle {
    match p.ready() {
        Err(o) => fail_later(cx, o, move |cx, o| on_done(cx, &o)),
        Ok(r) => {
            let d = p.desc.expect("ready has a desc");
            crate::send(cx, r, move |cx, res| {
                let mut out = Outcome::new();
                fill(&mut out, res, d);
                on_done(cx, &out);
            })
        }
    }
}

/// By its id, with two maps of strings: adds to or overrides what the declaration said.
pub fn make_request(cx: &mut Cx, id: &str, headers: &Fields, params: &Fields, on_done: impl FnOnce(&mut Cx, &ReqResult) + 'static) -> Handle {
    let mut p = prepare_request(id);
    for (n, v) in headers {
        p.set_header(n, v);
    }
    for (n, v) in params {
        p.set_param(n, v);
    }
    make_prepared(cx, &p, on_done)
}

pub fn make_prepared_blocking(p: &Prepared) -> ReqResult {
    match p.ready() {
        Err(o) => o,
        Ok(r) => {
            let res = crate::send_blocking(&r, Default::default());
            let mut out = Outcome::new();
            fill(&mut out, &res, p.desc.expect("ready has a desc"));
            out
        }
    }
}

pub fn make_request_blocking(id: &str, headers: &Fields, params: &Fields) -> ReqResult {
    let mut p = prepare_request(id);
    for (n, v) in headers {
        p.set_header(n, v);
    }
    for (n, v) in params {
        p.set_param(n, v);
    }
    make_prepared_blocking(&p)
}

//-----------------------------------------------------------------------------
// Mapping JSON (dil_net_req_json.cpp)
//-----------------------------------------------------------------------------

pub mod map {
    use super::*;
    use rdil_json::Value;

    /// The first failure worth reporting.
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Ctx {
        pub why: Failure,
        pub message: String,
    }

    impl Ctx {
        pub fn ok(&self) -> bool {
            self.why == Failure::None
        }

        pub fn fail(&mut self, f: Failure, m: String) {
            if self.why == Failure::None {
                self.why = f;
                self.message = m;
            }
        }
    }

    /// What a mapping fills on the worker: the value and what went wrong.
    #[derive(Clone, Debug, Default)]
    pub struct Mapped<T> {
        pub value: T,
        pub ctx: Ctx,
    }

    pub fn missing(ctx: &mut Ctx, where_: &str) {
        ctx.fail(Failure::MissingMember, format!("{where_} is not in the answer, and has no default"));
    }

    pub fn absent(ctx: &mut Ctx, where_: &str) {
        ctx.fail(Failure::MissingMember, format!("{where_} is not in the answer"));
    }

    pub fn apply(o: &mut Outcome, ctx: &Ctx) {
        if ctx.ok() {
            return;
        }
        o.success = false;
        o.failure = ctx.why;
        o.message = ctx.message.clone();
    }

    pub fn parse(body: &[u8], ctx: &mut Ctx) -> Value {
        match rdil_json::parse_with(body, rdil_json::Options::default()) {
            Ok(v) => v,
            Err(e) => {
                ctx.fail(Failure::BadJson, e.summary());
                Value::Null
            }
        }
    }

    fn unescape(s: &str) -> String {
        s.replace("~1", "/").replace("~0", "~")
    }

    /// The value at a JSON pointer; None when it is not there (or null).
    pub fn at<'v>(root: &'v Value, pointer: &str) -> Option<&'v Value> {
        let mut node = root;
        if !pointer.is_empty() {
            for step in pointer.split('/').skip(1) {
                let step = unescape(step);
                if node.is_array() {
                    if step.is_empty() || !step.bytes().all(|c| c.is_ascii_digit()) {
                        return None;
                    }
                    let i: usize = step.parse().ok()?;
                    if i >= node.size() {
                        return None;
                    }
                    node = node.at(i);
                    continue;
                }
                if !node.is_object() || !node.has(&step) {
                    return None;
                }
                node = node.get(&step);
            }
        }
        (!node.is_null()).then_some(node)
    }

    fn wrong(ctx: &mut Ctx, where_: &str, want: &str, v: &Value) {
        ctx.fail(Failure::BadMember, format!("{where_} is declared {want}, and the answer has {}", v.type_name()));
    }

    pub fn as_string(v: &Value, where_: &str, ctx: &mut Ctx) -> Option<String> {
        match v {
            Value::String(s) => Some(s.clone()),
            Value::Int(_) | Value::Double(_) => Some(v.dump()),
            Value::Bool(b) => Some(if *b { "true" } else { "false" }.to_string()),
            _ => {
                wrong(ctx, where_, "string", v);
                None
            }
        }
    }

    pub fn as_int(v: &Value, where_: &str, ctx: &mut Ctx) -> Option<i64> {
        match v {
            Value::Int(_) | Value::Double(_) => Some(v.to_int(0)),
            Value::Bool(b) => Some(i64::from(*b)),
            Value::String(s) => {
                if !s.is_empty() && !s.starts_with(|c: char| c.is_ascii_whitespace()) {
                    if let Ok(i) = s.parse::<i64>() {
                        return Some(i);
                    }
                }
                ctx.fail(Failure::BadMember, format!("{where_} is declared int, and the answer has \"{s}\""));
                None
            }
            _ => {
                wrong(ctx, where_, "int", v);
                None
            }
        }
    }

    pub fn as_real(v: &Value, where_: &str, ctx: &mut Ctx) -> Option<f64> {
        match v {
            Value::Int(_) | Value::Double(_) => Some(v.to_double(0.0)),
            Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            Value::String(s) => {
                if !s.is_empty() && !s.starts_with(|c: char| c.is_ascii_whitespace()) {
                    if let Some(d) = rdil_sys::parse_f64(s) {
                        return Some(d);
                    }
                }
                ctx.fail(Failure::BadMember, format!("{where_} is declared real, and the answer has \"{s}\""));
                None
            }
            _ => {
                wrong(ctx, where_, "real", v);
                None
            }
        }
    }

    pub fn as_bool(v: &Value, where_: &str, ctx: &mut Ctx) -> Option<bool> {
        match v {
            Value::Bool(b) => Some(*b),
            Value::Int(_) | Value::Double(_) => Some(v.to_double(0.0) != 0.0),
            Value::String(s) => match s.as_str() {
                "true" | "1" => Some(true),
                "false" | "0" => Some(false),
                _ => {
                    ctx.fail(Failure::BadMember, format!("{where_} is declared bool, and the answer has \"{s}\""));
                    None
                }
            },
            _ => {
                wrong(ctx, where_, "bool", v);
                None
            }
        }
    }

    pub fn as_string_list(v: &Value, where_: &str, ctx: &mut Ctx) -> Option<Vec<String>> {
        if !v.is_array() {
            wrong(ctx, where_, "list<string>", v);
            return None;
        }
        let mut out = Vec::with_capacity(v.size());
        for e in v.elements() {
            out.push(as_string(e, where_, ctx)?);
        }
        Some(out)
    }

    pub fn expect_array(v: &Value, where_: &str, ctx: &mut Ctx) -> bool {
        if v.is_array() {
            return true;
        }
        wrong(ctx, where_, "a list", v);
        false
    }

    pub fn expect_object(v: &Value, where_: &str, ctx: &mut Ctx) -> bool {
        if v.is_object() {
            return true;
        }
        wrong(ctx, where_, "an object", v);
        false
    }
}

//-----------------------------------------------------------------------------
// Rows into a model, keyed (dil_net_req_model.h)
//-----------------------------------------------------------------------------

// The model a result fills (`into model`): shared with .qry's, in rdil-ui.
pub use rdil_ui::merge::{merge_model, merge_model_eq, MergeTarget, ReqModel};

//-----------------------------------------------------------------------------
// The element behind DIL's `Request` (dil_request.h's RequestNode)
//-----------------------------------------------------------------------------

/// What a screen reads while a declared request is in flight. The typed request and its
/// Result live in the generated screen beside this; only the plain facts a binding can
/// follow are here. A completion carries the number `begin()` gave it: one that comes back
/// after a cancel() or a second send() finds another and is dropped.
#[derive(Default)]
pub struct Node {
    token: u32,
    pub handle: Handle,
    busy: bool,
    success: bool,
    status: i32,
    failure: i32,
    message: String,
    url: String,
    sent: i64,
    received: i64,
    attempt: i32,
    progress: f32,
    /// what the progress handler last saw, on the frame thread
    live: std::sync::Arc<Mutex<Option<crate::Progress>>>,
}

impl Node {
    /// Cancels whatever is in flight, clears the outcome and returns the number this send
    /// is known by.
    pub fn begin(&mut self) -> u32 {
        self.handle.cancel();
        self.handle = Handle::default();
        self.busy = true;
        self.progress = -1.0; // nothing counted yet: an indeterminate bar
        (self.sent, self.received, self.attempt) = (0, 0, 1);
        (self.success, self.status, self.failure) = (false, 0, 0);
        self.message.clear();
        self.url.clear();
        *lock(&self.live) = None;
        self.token = self.token.wrapping_add(1);
        self.token
    }

    pub fn current(&self, g: u32) -> bool {
        self.token == g
    }

    /// The progress handler a send hands rdil-net: it notes the latest step for the
    /// polled reads (and its post wakes a frame).
    pub fn progress_handler(&self) -> ProgressHandler {
        let live = self.live.clone();
        crate::progress_handler(move |_, p| *lock(&live) = Some(*p))
    }

    /// The answer landed.
    pub fn settle(&mut self, o: &Outcome) {
        self.note();
        self.busy = false;
        self.success = o.success;
        self.status = o.status;
        self.failure = o.failure as i32;
        self.message = o.message.clone();
        self.url = o.url.clone();
        (self.sent, self.received, self.attempt) = (o.sent, o.received, o.attempts);
        if o.success {
            self.progress = 1.0;
        }
    }

    /// Idempotent. Nothing is reported for what it stops.
    pub fn cancel(&mut self) {
        self.handle.cancel();
        self.handle = Handle::default();
        self.token = self.token.wrapping_add(1);
        self.busy = false;
    }

    /// The handler's last step, taken into the polled facts.
    fn note(&mut self) {
        if let Some(p) = lock(&self.live).take() {
            self.progress = p.fraction();
            (self.sent, self.received, self.attempt) = (p.sent, p.received, p.attempt);
        }
    }

    fn live(&self) -> Option<crate::Progress> {
        if self.busy { *lock(&self.live) } else { None }
    }

    pub fn busy(&self) -> bool {
        self.busy
    }
    pub fn progress(&self) -> f32 {
        self.live().map_or(self.progress, |p| p.fraction())
    }
    pub fn sent(&self) -> f32 {
        self.live().map_or(self.sent, |p| p.sent) as f32
    }
    pub fn received(&self) -> f32 {
        self.live().map_or(self.received, |p| p.received) as f32
    }
    pub fn attempt(&self) -> i32 {
        self.live().map_or(self.attempt, |p| p.attempt)
    }
    pub fn success(&self) -> bool {
        self.success
    }
    pub fn status(&self) -> i32 {
        self.status
    }
    pub fn failure(&self) -> i32 {
        self.failure
    }
    pub fn message(&self) -> &String {
        &self.message
    }
    pub fn url(&self) -> &String {
        &self.url
    }
}

impl Drop for Node {
    fn drop(&mut self) {
        self.handle.cancel();
    }
}
