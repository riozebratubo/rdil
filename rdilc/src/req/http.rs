//! The same file, as something a person can run (dil_req_emit.cpp's req_emit_http).
//!
//! Two more files beside the generated code, compiled into nothing: a .http an editor
//! executes a block of at a time, and a shell script of curl lines. What they are for is the
//! moment a request does not do what the .req says it should -- being able to fire exactly
//! what the app fires, by hand, from the same declaration, without writing it out again.
//!
//! A declared value is printed as the block wrote it; a field the caller has to set is left
//! as the {Name} the .req itself spells it with, which reads as a placeholder in both
//! formats. A credential is <redacted> unless rdilc was given --dump-secrets, because these
//! files sit in the build directory and travel more easily than a .req does.

use super::ast::*;
use std::fmt::Write;

#[derive(Clone, Debug, Default)]
pub struct ReqHttpOptions {
    /// "api.req", for the header comment
    pub source_name: String,
    /// --dump-secrets: print auth values as they are
    pub secrets: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ReqHttpOutput {
    /// `<stem>`.req.http
    pub http: String,
    /// `<stem>`.req.curl.sh
    pub curl: String,
}

const REDACTED: &str = "<redacted>";
const BOUNDARY: &str = "DilReqBoundary";

/// The scheme a url begins with, when it is one's shape ("https", "mailto").
fn scheme_of(url: &str) -> Option<&str> {
    let (s, _) = url.split_once(':')?;
    (s.starts_with(|c: char| c.is_ascii_alphabetic()) && s.bytes().all(|c| c.is_ascii_alphanumeric() || b"+-.".contains(&c))).then_some(s)
}

/// "https://x/y" and not "people/{Number}": whether a url stands on its own.
fn absolute_url(url: &str) -> bool {
    url.split_once("://").is_some_and(|(s, _)| !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphanumeric() || b"+-.".contains(&c)))
}

/// A JSON string literal.
fn json_quoted(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < ' ' => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// What is not printed without --dump-secrets. Deliberately a little eager: a header called
/// "X-Api-Key" and one called "Session-Token" are both worth keeping out of a file that lands
/// in a build directory.
fn looks_secret(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    ["token", "secret", "password", "passwd", "apikey", "key", "auth", "credential", "session", "cookie", "signature"].iter().any(|w| n.contains(w))
}

/// A value as a .http or a curl line shows it.
fn shown(name: &str, value: &str, secrets: bool) -> String {
    if secrets || value.is_empty() || !looks_secret(name) { value.to_string() } else { REDACTED.to_string() }
}

/// A url as either shows it: the user and password written into it, and a query value whose
/// name looks secret, redacted. A {Name} the caller fills stays.
fn shown_url(url: &str, secrets: bool) -> String {
    if secrets {
        return url.to_string();
    }
    let mut out = url.to_string();
    if let Some(at) = out.find("://").map(|i| i + 3) {
        let end = out[at..].find(['/', '?', '#']).map_or(out.len(), |i| at + i);
        if let Some(info) = out[at..end].rfind('@').filter(|&i| i > 0 && !out[at..at + i].contains('{')) {
            out.replace_range(at..at + info, REDACTED);
        }
    }
    let Some(q) = out.find('?') else { return out };
    let end = out[q..].find('#').map_or(out.len(), |i| q + i);
    let pairs: Vec<String> = out[q + 1..end]
        .split('&')
        .map(|pair| match pair.split_once('=') {
            Some((n, v)) if !v.starts_with('{') => format!("{n}={}", shown(n, v, false)),
            _ => pair.to_string(),
        })
        .collect();
    format!("{}?{}{}", &out[..q], pairs.join("&"), &out[end..])
}

/// 'a b' for a shell, with the one escape a single-quoted string needs.
fn shell_quoted(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// base + url, the way the device joins them: the rules of rdil-net's `Url::resolve`, stated
/// again because rdilc links none of it; the two must agree. An absolute url stands on its
/// own; "//host/x" keeps only the scheme; "/x" replaces the base's whole path; anything else
/// replaces the LAST segment of the base's path; "." and ".." flatten.
fn joined_url(b: &ReqBlock) -> String {
    let url = if b.url.set { b.url.v.as_str() } else { "" };
    if !b.base.set || url.is_empty() || absolute_url(url) {
        return url.to_string();
    }
    let base = b.base.v.as_str();
    // The base's origin and path. A base that is not an absolute URL -- a {Hole} the caller
    // fills -- has no path to resolve against, so it joins with one slash, which is all that
    // can be said.
    let Some(scheme_at) = base.find("://") else {
        let base = base.trim_end_matches('/');
        return if url.starts_with('/') { format!("{base}{url}") } else { format!("{base}/{url}") };
    };
    let stop = base[scheme_at + 3..].find(['/', '?', '#']).map_or(base.len(), |i| scheme_at + 3 + i);
    let (origin, tail) = base.split_at(stop);
    // The base's fragment never survives a join; its query survives only a reference that is
    // a fragment alone (RFC 3986 5.2.2, as Url::resolve).
    let tail = tail.split('#').next().unwrap_or_default();
    let (base_path, base_query) = tail.split_at(tail.find('?').unwrap_or(tail.len()));
    let base_path = if base_path.is_empty() { "/" } else { base_path };
    // "mailto:x": a scheme of its own, shown as written (the device refuses it).
    if scheme_of(url).is_some() {
        return url.to_string();
    }
    let (rest, frag) = url.split_at(url.find('#').unwrap_or(url.len()));
    let (rest, query) = rest.split_at(rest.find('?').unwrap_or(rest.len()));
    // "//host/path" -- the scheme is inherited, nothing else is.
    if rest.starts_with("//") {
        return format!("{}{url}", &base[..scheme_at + 1]);
    }
    if rest.is_empty() {
        // same path, new query or fragment ("#x" keeps the base's query)
        return format!("{origin}{base_path}{}{frag}", if url.starts_with('#') { base_query } else { query });
    }
    let path = if rest.starts_with('/') {
        rest.to_string()
    } else {
        // relative to the directory the base's path is in
        format!("{}{rest}", &base_path[..base_path.rfind('/').map_or(0, |i| i + 1)])
    };
    // Flatten "." and ".." exactly as Url::resolve does, so the file shows the path the
    // server will see -- in a rooted path too.
    let mut parts: Vec<&str> = Vec::new();
    let segments: Vec<&str> = path[1..].split('/').collect();
    for (i, seg) in segments.iter().enumerate() {
        match *seg {
            ".." => {
                parts.pop();
            }
            "." => {}
            s => parts.push(s),
        }
        if i + 1 == segments.len() && matches!(*seg, "." | "..") {
            parts.push(""); // "/a/b/.." is "/a/", as Url::resolve has it
        }
    }
    format!("{origin}/{}{query}{frag}", parts.join("/"))
}

/// What a field is worth in a printed request: its default, or the {Name} that says the
/// caller supplies it. None for a field that is simply left out when it was never set
/// (`: null`).
fn field_value(f: &ReqField, secrets: bool) -> Option<String> {
    if f.has_default {
        Some(shown(&f.wire, &f.def, secrets))
    } else {
        (!f.omit).then(|| format!("{{{}}}", f.wire))
    }
}

/// Everything a field prints: one value, or a list's each.
fn field_values(f: &ReqField, secrets: bool) -> Vec<String> {
    if f.ty != ReqType::StringList {
        return field_value(f, secrets).into_iter().collect();
    }
    if f.def_list.is_empty() { vec![format!("{{{}}}", f.wire)] } else { f.def_list.iter().map(|one| shown(&f.wire, one, secrets)).collect() }
}

/// A declared value as the device puts it in a query or a form: percent-encoded (RFC 3986
/// unreserved kept), except the {Name} placeholders the printout uses for what the caller
/// supplies and the <redacted> stand-in, which stay readable.
fn pct_shown(v: &str) -> String {
    let mut out = String::new();
    let mut rest = v;
    while let Some(c) = rest.chars().next() {
        let kept = if c == '{' {
            rest.find('}').map(|i| i + 1)
        } else {
            rest.starts_with(REDACTED).then_some(REDACTED.len())
        };
        let n = kept.unwrap_or(c.len_utf8());
        let (one, after) = rest.split_at(n);
        rest = after;
        if kept.is_some() || c.is_ascii_alphanumeric() || "-._~".contains(c) {
            out.push_str(one);
        } else {
            for b in crate::loader::source_bytes(one) {
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
    out
}

/// The query string a block's `param get` fields come to, without the '?'.
fn query_of(b: &ReqBlock, secrets: bool) -> String {
    let pairs = b.fields.iter().filter(|f| f.place == ReqPlace::Query).flat_map(|f| field_values(f, secrets).into_iter().map(move |v| format!("{}={}", pct_shown(&f.wire), pct_shown(&v))));
    pairs.collect::<Vec<_>>().join("&")
}

struct Printed<'a> {
    /// a field's wire name
    name: &'a str,
    value: String,
    f: Option<&'a ReqField>,
}

impl Printed<'_> {
    fn is(&self, ty: ReqType) -> bool {
        self.f.is_some_and(|f| f.ty == ty)
    }

    /// A File field's `type "image/png"`, when it says one.
    fn ctype(&self) -> Option<&str> {
        self.f.map(|f| f.ctype.as_str()).filter(|c| !c.is_empty())
    }
}

fn printed(b: &ReqBlock, place: ReqPlace, secrets: bool) -> impl Iterator<Item = Printed<'_>> {
    b.fields.iter().filter(move |f| f.place == place).flat_map(move |f| field_values(f, secrets).into_iter().map(move |value| Printed { name: &f.wire, value, f: Some(f) }))
}

fn auth_of(s: &ReqSettings) -> Option<ReqAuth> {
    use ReqAuth::*;
    s.auth.set.then(|| [None, Basic, Bearer, Digest, Any].into_iter().find(|a| *a as i32 == s.auth.v).unwrap_or(None))
}

/// "user:password", as curl's -u has it.
fn user_of(s: &ReqSettings, secrets: bool) -> String {
    if secrets { format!("{}:{}", s.auth_a.v, s.auth_b.v) } else { format!("{REDACTED}:{REDACTED}") }
}

/// The headers a block sends, auth first, exactly as build() orders them.
fn headers_of(b: &ReqBlock, secrets: bool, with_auth: bool) -> Vec<Printed<'_>> {
    let s = &b.settings;
    let or_redacted = |v: &str| if secrets { v.to_string() } else { REDACTED.to_string() };
    let plain = |name, value| Printed { name, value, f: None };
    let mut out = Vec::new();
    match auth_of(s).filter(|_| with_auth) {
        Some(ReqAuth::Bearer) => out.push(plain("Authorization", format!("Bearer {}", or_redacted(&s.auth_a.v)))),
        // "Basic <user> <password>", which is the form a REST client turns into the header
        // itself. Digest and Any have no header to print -- they answer the server's
        // challenge -- so http_block() writes a comment for them instead.
        Some(ReqAuth::Basic) => out.push(plain("Authorization", format!("Basic {} {}", or_redacted(&s.auth_a.v), or_redacted(&s.auth_b.v)))),
        _ => {}
    }
    out.extend(printed(b, ReqPlace::Header, secrets));
    if s.agent.set && !s.agent.v.is_empty() {
        out.push(plain("User-Agent", s.agent.v.clone()));
    }
    out
}

fn verb_of(b: &ReqBlock) -> i32 {
    if b.verb.set { b.verb.v } else { method::GET }
}

/// What a verb that carries one sends as its body; None for the others.
fn body_of(b: &ReqBlock) -> Option<ReqBody> {
    matches!(verb_of(b), method::POST | method::PUT | method::PATCH).then(|| if b.body.set { ReqBody::from_i32(b.body.v) } else { ReqBody::Form })
}

/// The JSON a `body json` sends, from the declared values.
fn json_body(post: &[Printed]) -> String {
    let members = post.chunk_by(|a, b| a.is(ReqType::StringList) && b.is(ReqType::StringList) && a.name == b.name).map(|run| {
        let p = &run[0];
        let value = if p.is(ReqType::StringList) {
            format!("[{}]", run.iter().map(|p| json_quoted(&p.value)).collect::<Vec<_>>().join(", "))
        } else if p.f.is_some_and(|f| matches!(f.ty, ReqType::Int | ReqType::Real | ReqType::Bool) && f.has_default) {
            p.value.clone()
        } else {
            json_quoted(&p.value)
        };
        format!("{}: {value}", json_quoted(p.name))
    });
    format!("{{{}}}", members.collect::<Vec<_>>().join(", "))
}

fn declared<'a>(o: &'a ReqOpt<String>, or: &'a str) -> &'a str {
    if o.set { &o.v } else { or }
}

// ---- the .http file ----

fn http_block(o: &mut String, b: &ReqBlock, secrets: bool) -> std::fmt::Result {
    writeln!(o, "\n### {}   -- id {}", b.name, b.id)?;
    if !b.url.set {
        return write!(o, "# {} declares no url: it is a block other blocks reuse,\n# and there is nothing to send.\n", b.name);
    }
    let s = &b.settings;
    if let Some(a @ (ReqAuth::Digest | ReqAuth::Any)) = auth_of(s) {
        let (what, flag) = if a == ReqAuth::Digest { ("digest", "--digest") } else { ("digest or basic", "--anyauth") };
        writeln!(o, "# {what} auth answers the server's challenge, so there is no header to write here: curl {flag} -u '{}' (see the .req.curl.sh)", user_of(s, secrets))?;
    }
    let query = query_of(b, secrets);
    let ask = if query.is_empty() { "" } else { "?" };
    writeln!(o, "{} {}{ask}{query}", req_method_name(verb_of(b)), shown_url(&joined_url(b), secrets))?;
    for h in headers_of(b, secrets, true) {
        writeln!(o, "{}: {}", h.name, h.value)?;
    }
    let to_file = b.result == ReqResult::File;
    let Some(body) = body_of(b) else {
        return if to_file { writeln!(o, "# the answer goes to {}/{}", b.res.file_dir, b.res.file_name) } else { Ok(()) };
    };
    let post: Vec<Printed> = printed(b, ReqPlace::Post, secrets).collect();
    // (an empty `type ""` is none, but for a raw body)
    let ctype = |or: &'static str| Some(declared(&b.body_type, "")).filter(|t| !t.is_empty()).unwrap_or(or).to_string();
    match body {
        ReqBody::Form => {
            let form = post.iter().map(|p| format!("{}={}", pct_shown(p.name), pct_shown(&p.value))).collect::<Vec<_>>().join("&");
            writeln!(o, "Content-Type: {}\n\n{form}", ctype("application/x-www-form-urlencoded"))?;
        }
        ReqBody::Json => writeln!(o, "Content-Type: {}\n\n{}", ctype("application/json"), json_body(&post))?,
        ReqBody::Multipart => {
            writeln!(o, "Content-Type: {}; boundary={BOUNDARY}\n", ctype("multipart/form-data"))?;
            for p in &post {
                writeln!(o, "--{BOUNDARY}")?;
                if p.is(ReqType::File) {
                    writeln!(o, "Content-Disposition: form-data; name=\"{0}\"; filename=\"{0}\"", p.name)?;
                    if let Some(t) = p.ctype() {
                        writeln!(o, "Content-Type: {t}")?;
                    }
                    writeln!(o, "\n< {}", p.value)?;
                } else {
                    writeln!(o, "Content-Disposition: form-data; name=\"{}\"\n\n{}", p.name, p.value)?;
                }
            }
            writeln!(o, "--{BOUNDARY}--")?;
        }
        ReqBody::Raw => writeln!(o, "Content-Type: {}\n\n{}", declared(&b.body_type, "text/plain; charset=utf-8"), declared(&b.body_text, ""))?,
        ReqBody::File => {
            if b.body_type.set {
                writeln!(o, "Content-Type: {}", b.body_type.v)?;
            }
            writeln!(o, "\n< {}", declared(&b.body_text, ""))?;
        }
    }
    if to_file {
        writeln!(o, "\n# the answer goes to {}/{}", b.res.file_dir, b.res.file_name)?;
    }
    Ok(())
}

// ---- the curl file ----

fn curl_block(o: &mut String, b: &ReqBlock, secrets: bool) -> std::fmt::Result {
    writeln!(o, "\n# {} -- id {}", b.name, b.id)?;
    if !b.url.set {
        return writeln!(o, "# (no url: a block other blocks reuse)");
    }
    let query = query_of(b, secrets);
    let mut url = shown_url(&joined_url(b), secrets);
    if !query.is_empty() {
        url = format!("{url}?{query}");
    }
    let mut args = vec![format!("-X {}", req_method_name(verb_of(b))), shell_quoted(&url)];
    let header = |name: &str, value: &str| format!("-H {}", shell_quoted(&format!("{name}: {value}")));
    // curl does basic auth itself with -u, so the header is left out of the list when that is
    // what the block declared.
    let s = &b.settings;
    let auth = auth_of(s).filter(|a| !matches!(a, ReqAuth::None | ReqAuth::Bearer));
    args.extend(headers_of(b, secrets, auth.is_none()).iter().map(|h| header(h.name, &h.value)));
    if s.connect_ms.set && s.connect_ms.v > 0 {
        args.push(format!("--connect-timeout {}", (s.connect_ms.v as i64 + 999) / 1000));
    }
    if s.retry.set && s.retry.v > 0 {
        args.push(format!("--retry {}", s.retry.v));
    }
    args.push(if s.redirects.set && s.redirects.v == 0 { "--max-redirs 0" } else { "-L" }.to_string());
    if s.proxy.set && !s.proxy.v.is_empty() {
        args.push(format!("-x {}", shell_quoted(&shown_url(&s.proxy.v, secrets))));
    }
    if s.ca_from.set {
        args.push(format!("--cacert {}", shell_quoted(&s.ca_from.v)));
    }
    // curl pins public keys only, written sha256//<base64> and joined with ';'; a certificate
    // pin has no curl form, so it is a comment.
    let mut keys = Vec::new();
    for p in &s.pins {
        match p.strip_prefix("sha256/") {
            Some(key) => keys.push(format!("sha256//{key}")),
            None => writeln!(o, "# tls pin {p}: a certificate pin, which curl cannot express")?,
        }
    }
    if !keys.is_empty() {
        args.push(format!("--pinnedpubkey {}", shell_quoted(&keys.join(";"))));
    }
    match auth {
        Some(ReqAuth::Digest) => args.push("--digest".to_string()),
        Some(ReqAuth::Any) => args.push("--anyauth".to_string()),
        _ => {}
    }
    if auth.is_some() {
        args.push(format!("-u {}", shell_quoted(&user_of(s, secrets))));
    }
    if let Some(body) = body_of(b) {
        let post: Vec<Printed> = printed(b, ReqPlace::Post, secrets).collect();
        let ctype = |or: &str| (b.body_type.set || !or.is_empty()).then(|| header("Content-Type", declared(&b.body_type, or)));
        match body {
            ReqBody::Form => {
                args.extend(ctype(""));
                args.extend(post.iter().map(|p| format!("--data-urlencode {}", shell_quoted(&format!("{}={}", p.name, p.value)))));
            }
            ReqBody::Json => {
                args.extend(ctype("application/json"));
                args.push(format!("--data {}", shell_quoted(&json_body(&post))));
            }
            ReqBody::Multipart => {
                args.extend(ctype("")); // curl adds its own boundary to a multipart type set with -H
                args.extend(post.iter().map(|p| {
                    let file = if p.is(ReqType::File) { "@" } else { "" };
                    let kind = p.ctype().filter(|_| !file.is_empty()).map(|t| format!(";type={t}")).unwrap_or_default();
                    format!("-F {}", shell_quoted(&format!("{}={file}{}{kind}", p.name, p.value)))
                }));
            }
            ReqBody::Raw => {
                args.extend(ctype("text/plain; charset=utf-8"));
                args.push(format!("--data {}", shell_quoted(declared(&b.body_text, ""))));
            }
            ReqBody::File => {
                args.extend(ctype(""));
                args.push(format!("--data-binary {}", shell_quoted(&format!("@{}", declared(&b.body_text, "")))));
            }
        }
    }
    if b.result == ReqResult::File {
        args.push(format!("-o {}", shell_quoted(&format!("{}/{}", b.res.file_dir, b.res.file_name))));
    }
    writeln!(o, "curl -sS \\\n     {}", args.join(" \\\n     "))
}

pub fn req_emit_http(f: &ReqFile, opt: &ReqHttpOptions) -> ReqHttpOutput {
    let note = if opt.secrets { "# Values are printed as the .req declares them, --dump-secrets and all.\n" } else { "# A credential prints as <redacted>; rdilc --dump-secrets prints it.\n" };
    let mut out = ReqHttpOutput {
        http: format!(
            "# Generated by rdilc from {} -- do not edit.\n#\n\
             # One request per block, in the format the VS Code REST client and the\n\
             # JetBrains HTTP client run: put the cursor in a block and send it. A {{Name}}\n\
             # is a field the caller sets and the .req declares no default for.\n{note}",
            opt.source_name
        ),
        curl: format!(
            "#!/bin/sh\n# Generated by rdilc from {} -- do not edit.\n#\n\
             # The same requests as one curl line each: what the app sends, by hand.\n{note}",
            opt.source_name
        ),
    };
    for b in &f.blocks {
        // (writing to a String does not fail)
        let _ = http_block(&mut out.http, b, opt.secrets);
        let _ = curl_block(&mut out.curl, b, opt.secrets);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_lose_their_secrets() {
        let no = |u| shown_url(u, false);
        assert_eq!(no("https://me:pw@x.org/a?q=1&api_key=abc&b#f"), "https://<redacted>@x.org/a?q=1&api_key=<redacted>&b#f");
        assert_eq!(no("http://me:pw@proxy:3128"), "http://<redacted>@proxy:3128");
        assert_eq!(no("https://{User}:{Pass}@x.org/?token={Token}"), "https://{User}:{Pass}@x.org/?token={Token}");
        assert_eq!(no("https://x.org/a@b?mail=c@d"), "https://x.org/a@b?mail=c@d");
        assert_eq!(shown_url("https://me:pw@x.org/?key=1", true), "https://me:pw@x.org/?key=1");
    }

    #[test]
    fn urls_join_as_the_device_joins_them() {
        let join = |base: &str, url: &str| {
            let opt = |v: &str| ReqOpt { set: true, v: v.to_string(), ..Default::default() };
            joined_url(&ReqBlock { base: opt(base), url: opt(url), ..Default::default() })
        };
        let base = "https://x.org/a/b?q#f";
        for (url, want) in [("c", "https://x.org/a/c"), ("../c/./d", "https://x.org/c/d"), ("..", "https://x.org/"), ("/c/..", "https://x.org/"), ("//y/z", "https://y/z"), ("?r", "https://x.org/a/b?r"), ("#g", "https://x.org/a/b?q#g"), ("http://z/", "http://z/"), ("mailto:me", "mailto:me")] {
            assert_eq!(join(base, url), want, "{url}");
        }
        assert_eq!(join("https://x.org", "c"), "https://x.org/c");
        assert_eq!(join("{Host}/", "c"), "{Host}/c");
    }
}
