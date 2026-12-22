//! The TOML a Cargo.toml holds, read well enough to find dependencies, patches and
//! profiles, and written back for a cargo `--config` file. Tables keep their order.
//! Not handled (Cargo.toml files of rdil's do not use them): dates, floats, multi-line
//! literal strings.

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Str(String),
    Int(i64),
    Bool(bool),
    Array(Vec<Value>),
    Table(Table),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table(pub Vec<(String, Value)>);

impl Table {
    pub fn get(&self, k: &str) -> Option<&Value> {
        self.0.iter().find(|(n, _)| n == k).map(|(_, v)| v)
    }

    fn get_mut(&mut self, k: &str) -> Option<&mut Value> {
        self.0.iter_mut().find(|(n, _)| n == k).map(|(_, v)| v)
    }

    /// The table at `path` (dotted keys), made on the way when missing.
    fn table_at(&mut self, path: &[String], line: usize) -> Result<&mut Table, String> {
        let mut t = self;
        for k in path {
            if t.get(k).is_none() {
                t.0.push((k.clone(), Value::Table(Table::default())));
            }
            t = match t.get_mut(k).expect("just made") {
                Value::Table(x) => x,
                // [[bin]]: the last element
                Value::Array(a) => match a.last_mut() {
                    Some(Value::Table(x)) => x,
                    _ => return Err(format!("line {line}: {k} is not a table")),
                },
                _ => return Err(format!("line {line}: {k} is not a table")),
            };
        }
        Ok(t)
    }

    /// A table under dotted `path` ("patch.crates-io"), if there is one.
    pub fn table(&self, path: &str) -> Option<&Table> {
        let mut t = self;
        for k in split_dotted(path) {
            t = match t.get(&k)? {
                Value::Table(x) => x,
                _ => return None,
            };
        }
        Some(t)
    }
}

impl Value {
    pub fn as_str(&self) -> Option<&str> {
        if let Value::Str(s) = self { Some(s) } else { None }
    }

    pub fn as_table(&self) -> Option<&Table> {
        if let Value::Table(t) = self { Some(t) } else { None }
    }

    pub fn as_array(&self) -> Option<&[Value]> {
        if let Value::Array(a) = self { Some(a) } else { None }
    }
}

/// "a.b.\"c.d\"" -> [a, b, c.d] (a plain helper for lookups, not the parser's).
fn split_dotted(path: &str) -> Vec<String> {
    let mut p = Parser { s: path.as_bytes(), i: 0, line: 1 };
    p.key().unwrap_or_default()
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
    line: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn err<T>(&self, what: &str) -> Result<T, String> {
        Err(format!("line {}: {what}", self.line))
    }

    /// Spaces and tabs (and, with `newlines`, line ends and comments).
    fn ws(&mut self, newlines: bool) {
        while let Some(c) = self.peek() {
            match c {
                b' ' | b'\t' | b'\r' => self.i += 1,
                b'\n' if newlines => {
                    self.line += 1;
                    self.i += 1;
                }
                b'#' if newlines => {
                    while self.peek().is_some_and(|c| c != b'\n') {
                        self.i += 1;
                    }
                }
                _ => break,
            }
        }
    }

    /// The end of a line: a comment, then the line end or the end of the text.
    fn eol(&mut self) -> Result<(), String> {
        self.ws(false);
        if self.peek() == Some(b'#') {
            while self.peek().is_some_and(|c| c != b'\n') {
                self.i += 1;
            }
        }
        match self.peek() {
            None => Ok(()),
            Some(b'\n') => {
                self.i += 1;
                self.line += 1;
                Ok(())
            }
            _ => self.err("text after a value"),
        }
    }

    fn string(&mut self) -> Result<String, String> {
        let q = self.peek().unwrap_or(0);
        self.i += 1;
        // a multi-line basic string: only as a description would hold one
        let triple = q == b'"' && self.s[self.i..].starts_with(b"\"\"");
        if triple {
            self.i += 2;
        }
        let mut out = Vec::new();
        loop {
            let Some(c) = self.peek() else { return self.err("a string is not closed") };
            if triple && self.s[self.i..].starts_with(b"\"\"\"") {
                self.i += 3;
                break;
            }
            if !triple && c == q {
                self.i += 1;
                break;
            }
            if c == b'\n' {
                if !triple {
                    return self.err("a string is not closed on its line");
                }
                self.line += 1;
            }
            self.i += 1;
            if c == b'\\' && q == b'"' {
                let Some(e) = self.peek() else { return self.err("an escape at the end") };
                self.i += 1;
                match e {
                    b'n' => out.push(b'\n'),
                    b't' => out.push(b'\t'),
                    b'r' => out.push(b'\r'),
                    b'"' => out.push(b'"'),
                    b'\\' => out.push(b'\\'),
                    b'u' | b'U' => {
                        let n = if e == b'u' { 4 } else { 8 };
                        let hex = std::str::from_utf8(self.s.get(self.i..self.i + n).unwrap_or_default()).unwrap_or("");
                        let ch = u32::from_str_radix(hex, 16).ok().and_then(char::from_u32);
                        let Some(ch) = ch else { return self.err("a bad \\u escape") };
                        self.i += n;
                        let mut b = [0u8; 4];
                        out.extend_from_slice(ch.encode_utf8(&mut b).as_bytes());
                    }
                    b'\n' | b'\r' | b' ' | b'\t' if triple => {
                        self.i -= 1;
                        self.ws(true);
                    }
                    _ => return self.err("an unknown escape"),
                }
            } else {
                out.push(c);
            }
        }
        String::from_utf8(out).or_else(|_| self.err("a string is not UTF-8"))
    }

    fn bare(&mut self) -> String {
        let st = self.i;
        while self.peek().is_some_and(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-') {
            self.i += 1;
        }
        String::from_utf8_lossy(&self.s[st..self.i]).into_owned()
    }

    /// A key, dotted or not.
    fn key(&mut self) -> Result<Vec<String>, String> {
        let mut parts = Vec::new();
        loop {
            self.ws(false);
            let part = match self.peek() {
                Some(b'"') | Some(b'\'') => self.string()?,
                _ => {
                    let b = self.bare();
                    if b.is_empty() {
                        return self.err("a key was expected");
                    }
                    b
                }
            };
            parts.push(part);
            self.ws(false);
            if self.peek() == Some(b'.') {
                self.i += 1;
            } else {
                return Ok(parts);
            }
        }
    }

    fn value(&mut self) -> Result<Value, String> {
        self.ws(false);
        match self.peek() {
            Some(b'"') | Some(b'\'') => Ok(Value::Str(self.string()?)),
            Some(b'[') => {
                self.i += 1;
                let mut a = Vec::new();
                loop {
                    self.ws(true);
                    if self.peek() == Some(b']') {
                        self.i += 1;
                        return Ok(Value::Array(a));
                    }
                    a.push(self.value()?);
                    self.ws(true);
                    match self.peek() {
                        Some(b',') => self.i += 1,
                        Some(b']') => {}
                        _ => return self.err("an array wants ',' or ']'"),
                    }
                }
            }
            Some(b'{') => {
                self.i += 1;
                let mut t = Table::default();
                loop {
                    self.ws(false);
                    if self.peek() == Some(b'}') {
                        self.i += 1;
                        return Ok(Value::Table(t));
                    }
                    let k = self.key()?;
                    self.ws(false);
                    if self.peek() != Some(b'=') {
                        return self.err("'=' was expected");
                    }
                    self.i += 1;
                    let v = self.value()?;
                    set(&mut t, &k, v, self.line)?;
                    self.ws(false);
                    match self.peek() {
                        Some(b',') => self.i += 1,
                        Some(b'}') => {}
                        _ => return self.err("an inline table wants ',' or '}'"),
                    }
                }
            }
            _ => {
                let w = {
                    let st = self.i;
                    while self.peek().is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'+' | b'.')) {
                        self.i += 1;
                    }
                    String::from_utf8_lossy(&self.s[st..self.i]).into_owned()
                };
                match w.as_str() {
                    "true" => Ok(Value::Bool(true)),
                    "false" => Ok(Value::Bool(false)),
                    _ => match w.replace('_', "").parse::<i64>() {
                        Ok(n) => Ok(Value::Int(n)),
                        Err(_) => self.err(&format!("a value was expected, not \"{w}\"")),
                    },
                }
            }
        }
    }
}

/// `t[k1][k2]... = v`, the middle tables made as needed.
fn set(t: &mut Table, key: &[String], v: Value, line: usize) -> Result<(), String> {
    let (last, path) = key.split_last().expect("a key has a part");
    let t = t.table_at(path, line)?;
    if t.get(last).is_some() {
        return Err(format!("line {line}: {last} is given twice"));
    }
    t.0.push((last.clone(), v));
    Ok(())
}

/// The document.
pub fn parse(text: &str) -> Result<Table, String> {
    let mut p = Parser { s: text.as_bytes(), i: 0, line: 1 };
    let mut doc = Table::default();
    let mut cur: Vec<String> = Vec::new();
    loop {
        p.ws(true);
        let Some(c) = p.peek() else { return Ok(doc) };
        if c == b'[' {
            p.i += 1;
            let array = p.peek() == Some(b'[');
            if array {
                p.i += 1;
            }
            let k = p.key()?;
            for _ in 0..(1 + array as usize) {
                if p.peek() != Some(b']') {
                    return p.err("']' was expected");
                }
                p.i += 1;
            }
            p.eol()?;
            if array {
                let (last, path) = k.split_last().expect("a key has a part");
                let t = doc.table_at(path, p.line)?;
                match t.get_mut(last) {
                    Some(Value::Array(a)) => a.push(Value::Table(Table::default())),
                    Some(_) => return p.err(&format!("{last} is not an array of tables")),
                    None => t.0.push((last.clone(), Value::Array(vec![Value::Table(Table::default())]))),
                }
            } else {
                doc.table_at(&k, p.line)?;
            }
            cur = k;
            continue;
        }
        let k = p.key()?;
        p.ws(false);
        if p.peek() != Some(b'=') {
            return p.err("'=' was expected");
        }
        p.i += 1;
        let v = p.value()?;
        p.eol()?;
        let line = p.line;
        let t = doc.table_at(&cur, line)?;
        set(t, &k, v, line)?;
    }
}

/// A key as TOML writes it: bare when it can be.
pub fn key(k: &str) -> String {
    if !k.is_empty() && k.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-') { k.to_string() } else { quote(k) }
}

/// A basic string.
pub fn quote(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\t' => o.push_str("\\t"),
            '\r' => o.push_str("\\r"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04X}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// A value, inline.
pub fn write(v: &Value) -> String {
    match v {
        Value::Str(s) => quote(s),
        Value::Int(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Array(a) => format!("[{}]", a.iter().map(write).collect::<Vec<_>>().join(", ")),
        Value::Table(t) => format!("{{ {} }}", t.0.iter().map(|(k, v)| format!("{} = {}", key(k), write(v))).collect::<Vec<_>>().join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cargo_toml() {
        let t = parse(
            r#"
# a comment
[package]
name = "app" # trailing
version.workspace = true
description = """two
lines"""

[[bin]]
name = "app"
path = "main.rs"

[[bin]]
name = "other"

[dependencies]
rdil = "1"
rdil-ui = { version = "1", features = ["a", "b"] }
"rdil-core" = { path = '../x' }

[dependencies.rdil-net]
version = "1"
optional = true

[target.'cfg(windows)'.dependencies]
rdil-sys = "1"

[patch.crates-io]
cc = { path = "third_party/cc" }

[profile.release]
opt-level = "z"
codegen-units = 1
lto = "fat"
strip = true
list = [
    "a",  # x
    "b",
]
"#,
        )
        .unwrap();
        assert_eq!(t.table("package").unwrap().get("name").unwrap().as_str(), Some("app"));
        assert_eq!(t.table("package.version").unwrap().get("workspace"), Some(&Value::Bool(true)));
        assert_eq!(t.table("package").unwrap().get("description").unwrap().as_str(), Some("two\nlines"));
        assert_eq!(t.get("bin").unwrap().as_array().unwrap().len(), 2);
        let d = t.table("dependencies").unwrap();
        assert_eq!(d.0.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["rdil", "rdil-ui", "rdil-core", "rdil-net"]);
        assert_eq!(d.get("rdil-net").unwrap().as_table().unwrap().get("optional"), Some(&Value::Bool(true)));
        assert!(t.table("target.\"cfg(windows)\".dependencies").unwrap().get("rdil-sys").is_some());
        assert_eq!(t.table("patch.crates-io").unwrap().get("cc").unwrap().as_table().unwrap().get("path").unwrap().as_str(), Some("third_party/cc"));
        let r = t.table("profile.release").unwrap();
        assert_eq!(r.get("codegen-units"), Some(&Value::Int(1)));
        assert_eq!(write(r.get("list").unwrap()), "[\"a\", \"b\"]");
        assert_eq!(write(d.get("rdil-ui").unwrap()), "{ version = \"1\", features = [\"a\", \"b\"] }");
        assert_eq!(key("cfg(windows)"), "\"cfg(windows)\"");
    }

    #[test]
    fn errors() {
        assert!(parse("a = 1\na = 2\n").is_err());
        assert!(parse("a = \"x\n").is_err());
        assert!(parse("[a\n").is_err());
        assert!(parse("a = 1 b\n").is_err());
    }

    #[test]
    fn the_workspace_reads() {
        let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.toml")).unwrap();
        let t = parse(&text).unwrap();
        assert!(t.table("workspace").unwrap().get("members").unwrap().as_array().unwrap().len() > 10);
        assert!(t.table("profile.release").is_some());
    }
}
