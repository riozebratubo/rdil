//! The wire form: values and message headers, little-endian out, either order in.

use crate::{Kind, Message};

const MAX_MESSAGE: usize = 128 << 20;
const MAX_ARRAY: usize = 64 << 20;
const MAX_DEPTH: usize = 32;

/// One marshalled value of any type.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Byte(u8),
    Bool(bool),
    I16(i16),
    U16(u16),
    I32(i32),
    U32(u32),
    I64(i64),
    U64(u64),
    F64(f64),
    Str(String),
    Path(String),
    Sig(String),
    /// the index of a descriptor passed with the message
    Fd(u32),
    /// an `ay`, kept compactly
    Bytes(Vec<u8>),
    /// the element's signature, and the elements
    Array(String, Vec<Value>),
    Struct(Vec<Value>),
    Entry(Box<Value>, Box<Value>),
    Variant(Box<Value>),
}

impl Value {
    pub fn variant(v: Value) -> Value {
        Value::Variant(Box::new(v))
    }

    /// An `a{sv}`.
    pub fn dict(entries: Vec<(&str, Value)>) -> Value {
        Value::Array("{sv}".into(), entries.into_iter().map(|(k, v)| Value::Entry(Box::new(Value::Str(k.into())), Box::new(Value::variant(v)))).collect())
    }

    pub fn strings(list: &[String]) -> Value {
        Value::Array("s".into(), list.iter().map(|s| Value::Str(s.clone())).collect())
    }

    /// Looking through variants.
    pub fn unwrap(&self) -> &Value {
        match self {
            Value::Variant(v) => v.unwrap(),
            v => v,
        }
    }

    pub fn str(&self) -> Option<&str> {
        match self.unwrap() {
            Value::Str(s) | Value::Path(s) | Value::Sig(s) => Some(s),
            _ => None,
        }
    }

    pub fn uint(&self) -> Option<u64> {
        match *self.unwrap() {
            Value::Byte(v) => Some(v.into()),
            Value::U16(v) => Some(v.into()),
            Value::U32(v) => Some(v.into()),
            Value::U64(v) => Some(v),
            _ => None,
        }
    }

    pub fn sint(&self) -> Option<i64> {
        match *self.unwrap() {
            Value::I16(v) => Some(v.into()),
            Value::I32(v) => Some(v.into()),
            Value::I64(v) => Some(v),
            _ => None,
        }
    }

    pub fn bool(&self) -> Option<bool> {
        match *self.unwrap() {
            Value::Bool(v) => Some(v),
            _ => None,
        }
    }

    pub fn real(&self) -> Option<f64> {
        match *self.unwrap() {
            Value::F64(v) => Some(v),
            _ => None,
        }
    }

    /// An array's elements, or a struct's members.
    pub fn items(&self) -> &[Value] {
        match self.unwrap() {
            Value::Array(_, v) | Value::Struct(v) => v,
            _ => &[],
        }
    }

    /// The value under `key` of a dictionary with string keys.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.items().iter().find_map(|e| match e {
            Value::Entry(k, v) if k.str() == Some(key) => Some(v.unwrap()),
            _ => None,
        })
    }

    fn signature(&self, out: &mut String) {
        match self {
            Value::Byte(_) => out.push('y'),
            Value::Bool(_) => out.push('b'),
            Value::I16(_) => out.push('n'),
            Value::U16(_) => out.push('q'),
            Value::I32(_) => out.push('i'),
            Value::U32(_) => out.push('u'),
            Value::I64(_) => out.push('x'),
            Value::U64(_) => out.push('t'),
            Value::F64(_) => out.push('d'),
            Value::Str(_) => out.push('s'),
            Value::Path(_) => out.push('o'),
            Value::Sig(_) => out.push('g'),
            Value::Fd(_) => out.push('h'),
            Value::Bytes(_) => out.push_str("ay"),
            Value::Array(e, _) => {
                out.push('a');
                out.push_str(e);
            }
            Value::Struct(m) => {
                out.push('(');
                m.iter().for_each(|v| v.signature(out));
                out.push(')');
            }
            Value::Entry(k, v) => {
                out.push('{');
                k.signature(out);
                v.signature(out);
                out.push('}');
            }
            Value::Variant(_) => out.push('v'),
        }
    }
}

/// The length of the one complete type at the start of `s`; None when there is not one.
fn type_len(s: &[u8], depth: usize) -> Option<usize> {
    if depth > MAX_DEPTH {
        return None;
    }
    match *s.first()? {
        b'y' | b'b' | b'n' | b'q' | b'i' | b'u' | b'x' | b't' | b'd' | b's' | b'o' | b'g' | b'h' | b'v' => Some(1),
        b'a' => Some(1 + type_len(&s[1..], depth + 1)?),
        open @ (b'(' | b'{') => {
            let close = if open == b'(' { b')' } else { b'}' };
            let (mut at, mut n) = (1, 0);
            while *s.get(at)? != close {
                at += type_len(&s[at..], depth + 1)?;
                n += 1;
            }
            let ok = if open == b'(' { n > 0 } else { n == 2 };
            ok.then_some(at + 1)
        }
        _ => None,
    }
}

fn alignment(sig: u8) -> usize {
    match sig {
        b'y' | b'g' | b'v' => 1,
        b'n' | b'q' => 2,
        b'x' | b't' | b'd' | b'(' | b'{' => 8,
        _ => 4,
    }
}

// ---- writing ----

fn pad(out: &mut Vec<u8>, to: usize) {
    while !out.len().is_multiple_of(to) {
        out.push(0);
    }
}

fn put(out: &mut Vec<u8>, v: &Value, depth: usize) -> Option<()> {
    if depth > MAX_DEPTH {
        return None;
    }
    macro_rules! num {
        ($n:expr) => {{
            let b = $n.to_le_bytes();
            pad(out, b.len());
            out.extend_from_slice(&b);
        }};
    }
    match v {
        Value::Byte(x) => out.push(*x),
        Value::Bool(x) => num!(u32::from(*x)),
        Value::I16(x) => num!(x),
        Value::U16(x) => num!(x),
        Value::I32(x) => num!(x),
        Value::U32(x) | Value::Fd(x) => num!(x),
        Value::I64(x) => num!(x),
        Value::U64(x) => num!(x),
        Value::F64(x) => num!(x),
        Value::Str(s) | Value::Path(s) => {
            if s.contains('\0') {
                return None;
            }
            num!(u32::try_from(s.len()).ok()?);
            out.extend_from_slice(s.as_bytes());
            out.push(0);
        }
        Value::Sig(s) => put_sig(out, s)?,
        Value::Bytes(b) => {
            num!(u32::try_from(b.len()).ok().filter(|_| b.len() <= MAX_ARRAY)?);
            out.extend_from_slice(b);
        }
        Value::Array(elem, items) => {
            if type_len(elem.as_bytes(), 0) != Some(elem.len()) {
                return None;
            }
            pad(out, 4);
            let at = out.len();
            out.extend_from_slice(&[0; 4]);
            pad(out, alignment(elem.as_bytes()[0]));
            let from = out.len();
            let mut sig = String::new();
            for i in items {
                sig.clear();
                i.signature(&mut sig);
                if sig != *elem {
                    return None;
                }
                put(out, i, depth + 1)?;
            }
            let n = u32::try_from(out.len() - from).ok().filter(|&n| n as usize <= MAX_ARRAY)?;
            out[at..at + 4].copy_from_slice(&n.to_le_bytes());
        }
        Value::Struct(m) => {
            pad(out, 8);
            for v in m {
                put(out, v, depth + 1)?;
            }
        }
        Value::Entry(k, v) => {
            pad(out, 8);
            put(out, k, depth + 1)?;
            put(out, v, depth + 1)?;
        }
        Value::Variant(v) => {
            let mut sig = String::new();
            v.signature(&mut sig);
            put_sig(out, &sig)?;
            put(out, v, depth + 1)?;
        }
    }
    Some(())
}

fn put_sig(out: &mut Vec<u8>, s: &str) -> Option<()> {
    out.push(u8::try_from(s.len()).ok()?);
    out.extend_from_slice(s.as_bytes());
    out.push(0);
    Some(())
}

/// The message's wire form, with its serial as it is. None when a value is not well
/// formed or the result would be too large.
pub fn encode(m: &Message) -> Option<Vec<u8>> {
    let mut body = Vec::new();
    let mut signature = String::new();
    for v in &m.body {
        v.signature(&mut signature);
        put(&mut body, v, 0)?;
    }
    let kind = match m.kind {
        Kind::Call => 1,
        Kind::Return => 2,
        Kind::Error => 3,
        Kind::Signal => 4,
        Kind::Invalid => return None,
    };
    let mut out = vec![b'l', kind, m.flags, 1];
    out.extend_from_slice(&u32::try_from(body.len()).ok()?.to_le_bytes());
    out.extend_from_slice(&m.serial.to_le_bytes());
    let mut fields: Vec<Value> = Vec::new();
    let mut field = |code: u8, v: Value| fields.push(Value::Struct(vec![Value::Byte(code), Value::variant(v)]));
    if !m.path.is_empty() {
        field(1, Value::Path(m.path.clone()));
    }
    for (code, s) in [(2, &m.interface), (3, &m.member), (4, &m.error_name), (6, &m.destination), (7, &m.sender)] {
        if !s.is_empty() {
            field(code, Value::Str(s.clone()));
        }
    }
    if m.reply_serial != 0 {
        field(5, Value::U32(m.reply_serial));
    }
    if !signature.is_empty() {
        field(8, Value::Sig(signature));
    }
    put(&mut out, &Value::Array("(yv)".into(), fields), 0)?;
    pad(&mut out, 8);
    out.extend_from_slice(&body);
    (out.len() <= MAX_MESSAGE).then_some(out)
}

// ---- reading ----

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
    big: bool,
}

impl<'a> Reader<'a> {
    fn pad(&mut self, to: usize) -> Option<()> {
        let next = self.at.next_multiple_of(to);
        // padding is zero
        self.data.get(self.at..next)?.iter().all(|&b| b == 0).then_some(())?;
        self.at = next;
        Some(())
    }

    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.data.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(s)
    }

    /// N bytes aligned to N, in little-endian order.
    fn num<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.pad(N)?;
        let mut b: [u8; N] = self.take(N)?.try_into().ok()?;
        if self.big {
            b.reverse();
        }
        Some(b)
    }

    fn u32(&mut self) -> Option<u32> {
        self.num().map(u32::from_le_bytes)
    }

    fn string(&mut self, n: usize) -> Option<String> {
        let s = self.take(n)?;
        (self.take(1)? == [0] && !s.contains(&0)).then_some(())?;
        String::from_utf8(s.to_vec()).ok()
    }

    fn sig(&mut self) -> Option<String> {
        let n = self.take(1)?[0];
        self.string(n.into())
    }

    fn value(&mut self, sig: &[u8], depth: usize) -> Option<Value> {
        if depth > MAX_DEPTH {
            return None;
        }
        Some(match sig[0] {
            b'y' => Value::Byte(self.take(1)?[0]),
            b'b' => match self.u32()? {
                0 => Value::Bool(false),
                1 => Value::Bool(true),
                _ => return None,
            },
            b'n' => Value::I16(i16::from_le_bytes(self.num()?)),
            b'q' => Value::U16(u16::from_le_bytes(self.num()?)),
            b'i' => Value::I32(i32::from_le_bytes(self.num()?)),
            b'u' => Value::U32(self.u32()?),
            b'h' => Value::Fd(self.u32()?),
            b'x' => Value::I64(i64::from_le_bytes(self.num()?)),
            b't' => Value::U64(u64::from_le_bytes(self.num()?)),
            b'd' => Value::F64(f64::from_le_bytes(self.num()?)),
            c @ (b's' | b'o') => {
                let n = self.u32()? as usize;
                let s = self.string(n)?;
                if c == b's' { Value::Str(s) } else { Value::Path(s) }
            }
            b'g' => Value::Sig(self.sig()?),
            b'v' => {
                let s = self.sig()?;
                (type_len(s.as_bytes(), depth) == Some(s.len()) && !s.is_empty()).then_some(())?;
                Value::variant(self.value(s.as_bytes(), depth + 1)?)
            }
            b'a' => {
                let n = self.u32()? as usize;
                (n <= MAX_ARRAY).then_some(())?;
                let elem = &sig[1..1 + type_len(&sig[1..], depth)?];
                self.pad(alignment(elem[0]))?;
                let end = self.at.checked_add(n).filter(|&e| e <= self.data.len())?;
                if elem == b"y" {
                    return Some(Value::Bytes(self.take(n)?.to_vec()));
                }
                let mut items = Vec::new();
                while self.at < end {
                    items.push(self.value(elem, depth + 1)?);
                }
                (self.at == end).then_some(())?;
                Value::Array(String::from_utf8(elem.to_vec()).ok()?, items)
            }
            b'(' => {
                self.pad(8)?;
                let (mut i, mut members) = (1, Vec::new());
                while sig[i] != b')' {
                    let n = type_len(&sig[i..], depth)?;
                    members.push(self.value(&sig[i..i + n], depth + 1)?);
                    i += n;
                }
                Value::Struct(members)
            }
            b'{' => {
                self.pad(8)?;
                let k = type_len(&sig[1..], depth)?;
                let key = self.value(&sig[1..1 + k], depth + 1)?;
                let v = self.value(&sig[1 + k..sig.len() - 1], depth + 1)?;
                Value::Entry(Box::new(key), Box::new(v))
            }
            _ => return None,
        })
    }
}

/// One message from the front of `data` and the bytes it took; Ok(None) when more are
/// needed; Err when this is not a message (the stream cannot be picked up again).
pub fn decode(data: &[u8]) -> Result<Option<(Message, usize)>, ()> {
    if data.len() < 16 {
        return Ok(None);
    }
    let big = match data[0] {
        b'l' => false,
        b'B' => true,
        _ => return Err(()),
    };
    if data[3] != 1 {
        return Err(());
    }
    let word = |at: usize| {
        let b = [data[at], data[at + 1], data[at + 2], data[at + 3]];
        if big { u32::from_be_bytes(b) } else { u32::from_le_bytes(b) }
    };
    let (body_len, serial, fields_len) = (word(4) as usize, word(8), word(12) as usize);
    if body_len > MAX_MESSAGE || fields_len > MAX_ARRAY || serial == 0 {
        return Err(());
    }
    let header = (16 + fields_len).next_multiple_of(8);
    let total = header + body_len;
    if total > MAX_MESSAGE {
        return Err(());
    }
    if data.len() < total {
        return Ok(None);
    }
    parse(&data[..total], big, header, serial).map(|m| Some((m, total))).ok_or(())
}

fn parse(data: &[u8], big: bool, header: usize, serial: u32) -> Option<Message> {
    let kind = match data[1] {
        1 => Kind::Call,
        2 => Kind::Return,
        3 => Kind::Error,
        4 => Kind::Signal,
        _ => Kind::Invalid,
    };
    let mut m = Message { kind, flags: data[2], serial, ..Message::default() };
    let mut r = Reader { data: &data[..header], at: 12, big };
    let fields = r.value(b"a(yv)", 0)?;
    let mut signature = String::new();
    for f in fields.items() {
        let [Value::Byte(code), v] = f.items() else { return None };
        let s = || v.str().map(str::to_string);
        match code {
            1 => m.path = s()?,
            2 => m.interface = s()?,
            3 => m.member = s()?,
            4 => m.error_name = s()?,
            5 => m.reply_serial = u32::try_from(v.uint()?).ok()?,
            6 => m.destination = s()?,
            7 => m.sender = s()?,
            8 => signature = s()?,
            _ => {}
        }
    }
    let mut r = Reader { data: &data[header..], at: 0, big };
    let sig = signature.as_bytes();
    let mut i = 0;
    while i < sig.len() {
        let n = type_len(&sig[i..], 0)?;
        m.body.push(r.value(&sig[i..i + n], 0)?);
        i += n;
    }
    (r.at == r.data.len()).then_some(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Message {
        let mut m = Message::call("org.x", "/a", "org.x.I", "M", vec![
            Value::Str("hi".into()),
            Value::dict(vec![("k", Value::U32(7)), ("t", Value::Struct(vec![Value::F64(0.5), Value::F64(1.0)]))]),
            Value::Array("(sa(us))".into(), vec![Value::Struct(vec![Value::Str("Images".into()), Value::Array("(us)".into(), vec![Value::Struct(vec![Value::U32(0), Value::Str("*.png".into())])])])]),
            Value::Bytes(vec![1, 2, 3]),
            Value::Bool(true),
        ]);
        m.serial = 9;
        m
    }

    #[test]
    fn round_trip() {
        let m = sample();
        let b = encode(&m).unwrap();
        assert_eq!(decode(&b), Ok(Some((m, b.len()))));
        assert_eq!(decode(&b[..b.len() - 1]), Ok(None));
    }

    #[test]
    fn broken_input_is_refused_not_read_past() {
        let b = encode(&sample()).unwrap();
        // any one byte changed: refused, incomplete or another message, never a panic
        for i in 0..b.len() {
            for v in [0u8, 1, 0x7f, 0xff, b'a', b'(', b'v'] {
                let mut c = b.clone();
                c[i] = v;
                let _ = decode(&c);
            }
        }
        assert_eq!(decode(b"x234567890123456"), Err(()));
    }

    #[test]
    fn big_endian_is_read() {
        // a method return to serial 1 carrying the u32 5
        let b: Vec<u8> = [
            b"B\x02\x01\x01".as_slice(),
            &4u32.to_be_bytes(), &3u32.to_be_bytes(), &15u32.to_be_bytes(),
            &[5, 1, b'u', 0], &1u32.to_be_bytes(),
            &[8, 1, b'g', 0, 1, b'u', 0],
            &[0],
            &5u32.to_be_bytes(),
        ]
        .concat();
        let (m, n) = decode(&b).unwrap().unwrap();
        assert_eq!((m.kind, m.reply_serial, m.body, n), (Kind::Return, 1, vec![Value::U32(5)], b.len()));
    }
}
