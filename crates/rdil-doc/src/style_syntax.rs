//! CSS syntax (<https://www.w3.org/TR/css-syntax-3/>): tokens, component values, rules and
//! declarations (DIL's dil_style_syntax). Nothing here knows what a selector or a property
//! means.

/// Blocks nested deeper than this are read flat, so that neither building nor dropping the
/// tree recurses without bound.
const MAX_DEPTH: u32 = 32;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum T {
    Ident,
    /// text: the name; children: the arguments
    Function,
    AtKeyword,
    /// id_hash: the text would be an identifier
    Hash,
    String,
    BadString,
    Url,
    BadUrl,
    /// text: the one character
    #[default]
    Delim,
    Number,
    Percentage,
    /// text: the unit, as written
    Dimension,
    Space,
    Cdo,
    Cdc,
    Colon,
    Semicolon,
    Comma,
    /// [] block
    Square,
    /// () block
    Paren,
    /// {} block
    Curly,
    CloseSquare,
    CloseParen,
    CloseCurly,
}

/// A component value: a token, or a block or function with what is inside it.
#[derive(Clone, Debug, Default)]
pub struct Value {
    pub kind: T,
    pub id_hash: bool,
    /// a numeric token written without '.' or exponent
    pub integer: bool,
    pub number: f32,
    pub text: String,
    /// a numeric token as written
    pub repr: String,
    pub children: Vec<Value>,
}

impl Value {
    pub fn delim(&self, c: char) -> bool {
        self.kind == T::Delim && self.text.len() == 1 && self.text.starts_with(c)
    }
}

#[derive(Debug, Default)]
pub struct Rule {
    pub at: bool,
    /// of an at-rule, lower-cased
    pub name: String,
    pub prelude: Vec<Value>,
    pub block: Option<Vec<Value>>,
}

#[derive(Debug)]
pub struct Declaration {
    /// lower-cased; a custom property keeps its case
    pub name: String,
    /// without the outer white space and "!important"
    pub value: Vec<Value>,
    pub important: bool,
}

fn is_newline(c: u8) -> bool {
    matches!(c, b'\n' | b'\r' | b'\x0c')
}

fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t') || is_newline(c)
}

fn is_name_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_' || c >= 0x80
}

fn is_name(c: u8) -> bool {
    is_name_start(c) || c.is_ascii_digit() || c == b'-'
}

fn put_char(out: &mut Vec<u8>, c: char) {
    out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
}

/// The input is a str and is only ever cut at ASCII, so nothing is lost here.
fn text_of(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

struct Tokenizer<'a> {
    input: &'a [u8],
    pos: usize,
}

impl Tokenizer<'_> {
    fn at(&self, ahead: usize) -> Option<u8> {
        self.input.get(self.pos + ahead).copied()
    }

    fn peek(&self) -> Option<u8> {
        self.at(0)
    }

    fn peek_is(&self, ahead: usize, test: impl Fn(u8) -> bool) -> bool {
        self.at(ahead).is_some_and(test)
    }

    fn valid_escape(&self, at: usize) -> bool {
        self.at(at) == Some(b'\\') && !self.peek_is(at + 1, is_newline)
    }

    fn starts_ident(&self, at: usize) -> bool {
        if self.at(at) == Some(b'-') {
            return self.peek_is(at + 1, is_name_start) || self.at(at + 1) == Some(b'-') || self.valid_escape(at + 1);
        }
        self.peek_is(at, is_name_start) || self.valid_escape(at)
    }

    fn starts_number(&self) -> bool {
        let digit = |i| self.peek_is(i, |c: u8| c.is_ascii_digit());
        match self.peek() {
            Some(b'+' | b'-') => digit(1) || (self.at(1) == Some(b'.') && digit(2)),
            Some(b'.') => digit(1),
            _ => digit(0),
        }
    }

    /// One newline, CRLF being one.
    fn newline(&mut self) {
        if self.peek() == Some(b'\r') && self.at(1) == Some(b'\n') {
            self.pos += 1;
        }
        self.pos += 1;
    }

    /// Past the backslash.
    fn escape(&mut self, out: &mut Vec<u8>) {
        let Some(c) = self.peek() else {
            put_char(out, '\u{FFFD}');
            return;
        };
        if c.is_ascii_hexdigit() {
            let mut cp = 0u32;
            for _ in 0..6 {
                let Some(d) = self.peek().and_then(|c| (c as char).to_digit(16)) else { break };
                cp = cp * 16 + d;
                self.pos += 1;
            }
            if self.peek_is(0, is_newline) {
                self.newline();
            } else if self.peek_is(0, is_space) {
                self.pos += 1;
            }
            put_char(out, char::from_u32(cp).filter(|&c| c != '\0').unwrap_or('\u{FFFD}'));
            return;
        }
        // Any other character, with all of its bytes.
        out.push(c);
        self.pos += 1;
        while let Some(c @ 0x80..0xC0) = self.peek() {
            out.push(c);
            self.pos += 1;
        }
    }

    fn name(&mut self) -> String {
        let mut out = Vec::new();
        loop {
            match self.peek() {
                Some(c) if is_name(c) => {
                    out.push(c);
                    self.pos += 1;
                }
                Some(0) => {
                    put_char(&mut out, '\u{FFFD}');
                    self.pos += 1;
                }
                _ if self.valid_escape(0) => {
                    self.pos += 1;
                    self.escape(&mut out);
                }
                _ => return text_of(out),
            }
        }
    }

    fn digits(&mut self) -> impl Iterator<Item = u8> + '_ {
        std::iter::from_fn(move || {
            let c = self.peek().filter(u8::is_ascii_digit)?;
            self.pos += 1;
            Some(c - b'0')
        })
    }

    fn numeric(&mut self, out: &mut Value) {
        let start = self.pos;
        let mut sign = 1.0f64;
        let mut value = 0.0f64;
        let mut integer = true;
        if let Some(c @ (b'+' | b'-')) = self.peek() {
            sign = if c == b'-' { -1.0 } else { 1.0 };
            self.pos += 1;
        }
        for d in self.digits() {
            value = value * 10.0 + f64::from(d);
        }
        if self.peek() == Some(b'.') && self.peek_is(1, |c| c.is_ascii_digit()) {
            integer = false;
            self.pos += 1;
            let mut scale = 0.1;
            for d in self.digits() {
                value += f64::from(d) * scale;
                scale *= 0.1;
            }
        }
        let digit_at = |i| self.peek_is(i, |c: u8| c.is_ascii_digit());
        if matches!(self.peek(), Some(b'e' | b'E'))
            && (digit_at(1) || (matches!(self.at(1), Some(b'+' | b'-')) && digit_at(2)))
        {
            integer = false;
            self.pos += 1;
            let mut exp_sign = 1;
            if let Some(c @ (b'+' | b'-')) = self.peek() {
                exp_sign = if c == b'-' { -1 } else { 1 };
                self.pos += 1;
            }
            let mut exp = 0i32;
            for d in self.digits() {
                if exp < 100 {
                    exp = exp * 10 + i32::from(d);
                }
            }
            value *= 10f64.powi(exp_sign * exp);
        }
        // Also an overflow to infinity.
        if !(value < 1e9) {
            value = 1e9;
        }
        out.number = (sign * value) as f32;
        out.integer = integer;
        out.repr = String::from_utf8_lossy(&self.input[start..self.pos]).into_owned();
        if self.starts_ident(0) {
            out.kind = T::Dimension;
            out.text = self.name();
        } else if self.peek() == Some(b'%') {
            out.kind = T::Percentage;
            self.pos += 1;
        } else {
            out.kind = T::Number;
        }
    }

    fn bad_url(&mut self, out: &mut Value) {
        out.kind = T::BadUrl;
        out.text.clear();
        while let Some(c) = self.peek() {
            if c == b')' {
                self.pos += 1;
                return;
            }
            if self.valid_escape(0) {
                self.pos += 1;
                self.escape(&mut Vec::new());
            } else {
                self.pos += 1;
            }
        }
    }

    fn url(&mut self, out: &mut Value) {
        out.kind = T::Url;
        let mut text = Vec::new();
        while self.peek_is(0, is_space) {
            self.pos += 1;
        }
        while let Some(c) = self.peek() {
            if c == b')' {
                self.pos += 1;
                break;
            }
            if is_space(c) {
                while self.peek_is(0, is_space) {
                    self.pos += 1;
                }
                match self.peek() {
                    None => break,
                    Some(b')') => {
                        self.pos += 1;
                        break;
                    }
                    _ => return self.bad_url(out),
                }
            }
            if matches!(c, b'"' | b'\'' | b'(' | 1..32 | 127) {
                return self.bad_url(out);
            }
            if c == b'\\' {
                if !self.valid_escape(0) {
                    return self.bad_url(out);
                }
                self.pos += 1;
                self.escape(&mut text);
                continue;
            }
            text.push(c);
            self.pos += 1;
        }
        out.text = text_of(text);
    }

    fn ident_like(&mut self, out: &mut Value) {
        out.text = self.name();
        if self.peek() != Some(b'(') {
            out.kind = T::Ident;
            return;
        }
        self.pos += 1;
        if out.text.eq_ignore_ascii_case("url") {
            let mut at = 0;
            while self.peek_is(at, is_space) {
                at += 1;
            }
            if !matches!(self.at(at), Some(b'"' | b'\'')) {
                out.text.clear();
                return self.url(out);
            }
        }
        out.kind = T::Function;
    }

    fn string(&mut self, out: &mut Value, quote: u8) {
        out.kind = T::String;
        let mut text = Vec::new();
        while let Some(c) = self.peek() {
            if c == quote {
                self.pos += 1;
                break;
            }
            if is_newline(c) {
                out.kind = T::BadString;
                return;
            }
            if c == b'\\' {
                self.pos += 1;
                if self.peek().is_none() {
                    break;
                }
                if self.peek_is(0, is_newline) {
                    self.newline();
                } else {
                    self.escape(&mut text);
                }
                continue;
            }
            text.push(c);
            self.pos += 1;
        }
        out.text = text_of(text);
    }

    /// None at the end of input.
    fn next(&mut self) -> Option<Value> {
        let mut out = Value::default();
        while self.input[self.pos..].starts_with(b"/*") {
            let body = self.pos + 2;
            self.pos = self.input[body..]
                .windows(2)
                .position(|w| w == b"*/")
                .map_or(self.input.len(), |i| body + i + 2);
        }
        let c = self.peek()?;

        if is_space(c) {
            while self.peek_is(0, is_space) {
                self.pos += 1;
            }
            out.kind = T::Space;
            return Some(out);
        }
        if c == b'"' || c == b'\'' {
            self.pos += 1;
            self.string(&mut out, c);
            return Some(out);
        }
        if c == b'#' {
            self.pos += 1;
            if self.peek_is(0, is_name) || self.valid_escape(0) {
                out.kind = T::Hash;
                out.id_hash = self.starts_ident(0);
                out.text = self.name();
            } else {
                out.text = "#".into();
            }
            return Some(out);
        }
        if self.starts_number() {
            self.numeric(&mut out);
            return Some(out);
        }
        if self.input[self.pos..].starts_with(b"-->") {
            self.pos += 3;
            out.kind = T::Cdc;
            return Some(out);
        }
        if self.starts_ident(0) {
            self.ident_like(&mut out);
            return Some(out);
        }
        if self.input[self.pos..].starts_with(b"<!--") {
            self.pos += 4;
            out.kind = T::Cdo;
            return Some(out);
        }
        if c == b'@' && self.starts_ident(1) {
            self.pos += 1;
            out.kind = T::AtKeyword;
            out.text = self.name();
            return Some(out);
        }
        self.pos += 1;
        out.kind = match c {
            b'(' => T::Paren,
            b')' => T::CloseParen,
            b'[' => T::Square,
            b']' => T::CloseSquare,
            b'{' => T::Curly,
            b'}' => T::CloseCurly,
            b',' => T::Comma,
            b':' => T::Colon,
            b';' => T::Semicolon,
            _ => {
                out.text = char::from(c).to_string();
                T::Delim
            }
        };
        Some(out)
    }
}

fn closer_of(open: T) -> Option<T> {
    match open {
        T::Function | T::Paren => Some(T::CloseParen),
        T::Square => Some(T::CloseSquare),
        T::Curly => Some(T::CloseCurly),
        _ => None,
    }
}

/// Reads into `out` until `close` (or the end of input).
fn read_until(tokens: &mut Tokenizer, close: Option<T>, depth: u32, out: &mut Vec<Value>) {
    while let Some(mut v) = tokens.next() {
        if Some(v.kind) == close {
            return;
        }
        if let Some(inner) = closer_of(v.kind)
            && depth < MAX_DEPTH
        {
            read_until(tokens, Some(inner), depth + 1, &mut v.children);
        }
        out.push(v);
    }
}

/// Everything as component values, comments gone.
pub fn parse_values(input: &str) -> Vec<Value> {
    let mut tokens = Tokenizer { input: input.as_bytes(), pos: 0 };
    let mut out = Vec::new();
    read_until(&mut tokens, None, 0, &mut out);
    out
}

/// The rules of a stylesheet, or of the block of a grouping rule.
pub fn parse_rules(values: &[Value], top_level: bool) -> Vec<Rule> {
    let mut out = Vec::new();
    let mut rest = values.iter().peekable();
    while let Some(first) = rest.peek() {
        if first.kind == T::Space || (top_level && matches!(first.kind, T::Cdo | T::Cdc)) {
            rest.next();
            continue;
        }
        let mut rule = Rule::default();
        if first.kind == T::AtKeyword {
            rule.at = true;
            rule.name = first.text.to_ascii_lowercase();
            rest.next();
        }
        for v in rest.by_ref() {
            if v.kind == T::Curly {
                rule.block = Some(v.children.clone());
                break;
            }
            if rule.at && v.kind == T::Semicolon {
                break;
            }
            rule.prelude.push(v.clone());
        }
        // A style rule that never reached its block is dropped.
        if rule.at || rule.block.is_some() {
            out.push(rule);
        }
    }
    out
}

/// The declarations of a style block or a style="" attribute.
pub fn parse_declarations(values: &[Value]) -> Vec<Declaration> {
    let mut out = Vec::new();
    let mut i = 0;
    let n = values.len();
    let space = |i: usize| values[i].kind == T::Space;
    while i < n {
        let first = &values[i];
        if first.kind == T::Space || first.kind == T::Semicolon {
            i += 1;
            continue;
        }
        let mut end = i;
        while end < n && values[end].kind != T::Semicolon {
            end += 1;
        }
        if first.kind == T::AtKeyword {
            // An at-rule ends at its block or at ';'.
            while i < end && values[i].kind != T::Curly {
                i += 1;
            }
            if i < end {
                i += 1;
            }
            continue;
        }
        let mut at = i + 1;
        while at < end && space(at) {
            at += 1;
        }
        if first.kind == T::Ident && at < end && values[at].kind == T::Colon {
            at += 1;
            let mut last = end;
            while at < last && space(at) {
                at += 1;
            }
            while last > at && space(last - 1) {
                last -= 1;
            }
            let name =
                if first.text.starts_with("--") { first.text.clone() } else { first.text.to_ascii_lowercase() };
            let mut important = false;
            // "! important" at the end, with any white space around the '!'.
            if last - at >= 2
                && values[last - 1].kind == T::Ident
                && values[last - 1].text.eq_ignore_ascii_case("important")
            {
                let mut bang = last - 1;
                while bang > at && space(bang - 1) {
                    bang -= 1;
                }
                if bang > at && values[bang - 1].delim('!') {
                    important = true;
                    last = bang - 1;
                    while last > at && space(last - 1) {
                        last -= 1;
                    }
                }
            }
            out.push(Declaration { name, value: values[at..last].to_vec(), important });
        }
        i = end;
    }
    out
}
