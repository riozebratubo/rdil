//! Text positions, paths and URIs, and scanning text the way DIL's lexer does without a
//! parse (dilc's dil_lsp.cpp). LSP counts UTF-16 units on a 0-based line; dilc counts
//! bytes on a 1-based one.

use super::json::Json;
use crate::diag::Loc;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default)]
pub struct Text {
    pub s: String,
    /// the offset of each line
    pub starts: Vec<usize>,
}

impl Text {
    pub fn new(text: String) -> Text {
        let mut t = Text::default();
        t.set(text);
        t
    }

    pub fn set(&mut self, text: String) {
        self.s = text;
        self.starts = vec![0];
        for (i, b) in self.s.bytes().enumerate() {
            if b == b'\n' {
                self.starts.push(i + 1);
            }
        }
    }

    pub fn bytes(&self) -> &[u8] {
        self.s.as_bytes()
    }

    /// A client's line number made one of this text's.
    pub fn clamp_line(&self, line: i32) -> i32 {
        line.min(self.starts.len() as i32 - 1).max(0)
    }

    pub fn line_end(&self, line: usize) -> usize {
        if line + 1 < self.starts.len() {
            let mut e = self.starts[line + 1] - 1;
            if e > self.starts[line] && self.bytes()[e - 1] == b'\r' {
                e -= 1;
            }
            return e;
        }
        self.s.len()
    }

    /// LSP position -> byte offset.
    pub fn offset(&self, line: i32, utf16: i32) -> usize {
        if line < 0 {
            return 0;
        }
        if line as usize >= self.starts.len() {
            return self.s.len();
        }
        let b = self.bytes();
        let mut i = self.starts[line as usize];
        let end = self.line_end(line as usize);
        let mut u = 0;
        while i < end && u < utf16 {
            let len = utf8_len(b[i]);
            u += if len == 4 { 2 } else { 1 };
            i += len;
        }
        i.min(end)
    }

    /// Byte offset -> LSP position (line, UTF-16 column).
    pub fn position(&self, off: usize) -> (i32, i32) {
        let off = off.min(self.s.len());
        let (mut lo, mut hi) = (0, self.starts.len());
        while hi - lo > 1 {
            let mid = (lo + hi) / 2;
            if self.starts[mid] <= off {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let b = self.bytes();
        let mut u = 0;
        let mut i = self.starts[lo];
        while i < off && i < b.len() {
            let len = utf8_len(b[i]);
            u += if len == 4 { 2 } else { 1 };
            i += len;
        }
        (lo as i32, u)
    }

    /// dilc's Loc (1-based line, 1-based byte column) -> byte offset.
    pub fn offset_of(&self, l: Loc) -> usize {
        if l.line < 1 || l.line as usize > self.starts.len() {
            return self.s.len();
        }
        let base = self.starts[l.line as usize - 1];
        (base + (l.col - 1).max(0) as usize).min(self.line_end(l.line as usize - 1))
    }

    /// The text between two byte offsets (clamped to char boundaries).
    pub fn sub(&self, from: usize, to: usize) -> &str {
        sub(&self.s, from, to)
    }
}

fn utf8_len(c: u8) -> usize {
    if c >= 0xF0 {
        4
    } else if c >= 0xE0 {
        3
    } else if c >= 0xC0 {
        2
    } else {
        1
    }
}

/// `s[from..to]`, both ends moved back onto char boundaries.
pub fn sub(s: &str, from: usize, to: usize) -> &str {
    let fix = |mut i: usize| {
        i = i.min(s.len());
        while i > 0 && !s.is_char_boundary(i) {
            i -= 1;
        }
        i
    };
    let (a, b) = (fix(from), fix(to));
    if a >= b { "" } else { &s[a..b] }
}

pub fn is_ident_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80
}

/// The end of the token that starts at `off`: a name, a quoted string, or one character.
pub fn token_end(s: &str, off: usize) -> usize {
    let s = s.as_bytes();
    if off >= s.len() {
        return off;
    }
    if is_ident_char(s[off]) {
        let mut e = off;
        while e < s.len() && is_ident_char(s[e]) {
            e += 1;
        }
        return e;
    }
    if s[off] == b'"' || s[off] == b'\'' {
        let mut e = off + 1;
        while e < s.len() && s[e] != s[off] && s[e] != b'\n' {
            if s[e] == b'\\' && e + 1 < s.len() {
                e += 1;
            }
            e += 1;
        }
        return if e < s.len() && s[e] == s[off] { e + 1 } else { e };
    }
    off + 1
}

pub fn make_range(t: &Text, from: usize, to: usize) -> Json {
    let (l1, c1) = t.position(from);
    let (l2, c2) = t.position(to);
    Json::obj()
        .set("start", Json::obj().set("line", Json::n(l1)).set("character", Json::n(c1)))
        .set("end", Json::obj().set("line", Json::n(l2)).set("character", Json::n(c2)))
}

/// Skips a string, a character literal or a comment that starts at `i`; the offset after
/// it, or `i` when none starts there.
pub fn skip_literal(s: &[u8], i: usize) -> usize {
    let n = s.len();
    if i >= n {
        return i;
    }
    let c = s[i];
    if c == b'/' && i + 1 < n && s[i + 1] == b'/' {
        let mut i = i;
        while i < n && s[i] != b'\n' {
            i += 1;
        }
        return i;
    }
    if c == b'/' && i + 1 < n && s[i + 1] == b'*' {
        let mut i = i + 2;
        while i + 1 < n && !(s[i] == b'*' && s[i + 1] == b'/') {
            i += 1;
        }
        return n.min(i + 2);
    }
    if c == b'"' || c == b'`' || c == b'\'' {
        if c == b'\'' && i + 2 < n && s[i + 1] != b'\\' && s[i + 2] == b'\'' {
            return i + 3;
        }
        if c == b'\'' && i + 3 < n && s[i + 1] == b'\\' && s[i + 3] == b'\'' {
            return i + 4;
        }
        let mut e = i + 1;
        while e < n && s[e] != c && (s[e] != b'\n' || c == b'`') {
            if s[e] == b'\\' && e + 1 < n {
                e += 1;
            }
            e += 1;
        }
        return if e < n && s[e] == c { e + 1 } else { e };
    }
    i
}

/// The offset just after the `}` matching the first `{` at or after `from`.
pub fn match_brace(s: &[u8], from: usize) -> Option<usize> {
    let mut i = from;
    while i < s.len() && s[i] != b'{' {
        let sk = skip_literal(s, i);
        i = if sk > i { sk } else { i + 1 };
    }
    let mut depth = 0;
    while i < s.len() {
        let sk = skip_literal(s, i);
        if sk > i {
            i = sk;
            continue;
        }
        if s[i] == b'{' {
            depth += 1;
        } else if s[i] == b'}' {
            depth -= 1;
            if depth == 0 {
                return Some(i + 1);
            }
        }
        i += 1;
    }
    None
}

/// The end of a one-line-ish declaration: the newline or `;` that closes it at depth 0.
pub fn statement_end(s: &[u8], from: usize) -> usize {
    let mut depth = 0;
    let mut i = from;
    while i < s.len() {
        let sk = skip_literal(s, i);
        if sk > i {
            i = sk;
            continue;
        }
        match s[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                if depth == 0 {
                    return i;
                }
                depth -= 1;
            }
            b'\n' | b';' if depth == 0 => return i,
            _ => {}
        }
        i += 1;
    }
    s.len()
}

/// Whether `off` is inside a string or a comment; the second is whether a comment.
pub fn in_string_or_comment(s: &[u8], off: usize) -> Option<bool> {
    let mut i = 0;
    while i < off && i < s.len() {
        let sk = skip_literal(s, i);
        if sk > i {
            let comment = s[i] == b'/';
            let closed = if comment {
                s[i + 1] == b'*' && sk - i >= 4 && s[sk - 1] == b'/' && s[sk - 2] == b'*'
            } else {
                sk - i >= 2 && s[sk - 1] == s[i]
            };
            if off > i && (off < sk || (off == sk && !closed)) {
                return Some(comment);
            }
            i = sk;
        } else {
            i += 1;
        }
    }
    None
}

pub fn trim(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_ascii_whitespace())
}

// ---- paths and URIs -------------------------------------------------------------------

/// The key two spellings of one path share: absolute, forward slashes, and on Windows
/// lower case.
pub fn path_key(p: &str) -> String {
    let k = crate::loader::overlay_key(Path::new(p));
    if k.is_empty() { p.to_string() } else { k }
}

fn hexval(c: u8) -> Option<u8> {
    (c as char).to_digit(16).map(|v| v as u8)
}

pub fn uri_to_path(uri: &str) -> String {
    let Some(rest) = uri.strip_prefix("file://") else { return uri.to_string() };
    let mut rest = rest.to_string();
    if rest.starts_with("localhost/") {
        rest.replace_range(0..9, "");
    } else if !rest.is_empty() && !rest.starts_with('/') {
        rest.insert_str(0, "//");
    }
    let b = rest.as_bytes();
    let mut out: Vec<u8> = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hexval(b[i + 1]), hexval(b[i + 2])) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        out.push(b[i]);
        i += 1;
    }
    let mut out = String::from_utf8_lossy(&out).into_owned();
    if cfg!(windows) && out.len() >= 3 && out.as_bytes()[0] == b'/' && out.as_bytes()[2] == b':' {
        out.remove(0);
    }
    out
}

pub fn path_to_uri(path: &str) -> String {
    let mut p = path.replace('\\', "/");
    let mut out = String::from("file://");
    if p.starts_with("//") {
        p.replace_range(0..2, "");
    } else if !p.starts_with('/') {
        out.push('/');
    }
    for &c in p.as_bytes() {
        if c.is_ascii_alphanumeric() || matches!(c, b'/' | b'-' | b'_' | b'.' | b'~' | b':') {
            out.push(c as char);
        } else {
            out.push_str(&format!("%{c:02X}"));
        }
    }
    out
}

/// A file's text, its BOM dropped; None when it cannot be read.
pub fn read_text(p: &str) -> Option<String> {
    let b = std::fs::read(p).ok()?;
    let b = if b.starts_with(b"\xEF\xBB\xBF") { &b[3..] } else { &b[..] };
    Some(String::from_utf8_lossy(b).into_owned())
}

pub fn ext_of(path: &str) -> String {
    let name = path.rfind(['/', '\\']).map_or(0, |s| s + 1);
    match path.rfind('.') {
        Some(d) if d > name => path[d..].to_ascii_lowercase(),
        _ => String::new(),
    }
}

/// A path made absolute, `.` and `..` folded, forward slashes.
pub fn normal(p: &Path) -> String {
    let abs = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let mut out = PathBuf::new();
    for c in abs.components() {
        match c {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            c => out.push(c.as_os_str()),
        }
    }
    out.to_string_lossy().replace('\\', "/")
}

/// `dir/rel`, folded (std::filesystem's lexically_normal, generic).
pub fn join_normal(dir: &str, rel: &str) -> String {
    let p = Path::new(dir).join(rel);
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            std::path::Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            std::path::Component::CurDir => {}
            c => out.push(c.as_os_str()),
        }
    }
    out.to_string_lossy().replace('\\', "/")
}

pub fn parent_of(path: &str) -> String {
    Path::new(path).parent().map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_default()
}

/// The spelling a path has on disk: each name as its directory lists it.
pub fn disk_spelling(path: &str) -> String {
    let abs = normal(Path::new(path));
    if !cfg!(windows) {
        return std::fs::canonicalize(&abs).map(|p| p.to_string_lossy().into_owned()).unwrap_or(abs);
    }
    let parts: Vec<&str> = abs.split('/').collect();
    let (mut out, mut k) = if abs.starts_with("//") && parts.len() >= 4 {
        (format!("//{}/{}", parts[2], parts[3]), 4)
    } else if !parts.is_empty() && parts[0].len() == 2 && parts[0].as_bytes()[1] == b':' {
        (parts[0].to_ascii_uppercase(), 1)
    } else {
        return abs;
    };
    let mut found = true;
    while k < parts.len() {
        if parts[k].is_empty() {
            k += 1;
            continue;
        }
        let mut next = None;
        if found
            && let Ok(rd) = std::fs::read_dir(format!("{out}/")) {
                for e in rd.flatten() {
                    let n = e.file_name().to_string_lossy().into_owned();
                    if n.eq_ignore_ascii_case(parts[k]) {
                        next = Some(n);
                        break;
                    }
                }
            }
        match next {
            Some(n) => out = format!("{out}/{n}"),
            None => {
                found = false;
                out = format!("{out}/{}", parts[k]);
            }
        }
        k += 1;
    }
    out
}
