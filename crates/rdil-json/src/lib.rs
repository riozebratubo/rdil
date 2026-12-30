// (a target with no operating system: the standard library is there, with a platform that
// does nothing behind it, and has to be asked for by name)
#![cfg_attr(target_os = "none", feature(restricted_std))]
//! JSON, for a DIL app (dil/json/dil_json.h / .cpp).
//!
//! One value type does everything: what [`parse`] gives is what [`Value::dump`] takes.
//! An integer literal that fits in an i64 stays one; anything with a fraction or an
//! exponent is a double, printed with the shortest text of 15 to 17 digits that reads back
//! the same. Reading never fails: a missing key, or one holding the wrong kind of thing,
//! reads as the default. Parsing is strict (RFC 8259), with two relaxations for text a
//! person wrote, and says where it stopped.
//!
//! Here: the value, the parser and the printer. Not yet: the streaming reader and what
//! joins it to the network (dil_json_stream, dil_json_net), and the index DIL keeps over a
//! big object's names -- a lookup by name here is a scan.

pub mod stream;

use std::collections::HashMap;
use std::fmt::Write as _;

/// An object's members, in the order they were parsed or set.
pub type Members = Vec<(String, Value)>;

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Value {
    #[default]
    Null,
    Bool(bool),
    Int(i64),
    Double(f64),
    String(String),
    Array(Vec<Value>),
    Object(Members),
}

static NULL: Value = Value::Null;

/// An empty object to build from.
pub fn object() -> Value {
    Value::Object(Vec::new())
}

/// An empty array to build from.
pub fn array() -> Value {
    Value::Array(Vec::new())
}

impl Value {
    /// "null", "bool", "int", ... -- for a message.
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Null => "null",
            Value::Bool(_) => "bool",
            Value::Int(_) => "int",
            Value::Double(_) => "double",
            Value::String(_) => "string",
            Value::Array(_) => "array",
            Value::Object(_) => "object",
        }
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    pub fn to_bool(&self, def: bool) -> bool {
        match *self {
            Value::Bool(b) => b,
            Value::Int(i) => i != 0,
            Value::Double(d) => d != 0.0,
            _ => def,
        }
    }

    pub fn to_int(&self, def: i64) -> i64 {
        match *self {
            Value::Bool(b) => i64::from(b),
            Value::Int(i) => i,
            Value::Double(d) if d.is_nan() => def,
            Value::Double(d) => d as i64, // (saturating, as DIL clamps)
            _ => def,
        }
    }

    pub fn to_double(&self, def: f64) -> f64 {
        match *self {
            Value::Bool(b) => f64::from(u8::from(b)),
            Value::Int(i) => i as f64,
            Value::Double(d) => d,
            _ => def,
        }
    }

    /// A string as it is; anything else is `def`.
    pub fn to_str<'a>(&'a self, def: &'a str) -> &'a str {
        match self {
            Value::String(s) => s,
            _ => def,
        }
    }

    /// Elements or members; 0 for anything else.
    pub fn size(&self) -> usize {
        match self {
            Value::Array(a) => a.len(),
            Value::Object(o) => o.len(),
            _ => 0,
        }
    }

    /// The member of this name, the last one when it is there twice.
    fn find(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Object(o) => o.iter().rev().find(|m| m.0 == key).map(|m| &m.1),
            _ => None,
        }
    }

    /// The member, or null.
    pub fn get(&self, key: &str) -> &Value {
        self.find(key).unwrap_or(&NULL)
    }

    /// The element, or null.
    pub fn at(&self, index: usize) -> &Value {
        self.elements().get(index).unwrap_or(&NULL)
    }

    pub fn has(&self, key: &str) -> bool {
        self.find(key).is_some()
    }

    /// An array's elements; nothing for anything else.
    pub fn elements(&self) -> &[Value] {
        match self {
            Value::Array(a) => a,
            _ => &[],
        }
    }

    /// An object's members; nothing for anything else.
    pub fn members(&self) -> &[(String, Value)] {
        match self {
            Value::Object(o) => o,
            _ => &[],
        }
    }

    /// Sets a member, replacing one of the same name; makes this an object if it was not.
    pub fn set(&mut self, key: &str, v: Value) -> &mut Value {
        if !matches!(self, Value::Object(_)) {
            *self = object();
        }
        if let Value::Object(o) = self {
            match o.iter_mut().rev().find(|m| m.0 == key) {
                Some(m) => m.1 = v,
                None => o.push((key.to_string(), v)),
            }
        }
        self
    }

    /// Appends an element; makes this an array if it was not one.
    pub fn push(&mut self, v: Value) -> &mut Value {
        if !matches!(self, Value::Array(_)) {
            *self = array();
        }
        if let Value::Array(a) = self {
            a.push(v);
        }
        self
    }

    /// Removes every member of that name; true if there was one.
    pub fn remove(&mut self, key: &str) -> bool {
        let Value::Object(o) = self else { return false };
        let had = o.len();
        o.retain(|m| m.0 != key);
        o.len() != had
    }

    /// JSON text. `indent` 0 is one line with no spaces; more pretty-prints with that many
    /// spaces a level. A double that is not finite is printed as null.
    pub fn dump_indented(&self, indent: usize) -> String {
        let mut out = String::new();
        dump_value(self, &mut out, indent, 0);
        out
    }

    pub fn dump(&self) -> String {
        self.dump_indented(0)
    }

    /// Appends the text to `out` (for a caller assembling something larger).
    pub fn dump_to(&self, out: &mut String) {
        dump_value(self, out, 0, 0);
    }

    pub fn is_bool(&self) -> bool {
        matches!(self, Value::Bool(_))
    }
    pub fn is_int(&self) -> bool {
        matches!(self, Value::Int(_))
    }
    pub fn is_double(&self) -> bool {
        matches!(self, Value::Double(_))
    }
    pub fn is_number(&self) -> bool {
        matches!(self, Value::Int(_) | Value::Double(_))
    }
    pub fn is_string(&self) -> bool {
        matches!(self, Value::String(_))
    }
    pub fn is_array(&self) -> bool {
        matches!(self, Value::Array(_))
    }
    pub fn is_object(&self) -> bool {
        matches!(self, Value::Object(_))
    }

    /// Anything but null (DIL's `operator bool`).
    pub fn present(&self) -> bool {
        !self.is_null()
    }

    /// A string as it is, "" for anything else (DIL's `str()`).
    pub fn str(&self) -> &str {
        self.to_str("")
    }

    /// A string, or `def` (DIL's `to_string`).
    pub fn to_string_or(&self, def: &str) -> String {
        self.to_str(def).to_string()
    }

    /// Null again.
    pub fn clear(&mut self) {
        *self = Value::Null;
    }

    /// The member, made (null) when it is not there; this becomes an object if it was
    /// not one (DIL's non-const `operator[](name)`).
    pub fn entry(&mut self, key: &str) -> &mut Value {
        if !matches!(self, Value::Object(_)) {
            *self = object();
        }
        let Value::Object(o) = self else { unreachable!() };
        let at = match o.iter().rposition(|m| m.0 == key) {
            Some(i) => i,
            None => {
                o.push((key.to_string(), Value::Null));
                o.len() - 1
            }
        };
        &mut o[at].1
    }

    /// The element, the array grown with nulls to reach it; this becomes an array if it
    /// was not one (DIL's non-const `operator[](index)`).
    pub fn entry_at(&mut self, index: usize) -> &mut Value {
        if !matches!(self, Value::Array(_)) {
            *self = array();
        }
        let Value::Array(a) = self else { unreachable!() };
        if a.len() <= index {
            a.resize(index + 1, Value::Null);
        }
        &mut a[index]
    }
}

impl std::ops::Index<&str> for Value {
    type Output = Value;
    fn index(&self, key: &str) -> &Value {
        self.get(key)
    }
}

impl std::ops::Index<usize> for Value {
    type Output = Value;
    fn index(&self, i: usize) -> &Value {
        self.at(i)
    }
}

impl From<bool> for Value {
    fn from(b: bool) -> Value {
        Value::Bool(b)
    }
}
impl From<i32> for Value {
    fn from(v: i32) -> Value {
        Value::Int(v.into())
    }
}
impl From<i64> for Value {
    fn from(v: i64) -> Value {
        Value::Int(v)
    }
}
impl From<u32> for Value {
    fn from(v: u32) -> Value {
        Value::Int(v.into())
    }
}
/// Past i64::MAX an unsigned is a double, not a negative int.
impl From<u64> for Value {
    fn from(v: u64) -> Value {
        if v <= i64::MAX as u64 { Value::Int(v as i64) } else { Value::Double(v as f64) }
    }
}
impl From<usize> for Value {
    fn from(v: usize) -> Value {
        Value::from(v as u64)
    }
}
impl From<f64> for Value {
    fn from(v: f64) -> Value {
        Value::Double(v)
    }
}
impl From<&str> for Value {
    fn from(v: &str) -> Value {
        Value::String(v.to_string())
    }
}
impl From<String> for Value {
    fn from(v: String) -> Value {
        Value::String(v)
    }
}
impl From<()> for Value {
    fn from(_: ()) -> Value {
        Value::Null
    }
}

fn escape_into(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < ' ' => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// A JSON string literal, quotes and all.
pub fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    escape_into(s, &mut out);
    out
}

/// C's `%.*g` of a finite number.
fn general(v: f64, digits: usize) -> String {
    let sci = format!("{:.*e}", digits - 1, v);
    let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let trimmed = |s: &str| if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s.to_string() };
    if exp < -4 || exp >= digits as i32 {
        return format!("{}e{}{:02}", trimmed(mantissa), if exp < 0 { '-' } else { '+' }, exp.abs());
    }
    trimmed(&format!("{:.*}", (digits as i32 - 1 - exp) as usize, v))
}

/// A whole number keeps a ".0", so that what was a double parses back as one.
fn print_double(d: f64, out: &mut String) {
    if !d.is_finite() {
        out.push_str("null");
        return;
    }
    let mut text = general(d, 15);
    for digits in [16, 17] {
        if rdil_sys::parse_f64(&text) == Some(d) {
            break;
        }
        text = general(d, digits);
    }
    out.push_str(&text);
    if !text.contains(['.', 'e', 'E']) {
        out.push_str(".0");
    }
}

fn newline_into(out: &mut String, indent: usize, level: usize) {
    out.push('\n');
    out.extend(std::iter::repeat_n(' ', indent * level));
}

fn dump_value(v: &Value, out: &mut String, indent: usize, level: usize) {
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Int(i) => {
            let _ = write!(out, "{i}");
        }
        Value::Double(d) => print_double(*d, out),
        Value::String(s) => escape_into(s, out),
        Value::Array(a) if a.is_empty() => out.push_str("[]"),
        Value::Object(o) if o.is_empty() => out.push_str("{}"),
        Value::Array(a) => {
            out.push('[');
            for (i, e) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                if indent > 0 {
                    newline_into(out, indent, level + 1);
                }
                dump_value(e, out, indent, level + 1);
            }
            if indent > 0 {
                newline_into(out, indent, level);
            }
            out.push(']');
        }
        Value::Object(o) => {
            out.push('{');
            for (i, (name, e)) in o.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                if indent > 0 {
                    newline_into(out, indent, level + 1);
                }
                escape_into(name, out);
                out.push(':');
                if indent > 0 {
                    out.push(' ');
                }
                dump_value(e, out, indent, level + 1);
            }
            if indent > 0 {
                newline_into(out, indent, level);
            }
            out.push('}');
        }
    }
}

/// Why a parse stopped.
#[derive(Clone, Debug, PartialEq)]
pub struct Error {
    /// 1-based, counting '\n'
    pub line: usize,
    /// 1-based, in bytes
    pub column: usize,
    /// from the start of the text
    pub offset: usize,
    pub message: &'static str,
}

impl Error {
    /// "3:17: expected ',' or '}'"
    pub fn summary(&self) -> String {
        format!("{}:{}: {}", self.line, self.column, self.message)
    }
}

/// What a parse will put up with. The defaults are plain JSON.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// `//` to the end of the line, and `/* ... */`
    pub comments: bool,
    pub trailing_commas: bool,
    /// how deep arrays and objects may nest
    pub max_depth: i32,
}

impl Default for Options {
    fn default() -> Options {
        Options { comments: false, trailing_commas: false, max_depth: 128 }
    }
}

struct Parser<'a> {
    text: &'a [u8],
    p: usize,
    opt: Options,
    depth: i32,
}

type Parsed<T> = Result<T, Error>;

impl Parser<'_> {
    fn error(&self, message: &'static str, at: usize) -> Error {
        let at = at.min(self.text.len());
        let before = &self.text[..at];
        let line = 1 + before.iter().filter(|&&c| c == b'\n').count();
        let column = 1 + before.iter().rev().take_while(|&&c| c != b'\n').count();
        Error { line, column, offset: at, message }
    }

    fn fail<T>(&self, message: &'static str) -> Parsed<T> {
        Err(self.error(message, self.p))
    }

    /// The byte `n` on, 0 past the end.
    fn peek_at(&self, n: usize) -> u8 {
        self.text.get(self.p + n).copied().unwrap_or(0)
    }

    fn peek(&self) -> u8 {
        self.peek_at(0)
    }

    fn at_end(&self) -> bool {
        self.p >= self.text.len()
    }

    /// Space, and the comments the options allow.
    fn skip_space(&mut self) -> Parsed<()> {
        loop {
            while !self.at_end() && matches!(self.peek(), b' ' | b'\t' | b'\n' | b'\r') {
                self.p += 1;
            }
            if !self.opt.comments || self.p + 1 >= self.text.len() || self.peek() != b'/' {
                return Ok(());
            }
            match self.peek_at(1) {
                b'/' => {
                    while !self.at_end() && self.peek() != b'\n' {
                        self.p += 1;
                    }
                }
                b'*' => {
                    let open = self.p;
                    self.p += 2;
                    loop {
                        if self.p + 1 >= self.text.len() {
                            return Err(self.error("unterminated comment", open));
                        }
                        if self.peek() == b'*' && self.peek_at(1) == b'/' {
                            self.p += 2;
                            break;
                        }
                        self.p += 1;
                    }
                }
                _ => return Ok(()),
            }
        }
    }

    fn literal(&mut self, word: &str, v: Value) -> Parsed<Value> {
        if !self.text[self.p..].starts_with(word.as_bytes()) {
            return self.fail("not a value");
        }
        self.p += word.len();
        Ok(v)
    }

    fn string(&mut self) -> Parsed<String> {
        self.p += 1; // the opening quote
        let mut out = String::new();
        loop {
            if self.at_end() {
                return self.fail("unterminated string");
            }
            let c = self.peek();
            match c {
                b'"' => {
                    self.p += 1;
                    return Ok(out);
                }
                b'\\' => {
                    self.p += 1;
                    if self.at_end() {
                        return self.fail("unterminated string");
                    }
                    self.escape(&mut out)?;
                }
                0..0x20 => return self.fail("a control character in a string must be escaped"),
                0x20..0x80 => {
                    out.push(c as char);
                    self.p += 1;
                }
                _ => self.utf8(&mut out)?,
            }
        }
    }

    /// What follows a backslash.
    fn escape(&mut self, out: &mut String) -> Parsed<()> {
        let c = self.peek();
        self.p += 1;
        out.push(match c {
            b'"' => '"',
            b'\\' => '\\',
            b'/' => '/',
            b'b' => '\u{8}',
            b'f' => '\u{c}',
            b'n' => '\n',
            b'r' => '\r',
            b't' => '\t',
            b'u' => {
                let mut cp = self.hex4()?;
                if (0xd800..=0xdbff).contains(&cp) {
                    if self.p + 1 >= self.text.len() || self.peek() != b'\\' || self.peek_at(1) != b'u' {
                        return self.fail("a high surrogate with no low surrogate after it");
                    }
                    self.p += 2;
                    let low = self.hex4()?;
                    if !(0xdc00..=0xdfff).contains(&low) {
                        return self.fail("a high surrogate followed by something that is not a low one");
                    }
                    cp = 0x10000 + ((cp - 0xd800) << 10) + (low - 0xdc00);
                } else if (0xdc00..=0xdfff).contains(&cp) {
                    return self.fail("a low surrogate with no high surrogate before it");
                }
                char::from_u32(cp).unwrap_or('\u{fffd}')
            }
            _ => return Err(self.error("unknown escape", self.p - 2)),
        });
        Ok(())
    }

    fn hex4(&mut self) -> Parsed<u32> {
        let mut cp = 0;
        for i in 0..4 {
            let Some(d) = (self.peek_at(i) as char).to_digit(16) else { return self.fail("a \\u escape needs four hex digits") };
            cp = (cp << 4) | d;
        }
        self.p += 4;
        Ok(cp)
    }

    /// One UTF-8 sequence, checked.
    fn utf8(&mut self, out: &mut String) -> Parsed<()> {
        let n = match self.peek() {
            c if c & 0xe0 == 0xc0 => 2,
            c if c & 0xf0 == 0xe0 => 3,
            c if c & 0xf8 == 0xf0 => 4,
            _ => return self.fail("a string is not valid UTF-8"),
        };
        let Some(s) = self.text.get(self.p..self.p + n).and_then(|b| std::str::from_utf8(b).ok()) else { return self.fail("a string is not valid UTF-8") };
        out.push_str(s);
        self.p += n;
        Ok(())
    }

    fn digits(&mut self) -> bool {
        let from = self.p;
        while self.peek().is_ascii_digit() {
            self.p += 1;
        }
        self.p > from
    }

    /// RFC 8259's grammar exactly.
    fn number(&mut self) -> Parsed<Value> {
        let start = self.p;
        if self.peek() == b'-' {
            self.p += 1;
        }
        if self.peek() == b'0' {
            self.p += 1;
        } else if !(self.peek().is_ascii_digit() && self.digits()) {
            return Err(self.error("not a number", start));
        }
        let mut whole = true;
        if self.peek() == b'.' {
            whole = false;
            self.p += 1;
            if !self.digits() {
                return self.fail("a decimal point with no digits after it");
            }
        }
        if matches!(self.peek(), b'e' | b'E') {
            whole = false;
            self.p += 1;
            if matches!(self.peek(), b'+' | b'-') {
                self.p += 1;
            }
            if !self.digits() {
                return self.fail("an exponent with no digits after it");
            }
        }
        let text = std::str::from_utf8(&self.text[start..self.p]).unwrap_or("0");
        // too big for an i64, it is a double now
        if whole && let Ok(i) = text.parse() {
            return Ok(Value::Int(i));
        }
        Ok(Value::Double(rdil_sys::parse_f64(text).unwrap_or(0.0)))
    }

    fn value(&mut self) -> Parsed<Value> {
        self.skip_space()?;
        if self.at_end() {
            return self.fail("the text ended where a value was expected");
        }
        match self.peek() {
            b'{' => self.object(),
            b'[' => self.array(),
            b'"' => Ok(Value::String(self.string()?)),
            b't' => self.literal("true", Value::Bool(true)),
            b'f' => self.literal("false", Value::Bool(false)),
            b'n' => self.literal("null", Value::Null),
            _ => self.number(),
        }
    }

    fn deeper(&mut self) -> Parsed<()> {
        self.depth += 1;
        if self.depth > self.opt.max_depth {
            return self.fail("too deeply nested");
        }
        self.p += 1; // the bracket
        self.skip_space()
    }

    /// After an item: true when `close` ended the list.
    fn ended(&mut self, close: u8, wanted: &'static str) -> Parsed<bool> {
        self.skip_space()?;
        if self.peek() == b',' {
            self.p += 1;
            self.skip_space()?;
            if !(self.peek() == close && self.opt.trailing_commas) {
                return Ok(false);
            }
        } else if self.peek() != close {
            return self.fail(wanted);
        }
        self.p += 1;
        self.depth -= 1;
        Ok(true)
    }

    fn object(&mut self) -> Parsed<Value> {
        self.deeper()?;
        let mut members: Members = Vec::new();
        if self.peek() == b'}' {
            self.p += 1;
            self.depth -= 1;
            return Ok(Value::Object(members));
        }
        // a name there twice replaces the member already there
        let mut at: HashMap<String, usize> = HashMap::new();
        loop {
            self.skip_space()?;
            if self.peek() != b'"' {
                return self.fail("a member's name must be a string");
            }
            let key = self.string()?;
            self.skip_space()?;
            if self.peek() != b':' {
                return self.fail("expected ':' after a member's name");
            }
            self.p += 1;
            let v = self.value()?;
            match at.get(&key) {
                Some(&i) => members[i].1 = v,
                None => {
                    at.insert(key.clone(), members.len());
                    members.push((key, v));
                }
            }
            if self.ended(b'}', "expected ',' or '}'")? {
                return Ok(Value::Object(members));
            }
        }
    }

    fn array(&mut self) -> Parsed<Value> {
        self.deeper()?;
        let mut all = Vec::new();
        if self.peek() == b']' {
            self.p += 1;
            self.depth -= 1;
            return Ok(Value::Array(all));
        }
        loop {
            all.push(self.value()?);
            if self.ended(b']', "expected ',' or ']'")? {
                return Ok(Value::Array(all));
            }
        }
    }
}

/// The whole text as one JSON value, with nothing but space after it. A UTF-8 byte order
/// mark at the start is skipped.
pub fn parse_with(text: &[u8], opt: Options) -> Result<Value, Error> {
    let text = text.strip_prefix(b"\xef\xbb\xbf").unwrap_or(text);
    let mut ps = Parser { text, p: 0, opt, depth: 0 };
    let v = ps.value()?;
    ps.skip_space()?;
    if !ps.at_end() {
        return ps.fail("there is more text after the value");
    }
    Ok(v)
}

pub fn parse(text: &str) -> Result<Value, Error> {
    parse_with(text.as_bytes(), Options::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_goes_in_comes_out() {
        let text = r#"{"a":[1,-2,2.5,3.0,1e+20,true,false,null],"b":{"":"x\n\"\u0001é"},"big":9223372036854775807}"#;
        let v = parse(text).expect("parses");
        assert_eq!(v.dump(), text);
        assert_eq!(v.get("a").at(2).to_double(0.0), 2.5);
        assert_eq!((v.get("no").to_int(-1), v.get("a").size(), v.has("b")), (-1, 8, true));
        assert_eq!(parse("9223372036854775808").expect("a double").type_name(), "double");
        assert_eq!(parse(r#""😀""#).expect("a pair"), Value::String("\u{1f600}".into()));
    }

    #[test]
    fn a_name_twice_keeps_its_place_and_the_last_value() {
        assert_eq!(parse(r#"{"a":1,"b":2,"a":3}"#).expect("parses").dump(), r#"{"a":3,"b":2}"#);
    }

    #[test]
    fn it_says_where_it_stopped() {
        let e = parse("{\"a\":1\n  \"b\":2}").expect_err("no comma");
        assert_eq!(e.summary(), "2:3: expected ',' or '}'");
        for bad in ["", "01", "1.", "1e", "[1,]", "\"a", "\"\u{1}\"", "{a:1}", "1 2", r#""\ud800""#] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        let relaxed = Options { comments: true, trailing_commas: true, max_depth: 2 };
        assert!(parse_with(b"[1, /* c */ 2,] // end", relaxed).is_ok());
        assert_eq!(parse_with(b"[[[1]]]", relaxed).expect_err("deep").message, "too deeply nested");
    }

    #[test]
    fn building_and_printing_indented() {
        let mut v = object();
        v.set("k", Value::Int(1)).set("k", Value::Int(2));
        let mut list = array();
        list.push(Value::Double(0.1));
        v.set("l", list);
        assert_eq!(v.dump_indented(2), "{\n  \"k\": 2,\n  \"l\": [\n    0.1\n  ]\n}");
        assert!(v.remove("k") && !v.remove("k"));
        assert_eq!(Value::Double(f64::NAN).dump(), "null");
    }
}
