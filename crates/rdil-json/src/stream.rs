//! JSON, streamed (DIL's dil_json_stream.h / .cpp): text that arrives in pieces, or is too
//! big to hold, in three forms over one byte-at-a-time engine:
//!
//! - [`Parser`] (push): feed it bytes in any pieces; it calls a [`Handler`] for each thing
//!   it finds. Nothing is built.
//! - [`Reader`] (pull): [`Reader::next`] hands back one token at a time, NeedMore when the
//!   text so far runs out; [`Reader::skip`] steps over a whole value.
//! - [`ElementStream`]: each element of one array (named by a JSON Pointer), whole, as a
//!   Value, the moment it completes -- then forgotten. Or one value per line (ndjson).
//!
//! The rules are [`crate::parse_with`]'s exactly: a text it refuses is refused here at the
//! same line, column and offset, with the same message, however it was split.

use crate::{Error, Options, Value};
use std::collections::VecDeque;

/// What a [`Parser`] finds, in document order. Each returns whether to go on.
pub trait Handler {
    fn begin_object(&mut self) -> bool {
        true
    }
    fn end_object(&mut self) -> bool {
        true
    }
    fn begin_array(&mut self) -> bool {
        true
    }
    fn end_array(&mut self) -> bool {
        true
    }
    fn key(&mut self, _name: &str) -> bool {
        true
    }
    fn string(&mut self, _s: &str) -> bool {
        true
    }
    fn integer(&mut self, _i: i64) -> bool {
        true
    }
    fn number(&mut self, _d: f64) -> bool {
        true
    }
    fn boolean(&mut self, _b: bool) -> bool {
        true
    }
    fn null(&mut self) -> bool {
        true
    }
}

/// A handler that wants nothing.
pub struct Ignore;
impl Handler for Ignore {}

/// One event of the engine.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Ev {
    BeginObject,
    EndObject,
    BeginArray,
    EndArray,
    Key(String),
    Str(String),
    Int(i64),
    Num(f64),
    Bool(bool),
    Null,
}

fn deliver(h: &mut dyn Handler, e: &Ev) -> bool {
    match e {
        Ev::BeginObject => h.begin_object(),
        Ev::EndObject => h.end_object(),
        Ev::BeginArray => h.begin_array(),
        Ev::EndArray => h.end_array(),
        Ev::Key(k) => h.key(k),
        Ev::Str(s) => h.string(s),
        Ev::Int(i) => h.integer(*i),
        Ev::Num(d) => h.number(*d),
        Ev::Bool(b) => h.boolean(*b),
        Ev::Null => h.null(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ctx {
    /// the document's value (or the next of several)
    Top,
    Array,
    Object,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NumPh {
    Sign,
    Zero,
    Int,
    Dot,
    Frac,
    Exp,
    ExpSign,
    ExpDigits,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sk {
    /// space-skipping states: what the skip leads to
    Value,
    /// after '[' or '{': the close, or the first item
    First,
    /// after an item: ',' or the close (or, at the top, the end)
    After,
    /// after ',': trailing-comma close, or the next item
    Comma,
    /// in an object, before a name
    Key,
    /// after a name: ':'
    Colon,
    /// after the top value with nothing more allowed: only space
    Done,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum St {
    Skip(Sk),
    /// a '/' seen while skipping, comments on: the next byte says whether it is one
    Slash(Sk),
    LineComment(Sk),
    BlockComment(Sk),
    BlockStar(Sk),
    Str,
    Escape,
    /// \u's hex digits: (low half of a pair?, digits so far, value so far, high surrogate)
    Hex { low: bool, n: u8, cp: u32, high: u32 },
    /// after a high surrogate's four digits: a '\' then a 'u' must follow
    PairBackslash { high: u32 },
    PairU { high: u32 },
    Utf8 { need: u8, buf: [u8; 4], have: u8 },
    Num(NumPh),
    Lit { word: &'static [u8], at: u8 },
    /// the BOM's first bytes, at the very start
    Bom(u8),
    Failed,
}

pub(crate) struct Engine {
    opt: Options,
    multiple: bool,
    st: St,
    stack: Vec<Ctx>,
    /// the token being read: a string's text, a number's
    tok: Vec<u8>,
    /// where it started (offset; and line/column, for a comment)
    tok_at: usize,
    key: bool,
    comment_at: (usize, usize, usize),
    /// bytes consumed (after the BOM) and where the current line started
    offset: usize,
    line: usize,
    line_start: usize,
    values: usize,
    started: bool,
    error: Error,
    events: Vec<Ev>,
    /// the first bytes, while they may still be a byte order mark
    held: Vec<u8>,
}

const NO_ERROR: Error = Error { line: 0, column: 0, offset: 0, message: "" };

impl Engine {
    pub(crate) fn new(opt: Options, multiple: bool) -> Engine {
        Engine { opt, multiple, st: St::Bom(0), stack: Vec::new(), tok: Vec::new(), tok_at: 0, key: false, comment_at: (0, 0, 0), offset: 0, line: 1, line_start: 0, values: 0, started: false, error: NO_ERROR, events: Vec::new(), held: Vec::new() }
    }

    pub(crate) fn failed(&self) -> bool {
        !self.error.message.is_empty()
    }

    pub(crate) fn error(&self) -> &Error {
        &self.error
    }

    pub(crate) fn depth(&self) -> i32 {
        self.stack.iter().filter(|c| **c != Ctx::Top).count() as i32
    }

    pub(crate) fn values(&self) -> usize {
        self.values
    }

    pub(crate) fn offset(&self) -> usize {
        self.offset
    }

    pub(crate) fn take_events(&mut self) -> Vec<Ev> {
        std::mem::take(&mut self.events)
    }

    /// The handler said stop.
    pub(crate) fn stop(&mut self) {
        let at = self.offset;
        self.fail_at("stopped", at);
    }

    fn fail_at(&mut self, message: &'static str, at: usize) {
        // a token never spans a line but a comment, whose start is kept apart
        let column = if at >= self.line_start { at - self.line_start + 1 } else { 1 };
        self.error = Error { line: self.line, column, offset: at, message };
        self.st = St::Failed;
    }

    fn fail(&mut self, message: &'static str) {
        let at = self.offset;
        self.fail_at(message, at);
    }

    fn ctx(&self) -> Ctx {
        *self.stack.last().unwrap_or(&Ctx::Top)
    }

    /// A value is complete: what comes next depends on where it was.
    fn value_done(&mut self) {
        if self.ctx() == Ctx::Top {
            self.values += 1;
            self.st = St::Skip(if self.multiple { Sk::Value } else { Sk::Done });
        } else {
            self.st = St::Skip(Sk::After);
        }
    }

    fn emit(&mut self, e: Ev) {
        self.events.push(e);
    }

    /// The bytes. False once the text is wrong.
    pub(crate) fn feed(&mut self, mut data: &[u8]) -> bool {
        const BOM: [u8; 3] = [0xef, 0xbb, 0xbf];
        while let St::Bom(n) = self.st {
            let Some(&b) = data.first() else { return true };
            if b != BOM[n as usize] {
                // not a mark: what was held is text after all
                self.st = St::Skip(Sk::Value);
                let held = std::mem::take(&mut self.held);
                if !self.feed_bytes(&held) {
                    return false;
                }
                break;
            }
            data = &data[1..];
            if n == 2 {
                // the mark is not text: offsets count from after it
                self.held.clear();
                self.st = St::Skip(Sk::Value);
            } else {
                self.held.push(b);
                self.st = St::Bom(n + 1);
            }
        }
        self.feed_bytes(data)
    }

    fn feed_bytes(&mut self, data: &[u8]) -> bool {
        for &b in data {
            if self.failed() {
                return false;
            }
            self.byte(b);
            if self.failed() {
                return false;
            }
            self.offset += 1;
            if b == b'\n' {
                self.line += 1;
                self.line_start = self.offset;
            }
        }
        !self.failed()
    }

    /// Opens a container (DIL's deeper()).
    fn open(&mut self, object: bool) {
        let depth = self.depth() + 1;
        if depth > self.opt.max_depth {
            return self.fail("too deeply nested");
        }
        self.stack.push(if object { Ctx::Object } else { Ctx::Array });
        self.emit(if object { Ev::BeginObject } else { Ev::BeginArray });
        self.st = St::Skip(Sk::First);
    }

    fn close(&mut self) {
        let c = self.stack.pop().unwrap_or(Ctx::Top);
        self.emit(if c == Ctx::Object { Ev::EndObject } else { Ev::EndArray });
        self.value_done();
    }

    /// The first byte of a value.
    fn begin_value(&mut self, b: u8) {
        self.tok_at = self.offset;
        self.started = true;
        match b {
            b'{' => self.open(true),
            b'[' => self.open(false),
            b'"' => {
                self.tok.clear();
                self.key = false;
                self.st = St::Str;
            }
            b't' => self.st = St::Lit { word: b"true", at: 1 },
            b'f' => self.st = St::Lit { word: b"false", at: 1 },
            b'n' => self.st = St::Lit { word: b"null", at: 1 },
            b'-' => {
                self.tok.clear();
                self.tok.push(b);
                self.st = St::Num(NumPh::Sign);
            }
            b'0' => {
                self.tok.clear();
                self.tok.push(b);
                self.st = St::Num(NumPh::Zero);
            }
            b'1'..=b'9' => {
                self.tok.clear();
                self.tok.push(b);
                self.st = St::Num(NumPh::Int);
            }
            _ => self.fail("not a number"),
        }
    }

    fn end_number(&mut self) {
        let text = std::str::from_utf8(&self.tok).unwrap_or("0");
        let whole = !self.tok.iter().any(|c| matches!(c, b'.' | b'e' | b'E'));
        let ev = match (whole, text.parse::<i64>()) {
            (true, Ok(i)) => Ev::Int(i),
            _ => Ev::Num(rdil_sys::parse_f64(text).unwrap_or(0.0)),
        };
        self.emit(ev);
        self.value_done();
    }

    fn end_string(&mut self) {
        let s = String::from_utf8(std::mem::take(&mut self.tok)).unwrap_or_default();
        if self.key {
            self.emit(Ev::Key(s));
            self.st = St::Skip(Sk::Colon);
        } else {
            self.emit(Ev::Str(s));
            self.value_done();
        }
    }

    fn push_cp(&mut self, cp: u32) {
        let c = char::from_u32(cp).unwrap_or('\u{fffd}');
        let mut b = [0u8; 4];
        self.tok.extend_from_slice(c.encode_utf8(&mut b).as_bytes());
    }

    /// What a space-skipping state does with a byte that is not space.
    fn skipped(&mut self, sk: Sk, b: u8) {
        match sk {
            Sk::Value => self.begin_value(b),
            Sk::First => {
                let close = if self.ctx() == Ctx::Object { b'}' } else { b']' };
                if b == close {
                    self.close();
                } else if self.ctx() == Ctx::Object {
                    self.skipped(Sk::Key, b);
                } else {
                    self.begin_value(b);
                }
            }
            Sk::After => {
                let (close, wanted) = if self.ctx() == Ctx::Object { (b'}', "expected ',' or '}'") } else { (b']', "expected ',' or ']'") };
                if b == b',' {
                    self.st = St::Skip(Sk::Comma);
                } else if b == close {
                    self.close();
                } else {
                    self.fail(wanted);
                }
            }
            Sk::Comma => {
                let close = if self.ctx() == Ctx::Object { b'}' } else { b']' };
                if b == close && self.opt.trailing_commas {
                    self.close();
                } else if self.ctx() == Ctx::Object {
                    self.skipped(Sk::Key, b);
                } else {
                    self.begin_value(b);
                }
            }
            Sk::Key => {
                if b != b'"' {
                    return self.fail("a member's name must be a string");
                }
                self.tok.clear();
                self.key = true;
                self.tok_at = self.offset;
                self.st = St::Str;
            }
            Sk::Colon => {
                if b != b':' {
                    return self.fail("expected ':' after a member's name");
                }
                self.st = St::Skip(Sk::Value);
            }
            Sk::Done => self.fail("there is more text after the value"),
        }
    }

    fn byte(&mut self, b: u8) {
        match self.st.clone() {
            St::Failed => {}
            St::Bom(_) => {}
            St::Skip(sk) => {
                if matches!(b, b' ' | b'\t' | b'\n' | b'\r') {
                    return;
                }
                if b == b'/' && self.opt.comments {
                    self.comment_at = (self.offset, self.line, self.offset - self.line_start + 1);
                    self.st = St::Slash(sk);
                    return;
                }
                self.skipped(sk, b);
            }
            St::Slash(sk) => match b {
                b'/' => self.st = St::LineComment(sk),
                b'*' => self.st = St::BlockComment(sk),
                _ => {
                    // not a comment: the '/' is a byte of whatever comes, then this one
                    self.st = St::Skip(sk);
                    let here = self.offset;
                    self.offset = self.comment_at.0;
                    self.skipped(sk, b'/');
                    if self.failed() {
                        return;
                    }
                    self.offset = here;
                    self.byte(b);
                }
            },
            St::LineComment(sk) => {
                if b == b'\n' {
                    self.st = St::Skip(sk);
                }
            }
            St::BlockComment(sk) => {
                if b == b'*' {
                    self.st = St::BlockStar(sk);
                }
            }
            St::BlockStar(sk) => {
                self.st = match b {
                    b'/' => St::Skip(sk),
                    b'*' => St::BlockStar(sk),
                    _ => St::BlockComment(sk),
                };
            }
            St::Str => match b {
                b'"' => self.end_string(),
                b'\\' => self.st = St::Escape,
                0..0x20 => self.fail("a control character in a string must be escaped"),
                0x20..0x80 => self.tok.push(b),
                _ => {
                    let need = if b & 0xe0 == 0xc0 {
                        2
                    } else if b & 0xf0 == 0xe0 {
                        3
                    } else if b & 0xf8 == 0xf0 {
                        4
                    } else {
                        return self.fail("a string is not valid UTF-8");
                    };
                    self.tok_at = self.offset;
                    self.st = St::Utf8 { need, buf: [b, 0, 0, 0], have: 1 };
                }
            },
            St::Utf8 { need, mut buf, have } => {
                buf[have as usize] = b;
                let have = have + 1;
                if have < need {
                    self.st = St::Utf8 { need, buf, have };
                    return;
                }
                match std::str::from_utf8(&buf[..need as usize]) {
                    Ok(s) => {
                        self.tok.extend_from_slice(s.as_bytes());
                        self.st = St::Str;
                    }
                    Err(_) => {
                        let at = self.tok_at;
                        self.fail_at("a string is not valid UTF-8", at);
                    }
                }
            }
            St::Escape => {
                let c = match b {
                    b'"' => '"',
                    b'\\' => '\\',
                    b'/' => '/',
                    b'b' => '\u{8}',
                    b'f' => '\u{c}',
                    b'n' => '\n',
                    b'r' => '\r',
                    b't' => '\t',
                    b'u' => {
                        self.tok_at = self.offset + 1;
                        self.st = St::Hex { low: false, n: 0, cp: 0, high: 0 };
                        return;
                    }
                    _ => {
                        let at = self.offset - 1;
                        return self.fail_at("unknown escape", at);
                    }
                };
                let mut tmp = [0u8; 4];
                self.tok.extend_from_slice(c.encode_utf8(&mut tmp).as_bytes());
                self.st = St::Str;
            }
            St::Hex { low, n, cp, high } => {
                let Some(d) = (b as char).to_digit(16) else {
                    let at = self.tok_at;
                    return self.fail_at("a \\u escape needs four hex digits", at);
                };
                let cp = (cp << 4) | d;
                if n < 3 {
                    self.st = St::Hex { low, n: n + 1, cp, high };
                    return;
                }
                if low {
                    if !(0xdc00..=0xdfff).contains(&cp) {
                        let at = self.offset + 1;
                        return self.fail_at("a high surrogate followed by something that is not a low one", at);
                    }
                    self.push_cp(0x10000 + ((high - 0xd800) << 10) + (cp - 0xdc00));
                    self.st = St::Str;
                } else if (0xd800..=0xdbff).contains(&cp) {
                    self.tok_at = self.offset + 1;
                    self.st = St::PairBackslash { high: cp };
                } else if (0xdc00..=0xdfff).contains(&cp) {
                    let at = self.offset + 1;
                    self.fail_at("a low surrogate with no high surrogate before it", at);
                } else {
                    self.push_cp(cp);
                    self.st = St::Str;
                }
            }
            St::PairBackslash { high } => {
                if b != b'\\' {
                    let at = self.tok_at;
                    return self.fail_at("a high surrogate with no low surrogate after it", at);
                }
                self.st = St::PairU { high };
            }
            St::PairU { high } => {
                if b != b'u' {
                    let at = self.tok_at;
                    return self.fail_at("a high surrogate with no low surrogate after it", at);
                }
                self.tok_at = self.offset + 1;
                self.st = St::Hex { low: true, n: 0, cp: 0, high };
            }
            St::Num(ph) => {
                let next = match (ph, b) {
                    (NumPh::Sign, b'0') => Some(NumPh::Zero),
                    (NumPh::Sign, b'1'..=b'9') => Some(NumPh::Int),
                    (NumPh::Sign, _) => {
                        let at = self.tok_at;
                        return self.fail_at("not a number", at);
                    }
                    (NumPh::Zero, b'.') | (NumPh::Int, b'.') => Some(NumPh::Dot),
                    (NumPh::Zero | NumPh::Int | NumPh::Frac, b'e' | b'E') => Some(NumPh::Exp),
                    (NumPh::Int, b'0'..=b'9') => Some(NumPh::Int),
                    (NumPh::Dot | NumPh::Frac, b'0'..=b'9') => Some(NumPh::Frac),
                    (NumPh::Dot, _) => return self.fail("a decimal point with no digits after it"),
                    (NumPh::Exp, b'+' | b'-') => Some(NumPh::ExpSign),
                    (NumPh::Exp | NumPh::ExpSign | NumPh::ExpDigits, b'0'..=b'9') => Some(NumPh::ExpDigits),
                    (NumPh::Exp | NumPh::ExpSign, _) => return self.fail("an exponent with no digits after it"),
                    _ => None,
                };
                match next {
                    Some(n) => {
                        self.tok.push(b);
                        self.st = St::Num(n);
                    }
                    None => {
                        // the number ended before this byte: it belongs to what follows
                        self.end_number();
                        if !self.failed() {
                            self.byte(b);
                        }
                    }
                }
            }
            St::Lit { word, at } => {
                if b != word[at as usize] {
                    let start = self.tok_at;
                    return self.fail_at("not a value", start);
                }
                if (at as usize) + 1 < word.len() {
                    self.st = St::Lit { word, at: at + 1 };
                    return;
                }
                self.emit(match word {
                    b"true" => Ev::Bool(true),
                    b"false" => Ev::Bool(false),
                    _ => Ev::Null,
                });
                self.value_done();
            }
        }
    }

    /// There are no more bytes: true when what came was whole.
    pub(crate) fn finish(&mut self) -> bool {
        if self.failed() {
            return false;
        }
        if let St::Bom(_) = self.st {
            // fewer bytes than a mark: they are the text
            let held = std::mem::take(&mut self.held);
            self.st = St::Skip(Sk::Value);
            if !self.feed_bytes(&held) {
                return false;
            }
        }
        let end = self.offset;
        match self.st.clone() {
            St::Failed => {}
            St::Bom(_) => {}
            St::Skip(sk) => self.eof(sk),
            St::Slash(sk) => {
                // a lone '/' at the end is a byte of whatever comes
                self.st = St::Skip(sk);
                self.offset = self.comment_at.0;
                self.skipped(sk, b'/');
                if !self.failed() {
                    self.offset = end;
                    let st = self.st.clone();
                    if let St::Skip(s2) = st {
                        self.eof(s2);
                    }
                }
            }
            St::LineComment(sk) => self.eof(sk),
            St::BlockComment(_) | St::BlockStar(_) => {
                let (at, line, column) = self.comment_at;
                self.error = Error { line, column, offset: at, message: "unterminated comment" };
                self.st = St::Failed;
            }
            St::Str | St::Escape => self.fail("unterminated string"),
            St::Utf8 { .. } => {
                let at = self.tok_at;
                self.fail_at("a string is not valid UTF-8", at);
            }
            St::Hex { .. } => {
                let at = self.tok_at;
                self.fail_at("a \\u escape needs four hex digits", at);
            }
            St::PairBackslash { .. } | St::PairU { .. } => {
                let at = self.tok_at;
                self.fail_at("a high surrogate with no low surrogate after it", at);
            }
            St::Num(ph) => match ph {
                NumPh::Sign => {
                    let at = self.tok_at;
                    self.fail_at("not a number", at);
                }
                NumPh::Dot => self.fail("a decimal point with no digits after it"),
                NumPh::Exp | NumPh::ExpSign => self.fail("an exponent with no digits after it"),
                _ => {
                    self.end_number();
                    if let St::Skip(sk) = self.st.clone() {
                        self.eof(sk);
                    }
                }
            },
            St::Lit { .. } => {
                let at = self.tok_at;
                self.fail_at("not a value", at);
            }
        }
        !self.failed()
    }

    /// The end of the text in a space-skipping state.
    fn eof(&mut self, sk: Sk) {
        match sk {
            Sk::Done => {}
            Sk::Value if self.ctx() == Ctx::Top && self.multiple && self.started => {}
            Sk::Value if self.ctx() == Ctx::Top && self.multiple => {}
            Sk::Value => self.fail("the text ended where a value was expected"),
            Sk::First | Sk::Comma => {
                if self.ctx() == Ctx::Object {
                    self.fail("a member's name must be a string")
                } else {
                    self.fail("the text ended where a value was expected")
                }
            }
            Sk::Key => self.fail("a member's name must be a string"),
            Sk::Colon => self.fail("expected ':' after a member's name"),
            Sk::After => self.fail(if self.ctx() == Ctx::Object { "expected ',' or '}'" } else { "expected ',' or ']'" }),
        }
    }
}

//-----------------------------------------------------------------------------
// Push
//-----------------------------------------------------------------------------

/// Bytes in, [`Handler`] calls out.
pub struct Parser<'h> {
    e: Engine,
    h: &'h mut dyn Handler,
}

impl<'h> Parser<'h> {
    /// `multiple` accepts one value after another (newline-delimited JSON).
    pub fn new(h: &'h mut dyn Handler, options: Options, multiple: bool) -> Parser<'h> {
        Parser { e: Engine::new(options, multiple), h }
    }

    fn drain(&mut self) -> bool {
        for ev in self.e.take_events() {
            if !deliver(self.h, &ev) {
                self.e.stop();
                return false;
            }
        }
        true
    }

    /// The next bytes. False once the text is wrong, or the handler said stop.
    pub fn feed(&mut self, data: &[u8]) -> bool {
        for chunk in data.chunks(4096) {
            for &b in chunk {
                let ok = self.e.feed(&[b]);
                if !self.drain() {
                    return false;
                }
                if !ok {
                    return false;
                }
            }
        }
        !self.e.failed()
    }

    /// There are no more bytes: true when what came was whole.
    pub fn finish(&mut self) -> bool {
        let ok = self.e.finish();
        if !self.drain() {
            return false;
        }
        ok
    }

    pub fn error(&self) -> &Error {
        self.e.error()
    }

    pub fn failed(&self) -> bool {
        self.e.failed()
    }

    /// Objects and arrays open now.
    pub fn depth(&self) -> i32 {
        self.e.depth()
    }

    /// Complete top-level values so far.
    pub fn values(&self) -> usize {
        self.e.values()
    }

    /// Where the next byte will be.
    pub fn offset(&self) -> usize {
        self.e.offset()
    }
}

//-----------------------------------------------------------------------------
// Pull
//-----------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    BeginObject,
    EndObject,
    BeginArray,
    EndArray,
    Key,
    String,
    Int,
    Double,
    Bool,
    Null,
    End,
    NeedMore,
    Bad,
}

/// "begin-object", "key", ...
pub fn token_name(k: TokenKind) -> &'static str {
    match k {
        TokenKind::BeginObject => "begin-object",
        TokenKind::EndObject => "end-object",
        TokenKind::BeginArray => "begin-array",
        TokenKind::EndArray => "end-array",
        TokenKind::Key => "key",
        TokenKind::String => "string",
        TokenKind::Int => "int",
        TokenKind::Double => "double",
        TokenKind::Bool => "bool",
        TokenKind::Null => "null",
        TokenKind::End => "end",
        TokenKind::NeedMore => "need-more",
        TokenKind::Bad => "bad",
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub text: String,
    pub i: i64,
    pub d: f64,
    pub b: bool,
}

impl Default for Token {
    fn default() -> Self {
        Token { kind: TokenKind::NeedMore, text: String::new(), i: 0, d: 0.0, b: false }
    }
}

impl Token {
    pub fn is_value_start(&self) -> bool {
        matches!(self.kind, TokenKind::BeginObject | TokenKind::BeginArray | TokenKind::String | TokenKind::Int | TokenKind::Double | TokenKind::Bool | TokenKind::Null)
    }
}

fn token_of(e: Ev) -> Token {
    let mut t = Token::default();
    match e {
        Ev::BeginObject => t.kind = TokenKind::BeginObject,
        Ev::EndObject => t.kind = TokenKind::EndObject,
        Ev::BeginArray => t.kind = TokenKind::BeginArray,
        Ev::EndArray => t.kind = TokenKind::EndArray,
        Ev::Key(k) => {
            t.kind = TokenKind::Key;
            t.text = k;
        }
        Ev::Str(s) => {
            t.kind = TokenKind::String;
            t.text = s;
        }
        Ev::Int(i) => {
            t.kind = TokenKind::Int;
            t.i = i;
            t.d = i as f64;
        }
        Ev::Num(d) => {
            t.kind = TokenKind::Double;
            t.d = d;
        }
        Ev::Bool(b) => {
            t.kind = TokenKind::Bool;
            t.b = b;
        }
        Ev::Null => t.kind = TokenKind::Null,
    }
    t
}

/// Builds a Value from tokens (what read_value and ElementStream use).
#[derive(Default)]
struct Builder {
    stack: Vec<(Value, Option<String>)>,
    key: Option<String>,
}

impl Builder {
    /// Takes a token; Some(value) when a whole value is done.
    fn take(&mut self, e: Ev) -> Option<Value> {
        let v = match e {
            Ev::BeginObject => {
                self.stack.push((crate::object(), self.key.take()));
                return None;
            }
            Ev::BeginArray => {
                self.stack.push((crate::array(), self.key.take()));
                return None;
            }
            Ev::EndObject | Ev::EndArray => {
                let (v, k) = self.stack.pop()?;
                self.key = k;
                v
            }
            Ev::Key(k) => {
                self.key = Some(k);
                return None;
            }
            Ev::Str(s) => Value::String(s),
            Ev::Int(i) => Value::Int(i),
            Ev::Num(d) => Value::Double(d),
            Ev::Bool(b) => Value::Bool(b),
            Ev::Null => Value::Null,
        };
        match self.stack.last_mut() {
            None => Some(v),
            Some((parent, _)) => {
                match self.key.take() {
                    Some(k) => {
                        parent.set(&k, v);
                    }
                    None => {
                        parent.push(v);
                    }
                }
                None
            }
        }
    }
}

/// Tokens one at a time, from text given whole or a piece at a time.
pub struct Reader {
    e: Engine,
    queue: VecDeque<Ev>,
    closed: bool,
    token: Token,
    /// skip(): how deep the value being skipped still goes
    skipping: i32,
    /// read_value(): the value being built across appends
    building: Option<(Builder, TokenKind)>,
    /// skip() after a key whose value had not come yet: skip it when it does
    skip_value: bool,
    depth: i32,
}

impl Reader {
    /// Empty, waiting for append(); close() says the text is all there.
    pub fn new(options: Options, multiple: bool) -> Reader {
        Reader { e: Engine::new(options, multiple), queue: VecDeque::new(), closed: false, token: Token::default(), skipping: 0, building: None, skip_value: false, depth: 0 }
    }

    /// All of it at once.
    pub fn of(text: &str) -> Reader {
        let mut r = Reader::new(Options::default(), false);
        r.append(text.as_bytes());
        r.close();
        r
    }

    pub fn append(&mut self, data: &[u8]) {
        self.e.feed(data);
        self.queue.extend(self.e.take_events());
    }

    pub fn close(&mut self) {
        self.closed = true;
        self.e.finish();
        self.queue.extend(self.e.take_events());
    }

    fn raw_next(&mut self) -> Token {
        if let Some(ev) = self.queue.pop_front() {
            let t = token_of(ev);
            match t.kind {
                TokenKind::BeginObject | TokenKind::BeginArray => self.depth += 1,
                TokenKind::EndObject | TokenKind::EndArray => self.depth -= 1,
                _ => {}
            }
            return t;
        }
        let kind = if self.e.failed() {
            TokenKind::Bad
        } else if self.closed {
            TokenKind::End
        } else {
            TokenKind::NeedMore
        };
        Token { kind, ..Token::default() }
    }

    /// Runs a pending skip as far as the text goes; Some(token) when it ran out first.
    fn run_skip(&mut self) -> Option<Token> {
        if self.skip_value {
            let t = self.raw_next();
            match t.kind {
                TokenKind::NeedMore | TokenKind::End | TokenKind::Bad => return Some(t),
                TokenKind::BeginObject | TokenKind::BeginArray => self.skipping = 1,
                _ => {}
            }
            self.skip_value = false;
        }
        while self.skipping > 0 {
            let t = self.raw_next();
            match t.kind {
                TokenKind::NeedMore | TokenKind::End | TokenKind::Bad => return Some(t),
                TokenKind::BeginObject | TokenKind::BeginArray => self.skipping += 1,
                TokenKind::EndObject | TokenKind::EndArray => self.skipping -= 1,
                _ => {}
            }
        }
        None
    }

    /// The next token (finishing a skip that ran out of text first). End after the last,
    /// and again; Bad, and again, once the text is wrong; NeedMore when more may come.
    pub fn next(&mut self) -> &Token {
        self.token = match self.run_skip() {
            Some(t) => t,
            None => self.raw_next(),
        };
        &self.token
    }

    /// Steps over the value the last token began (a key's value, after a key). The rest
    /// happens in the next() calls that follow when the text runs out. False only for Bad.
    pub fn skip(&mut self) -> bool {
        match self.token.kind {
            TokenKind::Bad => return false,
            TokenKind::BeginObject | TokenKind::BeginArray => self.skipping = 1,
            TokenKind::Key => self.skip_value = true,
            _ => return true,
        }
        match self.run_skip() {
            Some(t) if t.kind == TokenKind::Bad => {
                self.token = t;
                false
            }
            Some(t) => {
                // ran out: put it back for next() to say
                if t.kind == TokenKind::NeedMore || t.kind == TokenKind::End {
                    return true;
                }
                true
            }
            None => true,
        }
    }

    /// The whole value the next token begins, built, and the kind of that first token.
    pub fn read_value(&mut self, out: &mut Value) -> TokenKind {
        loop {
            let t = self.raw_next();
            let ev = match t.kind {
                TokenKind::NeedMore | TokenKind::End | TokenKind::Bad => return t.kind,
                _ => token_ev(&t),
            };
            match self.building.as_mut() {
                None => {
                    if !t.is_value_start() {
                        self.token = t.clone();
                        return t.kind;
                    }
                    let mut b = Builder::default();
                    if let Some(v) = b.take(ev) {
                        *out = v;
                        return t.kind;
                    }
                    self.building = Some((b, t.kind));
                }
                Some((b, first)) => {
                    let first = *first;
                    if let Some(v) = b.take(ev) {
                        *out = v;
                        self.building = None;
                        return first;
                    }
                }
            }
        }
    }

    pub fn error(&self) -> &Error {
        self.e.error()
    }

    pub fn depth(&self) -> i32 {
        self.depth
    }
}

fn token_ev(t: &Token) -> Ev {
    match t.kind {
        TokenKind::BeginObject => Ev::BeginObject,
        TokenKind::EndObject => Ev::EndObject,
        TokenKind::BeginArray => Ev::BeginArray,
        TokenKind::EndArray => Ev::EndArray,
        TokenKind::Key => Ev::Key(t.text.clone()),
        TokenKind::String => Ev::Str(t.text.clone()),
        TokenKind::Int => Ev::Int(t.i),
        TokenKind::Double => Ev::Num(t.d),
        TokenKind::Bool => Ev::Bool(t.b),
        _ => Ev::Null,
    }
}

//-----------------------------------------------------------------------------
// Element at a time
//-----------------------------------------------------------------------------

/// Called with each element; false stops.
pub type Each<'a> = Box<dyn FnMut(Value) -> bool + Send + 'a>;

/// One step of where the engine is, for matching a pointer.
#[derive(Clone, Debug)]
enum Step {
    Object { key: String },
    Array { index: usize },
}

/// Each element of one array, whole, as it completes.
pub struct ElementStream<'a> {
    e: Engine,
    each: Each<'a>,
    /// the pointer's parts ("/a/0" -> ["a", "0"]); None for ndjson
    pointer: Option<Vec<String>>,
    path: Vec<Step>,
    /// how deep the named array is open (path length when it opened), when it is
    in_target: Option<usize>,
    building: Option<Builder>,
    count: usize,
    found: bool,
}

fn parse_pointer(p: &str) -> Vec<String> {
    if p.is_empty() {
        return Vec::new();
    }
    p.split('/').skip(1).map(|s| s.replace("~1", "/").replace("~0", "~")).collect()
}

impl<'a> ElementStream<'a> {
    /// `pointer` is RFC 6901 ("" the document itself).
    pub fn new(pointer: &str, each: impl FnMut(Value) -> bool + Send + 'a, options: Options) -> ElementStream<'a> {
        ElementStream { e: Engine::new(options, false), each: Box::new(each), pointer: Some(parse_pointer(pointer)), path: Vec::new(), in_target: None, building: None, count: 0, found: false }
    }

    /// Newline-delimited JSON: one whole value after another.
    pub fn ndjson(each: impl FnMut(Value) -> bool + Send + 'a, options: Options) -> ElementStream<'a> {
        ElementStream { e: Engine::new(options, true), each: Box::new(each), pointer: None, path: Vec::new(), in_target: None, building: None, count: 0, found: false }
    }

    /// Whether the path now is the pointer's.
    fn at_pointer(&self) -> bool {
        let Some(p) = &self.pointer else { return false };
        p.len() == self.path.len()
            && p.iter().zip(&self.path).all(|(want, step)| match step {
                Step::Object { key } => key == want,
                Step::Array { index } => want.parse::<usize>().ok() == Some(*index),
            })
    }

    fn give(&mut self, v: Value) -> bool {
        self.count += 1;
        (self.each)(v)
    }

    fn handle(&mut self, ev: Ev) -> bool {
        // building an element: everything goes to the builder
        if let Some(b) = self.building.as_mut() {
            return match b.take(ev) {
                Some(v) => {
                    self.building = None;
                    self.give(v)
                }
                None => true,
            };
        }
        if self.pointer.is_none() {
            // ndjson: every top-level value
            let mut b = Builder::default();
            return match b.take(ev) {
                Some(v) => self.give(v),
                None => {
                    self.building = Some(b);
                    true
                }
            };
        }
        match &ev {
            Ev::Key(k) => {
                if let Some(Step::Object { key }) = self.path.last_mut() {
                    *key = k.clone();
                }
                return true;
            }
            Ev::EndObject | Ev::EndArray => {
                if self.in_target == Some(self.path.len()) {
                    self.in_target = None;
                }
                self.path.pop();
                return true;
            }
            _ => {}
        }
        // a value starts here: an item of the container it is in
        if let Some(Step::Array { index }) = self.path.last_mut() {
            *index = index.wrapping_add(1);
        }
        if self.in_target == Some(self.path.len()) {
            let mut b = Builder::default();
            return match b.take(ev) {
                Some(v) => self.give(v),
                None => {
                    self.building = Some(b);
                    true
                }
            };
        }
        let here = self.at_pointer();
        match ev {
            Ev::BeginArray => {
                self.path.push(Step::Array { index: usize::MAX });
                if here {
                    self.found = true;
                    self.in_target = Some(self.path.len());
                }
            }
            Ev::BeginObject => self.path.push(Step::Object { key: String::new() }),
            _ => {}
        }
        true
    }

    fn pump(&mut self) -> bool {
        for ev in self.e.take_events() {
            if !self.handle(ev) {
                self.e.stop();
                return false;
            }
        }
        true
    }

    pub fn feed(&mut self, data: &[u8]) -> bool {
        for chunk in data.chunks(1024) {
            let ok = self.e.feed(chunk);
            if !self.pump() || !ok {
                return false;
            }
        }
        !self.e.failed()
    }

    pub fn finish(&mut self) -> bool {
        let ok = self.e.finish();
        if !self.pump() {
            return false;
        }
        ok
    }

    pub fn error(&self) -> &Error {
        self.e.error()
    }

    pub fn failed(&self) -> bool {
        self.e.failed()
    }

    pub fn elements(&self) -> usize {
        self.count
    }

    pub fn found(&self) -> bool {
        self.found
    }
}
