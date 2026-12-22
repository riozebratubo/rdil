//! The language server's JSON (dilc's dil_lsp.cpp `Json`, `JsonParser`, `write_json`):
//! objects keep their members in order, a nesting past 4096 is refused, a lone surrogate
//! escape is U+FFFD, and bytes that are not UTF-8 go out as U+FFFD.

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Json {
    #[default]
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    pub fn obj() -> Json {
        Json::Obj(Vec::new())
    }
    pub fn arr() -> Json {
        Json::Arr(Vec::new())
    }
    pub fn s(v: impl Into<String>) -> Json {
        Json::Str(v.into())
    }
    pub fn n(v: impl Into<f64>) -> Json {
        Json::Num(v.into())
    }

    /// Sets a member (replacing one of that name), and hands the object back.
    pub fn set(mut self, k: &str, v: Json) -> Json {
        self.put(k, v);
        self
    }
    pub fn put(&mut self, k: &str, v: Json) {
        if let Json::Obj(o) = self {
            if let Some(kv) = o.iter_mut().find(|kv| kv.0 == k) {
                kv.1 = v;
            } else {
                o.push((k.to_string(), v));
            }
        }
    }
    pub fn push(mut self, v: Json) -> Json {
        if let Json::Arr(a) = &mut self {
            a.push(v);
        }
        self
    }
    pub fn add(&mut self, v: Json) {
        if let Json::Arr(a) = self {
            a.push(v);
        }
    }

    pub fn find(&self, k: &str) -> Option<&Json> {
        match self {
            Json::Obj(o) => o.iter().find(|kv| kv.0 == k).map(|kv| &kv.1),
            _ => None,
        }
    }
    pub fn str(&self, k: &str) -> String {
        match self.find(k) {
            Some(Json::Str(s)) => s.clone(),
            _ => String::new(),
        }
    }
    pub fn num(&self, k: &str, def: f64) -> f64 {
        match self.find(k) {
            Some(Json::Num(n)) => *n,
            _ => def,
        }
    }
    /// A number a client sends where an int goes, clamped to i32's range, NaN as `def`.
    pub fn integer(&self, k: &str, def: i32) -> i32 {
        let v = self.num(k, def as f64);
        if v.is_nan() {
            return def;
        }
        if v >= 2147483647.0 {
            return i32::MAX;
        }
        if v <= -2147483648.0 {
            return i32::MIN;
        }
        v as i32
    }
    pub fn flag(&self, k: &str) -> bool {
        matches!(self.find(k), Some(Json::Bool(true)))
    }
    pub fn items(&self) -> &[Json] {
        match self {
            Json::Arr(a) => a,
            _ => &[],
        }
    }
    pub fn as_str(&self) -> &str {
        match self {
            Json::Str(s) => s,
            _ => "",
        }
    }
    pub fn is_obj(&self) -> bool {
        matches!(self, Json::Obj(_))
    }
}

const MAX_DEPTH: i32 = 4096;

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
    depth: i32,
}

/// Parses one JSON text (white space around it allowed); None when it is not JSON.
pub fn parse(text: &[u8]) -> Option<Json> {
    let mut p = Parser { s: text, i: 0, depth: 0 };
    p.ws();
    let v = p.value()?;
    p.ws();
    Some(v)
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }
    fn lit(&mut self, w: &str) -> bool {
        if self.s[self.i..].starts_with(w.as_bytes()) {
            self.i += w.len();
            return true;
        }
        false
    }
    fn value(&mut self) -> Option<Json> {
        if self.depth >= MAX_DEPTH {
            return None;
        }
        self.depth += 1;
        let v = self.value_at();
        self.depth -= 1;
        v
    }
    fn value_at(&mut self) -> Option<Json> {
        let c = *self.s.get(self.i)?;
        if c == b'{' {
            self.i += 1;
            let mut o = Vec::new();
            self.ws();
            if self.s.get(self.i) == Some(&b'}') {
                self.i += 1;
                return Some(Json::Obj(o));
            }
            loop {
                self.ws();
                let k = self.string()?;
                self.ws();
                if self.s.get(self.i) != Some(&b':') {
                    return None;
                }
                self.i += 1;
                self.ws();
                let v = self.value()?;
                o.push((k, v));
                self.ws();
                match self.s.get(self.i) {
                    Some(b',') => self.i += 1,
                    Some(b'}') => {
                        self.i += 1;
                        return Some(Json::Obj(o));
                    }
                    _ => return None,
                }
            }
        }
        if c == b'[' {
            self.i += 1;
            let mut a = Vec::new();
            self.ws();
            if self.s.get(self.i) == Some(&b']') {
                self.i += 1;
                return Some(Json::Arr(a));
            }
            loop {
                self.ws();
                a.push(self.value()?);
                self.ws();
                match self.s.get(self.i) {
                    Some(b',') => self.i += 1,
                    Some(b']') => {
                        self.i += 1;
                        return Some(Json::Arr(a));
                    }
                    _ => return None,
                }
            }
        }
        if c == b'"' {
            return self.string().map(Json::Str);
        }
        if self.lit("true") {
            return Some(Json::Bool(true));
        }
        if self.lit("false") {
            return Some(Json::Bool(false));
        }
        if self.lit("null") {
            return Some(Json::Null);
        }
        let start = self.i;
        if matches!(self.s.get(self.i), Some(b'-' | b'+')) {
            self.i += 1;
        }
        while self.i < self.s.len() && (self.s[self.i].is_ascii_digit() || matches!(self.s[self.i], b'.' | b'e' | b'E' | b'-' | b'+')) {
            self.i += 1;
        }
        if self.i == start {
            return None;
        }
        Some(Json::Num(strtod(&self.s[start..self.i])))
    }
    fn hex4(&mut self) -> Option<u32> {
        if self.i + 4 > self.s.len() {
            return None;
        }
        let mut v = 0;
        for k in 0..4 {
            v = v * 16 + (self.s[self.i + k] as char).to_digit(16)?;
        }
        self.i += 4;
        Some(v)
    }
    fn string(&mut self) -> Option<String> {
        if self.s.get(self.i) != Some(&b'"') {
            return None;
        }
        self.i += 1;
        let mut out: Vec<u8> = Vec::new();
        while self.i < self.s.len() {
            let c = self.s[self.i];
            self.i += 1;
            if c == b'"' {
                return Some(String::from_utf8_lossy(&out).into_owned());
            }
            if c != b'\\' {
                out.push(c);
                continue;
            }
            let e = *self.s.get(self.i)?;
            self.i += 1;
            match e {
                b'n' => out.push(b'\n'),
                b't' => out.push(b'\t'),
                b'r' => out.push(b'\r'),
                b'b' => out.push(8),
                b'f' => out.push(12),
                b'/' => out.push(b'/'),
                b'\\' => out.push(b'\\'),
                b'"' => out.push(b'"'),
                b'u' => {
                    let mut cp = self.hex4()?;
                    if (0xD800..0xDC00).contains(&cp) {
                        if self.i + 5 < self.s.len() && self.s[self.i] == b'\\' && self.s[self.i + 1] == b'u' {
                            let keep = self.i;
                            self.i += 2;
                            let lo = self.hex4()?;
                            if (0xDC00..0xE000).contains(&lo) {
                                let full = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
                                push_utf8(&mut out, full);
                                continue;
                            }
                            self.i = keep;
                        }
                        cp = 0xFFFD;
                    } else if (0xDC00..0xE000).contains(&cp) {
                        cp = 0xFFFD;
                    }
                    push_utf8(&mut out, cp);
                }
                _ => return None,
            }
        }
        None
    }
}

fn push_utf8(out: &mut Vec<u8>, cp: u32) {
    let ch = char::from_u32(cp).unwrap_or('\u{FFFD}');
    let mut b = [0u8; 4];
    out.extend_from_slice(ch.encode_utf8(&mut b).as_bytes());
}

/// C's strtod over what the number scan took (a malformed one reads its longest prefix).
fn strtod(b: &[u8]) -> f64 {
    let s = std::str::from_utf8(b).unwrap_or("");
    for end in (1..=s.len()).rev() {
        if let Ok(v) = s[..end].parse::<f64>() {
            return v;
        }
    }
    0.0
}

fn write_string(out: &mut String, s: &str) {
    out.push('"');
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
}

pub fn write(out: &mut String, j: &Json) {
    match j {
        Json::Null => out.push_str("null"),
        Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Json::Num(n) => {
            let n = *n;
            if n.is_nan() || !(-1.7e308..=1.7e308).contains(&n) {
                out.push_str("null");
            } else if (-9.2e18..=9.2e18).contains(&n) && n == (n as i64) as f64 {
                out.push_str(&(n as i64).to_string());
            } else {
                out.push_str(&crate::sema::cfmt::format_g_prec(n, 9));
            }
        }
        Json::Str(s) => write_string(out, s),
        Json::Arr(a) => {
            out.push('[');
            for (i, v) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write(out, v);
            }
            out.push(']');
        }
        Json::Obj(o) => {
            out.push('{');
            for (i, (k, v)) in o.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_string(out, k);
                out.push(':');
                write(out, v);
            }
            out.push('}');
        }
    }
}

pub fn to_string(j: &Json) -> String {
    let mut s = String::new();
    write(&mut s, j);
    s
}
