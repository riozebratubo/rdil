//! The HTML tokenizer: HTML standard 13.2.5 (DIL's dil_html_token.cpp). The states are
//! written as functions that run to the end of a token rather than as one state per case,
//! so names here are of constructs; what each does with every character, and at the end of
//! the input, is the standard's.

use crate::html_dom::Attr;
use crate::html_entities::{ENTITIES, NAMES};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Tok {
    Doctype,
    StartTag,
    EndTag,
    Comment,
    /// A run of tab, LF, FF and space.
    Space,
    /// A run of anything else.
    Text,
    /// One U+0000 in data.
    Null,
    #[default]
    Eof,
}

#[derive(Debug, Default)]
pub(crate) struct Token {
    pub ty: Tok,
    pub self_closing: bool,
    pub force_quirks: bool,
    /// Tag or doctype name.
    pub name: String,
    /// Text or comment.
    pub data: String,
    pub public_id: Option<String>,
    pub system_id: Option<String>,
    pub attrs: Vec<Attr>,
}

impl Token {
    pub fn end_tag(name: &str) -> Self {
        Token { ty: Tok::EndTag, name: name.to_owned(), ..Token::default() }
    }
}

/// The states the tree builder switches the tokenizer into.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Content {
    #[default]
    Data,
    Rcdata,
    Rawtext,
    ScriptData,
    Plaintext,
}

fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | 0x0C | b'\r')
}

fn push_replacing_nul(out: &mut String, s: &str) {
    for (i, part) in s.split('\0').enumerate() {
        if i > 0 {
            out.push('\u{FFFD}');
        }
        out.push_str(part);
    }
}

fn lowered(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    push_replacing_nul(&mut out, s);
    out.make_ascii_lowercase();
    out
}

fn entity_name(at: u16, len: u8) -> &'static [u8] {
    &NAMES.as_bytes()[usize::from(at)..usize::from(at) + usize::from(len)]
}

fn find_entity(name: &[u8]) -> Option<(u16, u8, u32, u16)> {
    let at = ENTITIES.binary_search_by(|e| entity_name(e.0, e.1).cmp(name)).ok()?;
    Some(ENTITIES[at])
}

#[derive(Debug)]
pub(crate) struct Tokenizer<'a> {
    /// preprocess()ed input.
    input: &'a str,
    pos: usize,
    content: Content,
    /// Whether "<![CDATA[" opens a section: only in foreign content.
    pub cdata: bool,
    in_cdata: bool,
    /// 0 plain, 1 escaped, 2 double escaped.
    script_state: u8,
    last_start: String,
}

impl<'a> Tokenizer<'a> {
    pub fn new(input: &'a str) -> Self {
        Tokenizer {
            input,
            pos: 0,
            content: Content::Data,
            cdata: false,
            in_cdata: false,
            script_state: 0,
            last_start: String::new(),
        }
    }

    /// Applies from the next token; `end_tag` is the element whose end tag leaves the state
    /// again.
    pub fn set_content(&mut self, content: Content, end_tag: &str) {
        self.content = content;
        end_tag.clone_into(&mut self.last_start);
    }

    fn peek_at(&self, ahead: usize) -> Option<u8> {
        self.input.as_bytes().get(self.pos + ahead).copied()
    }

    fn peek(&self) -> Option<u8> {
        self.peek_at(0)
    }

    fn rest(&self) -> &'a [u8] {
        &self.input.as_bytes()[self.pos.min(self.input.len())..]
    }

    /// The text up to the first byte `stop` accepts (an ASCII one), which is left unread.
    fn take_until(&mut self, stop: impl Fn(u8) -> bool) -> &'a str {
        let rest = self.rest();
        let n = rest.iter().position(|&c| stop(c)).unwrap_or(rest.len());
        let start = self.pos;
        self.pos += n;
        &self.input[start..self.pos]
    }

    /// One whole character.
    fn take_char(&mut self, out: &mut String) {
        if let Some(c) = self.input[self.pos..].chars().next() {
            out.push(if c == '\0' { '\u{FFFD}' } else { c });
            self.pos += c.len_utf8();
        }
    }

    fn skip_space(&mut self) {
        while self.peek().is_some_and(is_space) {
            self.pos += 1;
        }
    }

    /// Takes `c` if it is next.
    fn eat(&mut self, c: u8) -> bool {
        let found = self.peek() == Some(c);
        if found {
            self.pos += 1;
        }
        found
    }

    /// Takes `word`, ignoring ASCII case, if it is next.
    fn eat_word(&mut self, word: &str) -> bool {
        let found = self.rest().get(..word.len()).is_some_and(|s| s.eq_ignore_ascii_case(word.as_bytes()));
        if found {
            self.pos += word.len();
        }
        found
    }

    /// Whether `word` (ignoring case) is next, followed by space, '/' or '>'.
    fn at_word(&self, word: &[u8]) -> bool {
        let rest = self.rest();
        rest.get(..word.len()).is_some_and(|s| s.eq_ignore_ascii_case(word))
            && rest.get(word.len()).is_some_and(|&c| is_space(c) || c == b'/' || c == b'>')
    }

    fn at_end_tag(&self) -> bool {
        if self.last_start.is_empty() || !self.rest().starts_with(b"</") {
            return false;
        }
        let rest = &self.rest()[2..];
        let n = self.last_start.len();
        rest.get(..n).is_some_and(|s| s.eq_ignore_ascii_case(self.last_start.as_bytes()))
            && rest.get(n).is_some_and(|&c| is_space(c) || c == b'/' || c == b'>')
    }

    pub fn next_token(&mut self) -> Token {
        loop {
            match self.content {
                Content::Data => {
                    if let Some(t) = self.data_token() {
                        return t;
                    }
                }
                Content::ScriptData => return self.script_token(),
                _ => return self.raw_token(),
            }
        }
    }

    /// None: nothing came of what was read ("</>", an empty CDATA section).
    fn data_token(&mut self) -> Option<Token> {
        let mut t = Token::default();
        while let Some(c) = self.peek() {
            if self.in_cdata {
                if self.rest().starts_with(b"]]>") {
                    self.pos += 3;
                    self.in_cdata = false;
                    return (!t.data.is_empty()).then_some(t);
                }
            } else if c == b'<' {
                let is_markup = match self.peek_at(1) {
                    Some(b'!' | b'?') => true,
                    Some(b'/') => self.peek_at(2).is_some(),
                    n => n.is_some_and(|n| n.is_ascii_alphabetic()),
                };
                if is_markup {
                    return if t.data.is_empty() { self.markup() } else { Some(t) };
                }
            }
            if c == 0 {
                if !t.data.is_empty() {
                    return Some(t);
                }
                self.pos += 1;
                t.ty = Tok::Null;
                return Some(t);
            }
            let at = self.pos;
            let before = t.data.len();
            if c == b'&' && !self.in_cdata {
                self.char_ref(&mut t.data, false);
            } else {
                self.take_char(&mut t.data);
            }
            let added = &t.data.as_bytes()[before..];
            let ty = if added.len() == 1 && is_space(added[0]) { Tok::Space } else { Tok::Text };
            if before > 0 && ty != t.ty {
                t.data.truncate(before);
                self.pos = at;
                return Some(t);
            }
            t.ty = ty;
        }
        Some(t) // text before the end, or Eof
    }

    fn markup(&mut self) -> Option<Token> {
        match self.peek_at(1) {
            Some(n) if n.is_ascii_alphabetic() => {
                self.pos += 1;
                Some(self.tag(false))
            }
            Some(b'/') => match self.peek_at(2) {
                Some(m) if m.is_ascii_alphabetic() => {
                    self.pos += 2;
                    Some(self.tag(true))
                }
                Some(b'>') => {
                    self.pos += 3;
                    None
                }
                _ => {
                    self.pos += 2;
                    Some(self.bogus_comment())
                }
            },
            Some(b'?') => {
                self.pos += 1;
                Some(self.bogus_comment())
            }
            _ => {
                // "<!"
                self.pos += 2;
                if self.rest().starts_with(b"--") {
                    self.pos += 2;
                    Some(self.comment())
                } else if self.eat_word("doctype") {
                    Some(self.doctype())
                } else if self.cdata && self.rest().starts_with(b"[CDATA[") {
                    self.pos += 7;
                    self.in_cdata = true;
                    None
                } else {
                    Some(self.bogus_comment())
                }
            }
        }
    }

    fn tag(&mut self, end: bool) -> Token {
        let mut t = Token { ty: if end { Tok::EndTag } else { Tok::StartTag }, ..Token::default() };
        t.name = lowered(self.take_until(|c| is_space(c) || c == b'/' || c == b'>'));
        loop {
            self.skip_space();
            if self.eat(b'>') {
                return t;
            }
            if self.eat(b'/') {
                if self.eat(b'>') {
                    t.self_closing = true;
                    return t;
                }
                continue;
            }
            if self.peek().is_none() {
                break;
            }
            // A leading '=' is part of the name.
            let start = self.pos;
            self.pos += 1;
            while self.peek().is_some_and(|c| !(is_space(c) || matches!(c, b'/' | b'>' | b'='))) {
                self.pos += 1;
            }
            // The first byte may have been the lead of a longer character.
            while !self.input.is_char_boundary(self.pos) {
                self.pos += 1;
            }
            let name = lowered(&self.input[start..self.pos]);
            let mut value = String::new();
            self.skip_space();
            if self.eat(b'=') {
                self.skip_space();
                match self.peek() {
                    Some(quote @ (b'"' | b'\'')) => {
                        self.pos += 1;
                        self.value(&mut value, |c| c == quote);
                        if !self.eat(quote) {
                            break;
                        }
                    }
                    _ => self.value(&mut value, |c| is_space(c) || c == b'>'),
                }
            }
            if !t.attrs.iter().any(|a| a.name == name) {
                t.attrs.push(Attr { name, value });
            }
        }
        // The input ended inside the tag: there is no tag.
        t.ty = Tok::Eof;
        t
    }

    fn value(&mut self, out: &mut String, end: impl Fn(u8) -> bool) {
        loop {
            push_replacing_nul(out, self.take_until(|c| c == b'&' || end(c)));
            if self.peek() != Some(b'&') {
                return;
            }
            self.char_ref(out, true);
        }
    }

    /// At '&'.
    fn char_ref(&mut self, out: &mut String, in_attribute: bool) {
        self.pos += 1;
        if self.peek() == Some(b'#') {
            let hex = matches!(self.peek_at(1), Some(b'x' | b'X'));
            let radix = if hex { 16 } else { 10 };
            let mut at = if hex { 2 } else { 1 };
            let first = at;
            let mut code = 0u32;
            while let Some(v) = self.peek_at(at).and_then(|c| char::from(c).to_digit(radix)) {
                if code <= 0x10FFFF {
                    code = code * radix + v;
                }
                at += 1;
            }
            if at == first {
                out.push('&');
                return;
            }
            if self.peek_at(at) == Some(b';') {
                at += 1;
            }
            self.pos += at;
            // The C1 range is read as Windows-1252.
            const C1: [u16; 32] = [
                0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152,
                0x8D, 0x017D, 0x8F, 0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122,
                0x0161, 0x203A, 0x0153, 0x9D, 0x017E, 0x0178,
            ];
            if (0x80..=0x9F).contains(&code) {
                code = u32::from(C1[(code - 0x80) as usize]);
            }
            out.push(if code == 0 { '\u{FFFD}' } else { char::from_u32(code).unwrap_or('\u{FFFD}') });
            return;
        }

        let rest = self.rest();
        let n = rest.iter().take(32).take_while(|c| c.is_ascii_alphanumeric()).count();
        let mut found = None;
        if n > 0 && rest.get(n) == Some(&b';') {
            found = find_entity(&rest[..n + 1]).map(|e| (e, n + 1));
        }
        // The names that may lack their semicolon.
        if found.is_none() {
            found = (2..=n).rev().find_map(|len| find_entity(&rest[..len]).map(|e| (e, len)));
        }
        let Some(((at, len, first, second), used)) = found else {
            out.push('&');
            return;
        };
        if in_attribute
            && entity_name(at, len).last() != Some(&b';')
            && self.peek_at(used).is_some_and(|c| c == b'=' || c.is_ascii_alphanumeric())
        {
            out.push('&');
            return;
        }
        self.pos += used;
        out.extend(char::from_u32(first));
        if second != 0 {
            out.extend(char::from_u32(u32::from(second)));
        }
    }

    /// After "<!--".
    fn comment(&mut self) -> Token {
        let mut t = Token { ty: Tok::Comment, ..Token::default() };
        if self.eat(b'>') {
            return t;
        }
        if self.rest().starts_with(b"->") {
            self.pos += 2;
            return t;
        }
        let start = self.pos;
        let rest = self.rest();
        let end = rest.windows(2).enumerate().filter(|(_, w)| w == b"--").find_map(|(at, _)| {
            let after = &rest[at + 2..];
            if after.starts_with(b">") {
                Some((at, at + 3))
            } else if after.starts_with(b"!>") {
                Some((at, at + 4))
            } else {
                None
            }
        });
        let body = match end {
            Some((stop, next)) => {
                self.pos += next;
                &self.input[start..start + stop]
            }
            None => {
                self.pos = self.input.len();
                let body = &self.input[start..];
                body.strip_suffix("--!")
                    .or_else(|| body.strip_suffix("--"))
                    .or_else(|| body.strip_suffix('-'))
                    .unwrap_or(body)
            }
        };
        push_replacing_nul(&mut t.data, body);
        t
    }

    fn bogus_comment(&mut self) -> Token {
        let mut t = Token { ty: Tok::Comment, ..Token::default() };
        push_replacing_nul(&mut t.data, self.take_until(|c| c == b'>'));
        self.eat(b'>');
        t
    }

    /// A quoted identifier; false if the doctype ended inside it.
    fn quoted_id(&mut self, quote: u8, id: &mut Option<String>) -> bool {
        self.pos += 1;
        let text = self.take_until(|c| c == quote || c == b'>');
        push_replacing_nul(id.insert(String::new()), text);
        let closed = self.eat(quote);
        if !closed {
            self.eat(b'>');
        }
        closed
    }

    /// Everything up to the next '>' is dropped.
    fn skip_doctype(&mut self) {
        self.take_until(|c| c == b'>');
        self.eat(b'>');
    }

    fn doctype(&mut self) -> Token {
        let mut t = Token { ty: Tok::Doctype, ..Token::default() };
        self.doctype_parts(&mut t);
        t
    }

    fn doctype_parts(&mut self, t: &mut Token) {
        // Quirks are forced at '>' or the end where something was due.
        macro_rules! due {
            () => {
                match self.peek() {
                    Some(c) if c != b'>' => c,
                    _ => {
                        self.eat(b'>');
                        t.force_quirks = true;
                        return;
                    }
                }
            };
        }
        self.skip_space();
        due!();
        t.name = lowered(self.take_until(|c| is_space(c) || c == b'>'));
        self.skip_space();
        if self.eat(b'>') {
            return;
        }
        if self.peek().is_none() {
            t.force_quirks = true;
            return;
        }
        let is_public = self.eat_word("public");
        if !is_public && !self.eat_word("system") {
            t.force_quirks = true;
            return self.skip_doctype();
        }
        self.skip_space();
        let mut quote = due!();
        if !matches!(quote, b'"' | b'\'') {
            t.force_quirks = true;
            return self.skip_doctype();
        }
        if is_public {
            if !self.quoted_id(quote, &mut t.public_id) {
                t.force_quirks = true;
                return;
            }
            self.skip_space();
            if self.eat(b'>') {
                return;
            }
            let Some(next) = self.peek() else {
                t.force_quirks = true;
                return;
            };
            if !matches!(next, b'"' | b'\'') {
                t.force_quirks = true;
                return self.skip_doctype();
            }
            quote = next;
        }
        if !self.quoted_id(quote, &mut t.system_id) {
            t.force_quirks = true;
            return;
        }
        self.skip_space();
        if self.peek().is_none() {
            t.force_quirks = true;
            return;
        }
        self.skip_doctype();
    }

    /// RCDATA, RAWTEXT and PLAINTEXT.
    fn raw_token(&mut self) -> Token {
        let plaintext = self.content == Content::Plaintext;
        if !plaintext && self.at_end_tag() {
            self.content = Content::Data;
            self.pos += 2;
            return self.tag(true);
        }
        let mut t = Token::default();
        while self.peek().is_some() && !(!plaintext && self.at_end_tag()) {
            if self.content == Content::Rcdata && self.peek() == Some(b'&') {
                self.char_ref(&mut t.data, false);
            } else {
                self.take_char(&mut t.data);
            }
        }
        if !t.data.is_empty() {
            t.ty = Tok::Text;
        }
        t
    }

    /// Script data, with the standard's two levels of "<!--" escaping, which decide which
    /// "</script>" ends the element.
    fn script_token(&mut self) -> Token {
        if self.script_state < 2 && self.at_end_tag() {
            self.content = Content::Data;
            self.script_state = 0;
            self.pos += 2;
            return self.tag(true);
        }
        let mut t = Token::default();
        while self.peek().is_some() && !(self.script_state < 2 && self.at_end_tag()) {
            let (state, take) = match self.script_state {
                // Its dashes may close it again: "<!-->".
                0 if self.rest().starts_with(b"<!--") => (1, 2),
                1 | 2 if self.rest().starts_with(b"-->") => (0, 3),
                1 if self.at_word(b"<script") => (2, 8),
                2 if self.at_word(b"</script") => (1, 9),
                state => (state, 0),
            };
            self.script_state = state;
            if take == 0 {
                self.take_char(&mut t.data);
            } else {
                t.data.push_str(&self.input[self.pos..self.pos + take]);
                self.pos += take;
            }
        }
        if !t.data.is_empty() {
            t.ty = Tok::Text;
        }
        t
    }
}
