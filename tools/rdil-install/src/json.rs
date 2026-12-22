//! JSON, read whole, for Manifest.json's `"rdil"` (the tool is std only).

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Num(String),
    Str(String),
    Array(Vec<Value>),
    Object(Vec<(String, Value)>),
}

struct P<'a> {
    s: &'a [u8],
    i: usize,
}

impl P<'_> {
    fn ws(&mut self) {
        while self.s.get(self.i).is_some_and(|c| matches!(c, b' ' | b'\t' | b'\r' | b'\n')) {
            self.i += 1;
        }
    }

    fn err<T>(&self, what: &str) -> Result<T, String> {
        Err(format!("{what} at byte {}", self.i))
    }

    fn eat(&mut self, w: &[u8]) -> bool {
        if self.s[self.i..].starts_with(w) {
            self.i += w.len();
            true
        } else {
            false
        }
    }

    fn string(&mut self) -> Result<String, String> {
        self.i += 1;
        let mut out: Vec<u8> = Vec::new();
        loop {
            let Some(&c) = self.s.get(self.i) else { return self.err("a string is not closed") };
            self.i += 1;
            match c {
                b'"' => return String::from_utf8(out).or_else(|_| self.err("a string is not UTF-8")),
                b'\\' => {
                    let Some(&e) = self.s.get(self.i) else { return self.err("an escape at the end") };
                    self.i += 1;
                    let ch = match e {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => {
                            let hex = |p: &Self, at: usize| std::str::from_utf8(p.s.get(at..at + 4).unwrap_or_default()).ok().and_then(|h| u32::from_str_radix(h, 16).ok());
                            let Some(mut u) = hex(self, self.i) else { return self.err("a bad \\u escape") };
                            self.i += 4;
                            if (0xD800..0xDC00).contains(&u)
                                && self.s[self.i..].starts_with(b"\\u")
                                && let Some(lo) = hex(self, self.i + 2).filter(|l| (0xDC00..0xE000).contains(l))
                            {
                                u = 0x10000 + ((u - 0xD800) << 10) + (lo - 0xDC00);
                                self.i += 6;
                            }
                            char::from_u32(u).unwrap_or('\u{FFFD}')
                        }
                        _ => return self.err("an unknown escape"),
                    };
                    let mut b = [0u8; 4];
                    out.extend_from_slice(ch.encode_utf8(&mut b).as_bytes());
                }
                c if c < 0x20 => return self.err("a control character in a string"),
                c => out.push(c),
            }
        }
    }

    fn value(&mut self, depth: usize) -> Result<Value, String> {
        if depth > 256 {
            return self.err("nested too deep");
        }
        self.ws();
        match self.s.get(self.i) {
            None => self.err("a value was expected"),
            Some(b'"') => Ok(Value::Str(self.string()?)),
            Some(b'{') => {
                self.i += 1;
                let mut m = Vec::new();
                self.ws();
                if self.eat(b"}") {
                    return Ok(Value::Object(m));
                }
                loop {
                    self.ws();
                    if self.s.get(self.i) != Some(&b'"') {
                        return self.err("a member name was expected");
                    }
                    let k = self.string()?;
                    self.ws();
                    if !self.eat(b":") {
                        return self.err("':' was expected");
                    }
                    let v = self.value(depth + 1)?;
                    m.push((k, v));
                    self.ws();
                    if self.eat(b"}") {
                        return Ok(Value::Object(m));
                    }
                    if !self.eat(b",") {
                        return self.err("',' or '}' was expected");
                    }
                }
            }
            Some(b'[') => {
                self.i += 1;
                let mut a = Vec::new();
                self.ws();
                if self.eat(b"]") {
                    return Ok(Value::Array(a));
                }
                loop {
                    a.push(self.value(depth + 1)?);
                    self.ws();
                    if self.eat(b"]") {
                        return Ok(Value::Array(a));
                    }
                    if !self.eat(b",") {
                        return self.err("',' or ']' was expected");
                    }
                }
            }
            _ if self.eat(b"true") => Ok(Value::Bool(true)),
            _ if self.eat(b"false") => Ok(Value::Bool(false)),
            _ if self.eat(b"null") => Ok(Value::Null),
            _ => {
                let st = self.i;
                while self.s.get(self.i).is_some_and(|c| c.is_ascii_digit() || matches!(c, b'-' | b'+' | b'.' | b'e' | b'E')) {
                    self.i += 1;
                }
                if st == self.i {
                    return self.err("a value was expected");
                }
                Ok(Value::Num(String::from_utf8_lossy(&self.s[st..self.i]).into_owned()))
            }
        }
    }
}

pub fn parse(text: &str) -> Result<Value, String> {
    let mut p = P { s: text.as_bytes(), i: 0 };
    let v = p.value(0)?;
    p.ws();
    if p.i != p.s.len() {
        return p.err("text after the value");
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads() {
        let v = parse(r#" { "name": "Aé\"", "rdil": "1.0", "n": [1, -2.5e3, true, null, {}] } "#).unwrap();
        let Value::Object(m) = v else { panic!() };
        assert_eq!(m[0], ("name".into(), Value::Str("Aé\"".into())));
        assert_eq!(m[1].1, Value::Str("1.0".into()));
        assert!(parse("{").is_err());
        assert!(parse("{} x").is_err());
        assert!(parse("[1,]").is_err());
    }
}
