//! The tokenizer (dilc's dil_lexer.cpp).
//!
//! Positions are bytes of the source, lines and columns count as dilc's do (a CRLF or a
//! lone CR ends a line, and the CR of a CRLF is no column), and every message is dilc's.
//! What is new: the language of `native { }` bodies (DECISIONS.md D14), Rust by default
//! and dilc's C++ rules when asked.

use crate::ast::Unit;
use crate::diag::{Diags, Loc};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tok {
    #[default]
    End,
    Ident,
    Number,
    /// text is the raw body between the quotes, escapes unprocessed
    String,
    Punct,
    /// the body of a `native { ... }` (or `fragment`/`vertex`) block, verbatim
    Raw,
    /// /pattern/flags where a value starts: text is the pattern, verbatim
    Regex,
    /// only with keep_comments: `// ...` or `/* ... */`, text as written
    Comment,
}

#[derive(Clone, Debug, Default)]
pub struct Token {
    pub kind: Tok,
    pub loc: Loc,
    pub text: String,
    pub num: f64,
    pub unit: Unit,
    pub is_int: bool,
    /// Regex: the letters after the closing '/'
    pub flags: String,
    /// String: the quote that opened it. A template literal is '`': its body is rewritten
    /// into the form a double-quoted string has, so a template nested in another's ${ }
    /// hole still interpolates.
    pub quote: u8,
    /// A template literal whose body was rewritten: where each byte of `text` came from,
    /// for an error inside one of its holes. Empty for every other token.
    pub src_locs: Vec<Loc>,
    /// Where it is in the source, in bytes: [begin, end). What the formatter copies, so a
    /// token comes out exactly as it was written.
    pub begin: usize,
    pub end: usize,
}

impl Token {
    pub fn is(&self, kind: Tok, text: &str) -> bool {
        self.kind == kind && self.text == text
    }
    pub fn is_punct(&self, text: &str) -> bool {
        self.is(Tok::Punct, text)
    }
    pub fn is_ident(&self, text: &str) -> bool {
        self.is(Tok::Ident, text)
    }
}

/// The language of `native { }` bodies, for counting their braces (D14).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum NativeLang {
    /// rdil's: lifetimes and labels, raw and byte strings, nested block comments
    #[default]
    Rust,
    /// dilc's exact rules, for the repo's `.dil` files (the differential tool, dil2rdil)
    Cxx,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct LexOptions {
    /// a quoted string may run over line breaks (a .qry's SQL; never .dil or .req)
    pub multiline_strings: bool,
    /// every comment comes out as a Tok::Comment, for the formatter
    pub keep_comments: bool,
    pub native: NativeLang,
}

/// What a renamed identifier is given (D53, emit/user_types.rs).
pub const RENAMED_SUFFIX: &str = "_dilT";

thread_local! {
    static RENAMED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Identifiers to read under another name from here on: the user's types whose names the
/// generated Rust needs for itself. Native bodies are not tokens, and keep what they say.
pub fn set_renamed(names: Vec<String>) {
    RENAMED.with(|r| *r.borrow_mut() = names);
}

/// Tokenizes the whole source. Lexical errors are reported through `d` and the offending
/// character is skipped, so one bad byte does not cascade.
pub fn lex(src: &str, d: &mut Diags, opts: LexOptions) -> Vec<Token> {
    Lexer { s: src.as_bytes(), src, d, opts, i: 0, line: 1, col: 1, parens: Vec::new(), ctl_close: usize::MAX }.run()
}

/// Whether `s` is well-formed UTF-8 (no overlongs, surrogates or code points past
/// U+10FFFF), as dilc's valid_utf8.
pub fn valid_utf8(s: &[u8]) -> bool {
    core::str::from_utf8(s).is_ok()
}

fn is_ident_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_'
}

fn is_ident_char(c: u8) -> bool {
    is_ident_start(c) || c.is_ascii_digit()
}

fn is_digit(c: u8) -> bool {
    c.is_ascii_digit()
}

/// Longest first, so "&&" is never two "&" and "->" never "-" then ">".
const PUNCT: &[&str] = &[
    "<=>", // before "<=": a two-way binding
    // JavaScript's strict equality: read as "==" and "!=" (a DIL value has one type)
    "===", "!==", //
    // the left shift is one token; the right shifts are not (`>>` also closes
    // `list<list<int>>`), so the parser joins the '>'s written tight together
    "<<=", "<<", //
    "**=", "&&=", "||=", "??=", "**", "%=", //
    "&&", "||", "==", "!=", "<=", ">=", "->", "..", "+=", "-=", "*=", "/=", "|=", "&=", "^=", //
    "=>", // A handler as an arrow function
    "++", "--", "??", "?.", //
    "{", "}", "(", ")", "[", "]", //
    "+", "-", "*", "/", "%", "!", "<", ">", "?", ":", ";", ",", ".", "=", "|", "&", "^", "~",
];

struct Lexer<'a, 'd> {
    s: &'a [u8],
    src: &'a str,
    d: &'d mut Diags,
    opts: LexOptions,
    i: usize,
    line: i32,
    col: i32,
    /// per open '(': does it open an if/while/for/with header
    parens: Vec<bool>,
    /// the index of the last ')' that closed one
    ctl_close: usize,
}

impl Lexer<'_, '_> {
    fn at(&self, i: usize) -> u8 {
        self.s.get(i).copied().unwrap_or(0)
    }

    fn sub(&self, a: usize, b: usize) -> String {
        // token boundaries fall on ASCII bytes or the ends of whole characters; a source
        // that is not UTF-8 never gets here (it was read as a str)
        self.src.get(a..b).map_or_else(|| String::from_utf8_lossy(&self.s[a..b]).into_owned(), str::to_string)
    }

    fn starts(&self, i: usize, p: &str) -> bool {
        self.s.get(i..).is_some_and(|r| r.starts_with(p.as_bytes()))
    }

    fn run(mut self) -> Vec<Token> {
        let mut out = Vec::new();
        loop {
            self.skip_trivia(Some(&mut out));
            if self.i >= self.s.len() {
                let mut t = self.make(Tok::End);
                t.begin = self.i;
                t.end = self.i;
                out.push(t);
                return out;
            }
            let at = self.i;
            let n0 = out.len();
            self.lex_one(&mut out);
            if out.len() > n0 && out[n0].kind != Tok::Raw && out[n0].kind != Tok::Comment && out[n0].end == 0 {
                out[n0].begin = at;
                out[n0].end = self.i;
            }
        }
    }

    fn here(&self) -> Loc {
        Loc::new(self.line, self.col)
    }

    fn make(&self, k: Tok) -> Token {
        Token { kind: k, loc: self.here(), quote: b'"', ..Token::default() }
    }

    /// A lone CR ends a line as LF and CRLF do.
    fn line_end_at(&self, i: usize) -> bool {
        i < self.s.len() && (self.s[i] == b'\n' || (self.s[i] == b'\r' && (i + 1 >= self.s.len() || self.s[i + 1] != b'\n')))
    }

    fn advance(&mut self) {
        // the CR of a CRLF is part of the line's end, not a column of it
        if self.line_end_at(self.i) {
            self.line += 1;
            self.col = 1;
        } else if self.s[self.i] != b'\r' && !self.standin_tail(self.i) {
            self.col += 1;
        }
        self.i += 1;
    }

    /// Whether byte `i` is the second to fourth byte of a stand-in for a byte that was not
    /// UTF-8 (loader.rs): the stand-in is one byte to dilc, one column.
    fn standin_tail(&self, i: usize) -> bool {
        (1..=3).any(|k| i >= k && self.standin_at(i - k))
    }

    /// The byte a stand-in starting at `i` stands for (F4 8F BC..BF xx: U+10FF00..U+10FFFF).
    fn standin_at(&self, i: usize) -> bool {
        i + 3 < self.s.len() && self.s[i] == 0xF4 && self.s[i + 1] == 0x8F && (0xBC..=0xBF).contains(&self.s[i + 2])
    }

    /// Whether the byte at i is a line break of any kind (CR or LF).
    fn eol(&self, i: usize) -> bool {
        i < self.s.len() && (self.s[i] == b'\n' || self.s[i] == b'\r')
    }

    fn lex_one(&mut self, out: &mut Vec<Token>) {
        let loc = self.here();
        let c = self.s[self.i];

        if is_ident_start(c) {
            let mut t = self.make(Tok::Ident);
            t.loc = loc;
            let start = self.i;
            while self.i < self.s.len() && is_ident_char(self.s[self.i]) {
                self.advance();
            }
            t.text = self.sub(start, self.i);
            if RENAMED.with(|r| r.borrow().contains(&t.text)) {
                t.text.push_str(RENAMED_SUFFIX);
            }
            t.begin = start;
            t.end = self.i;
            out.push(t);
            // `native { ... }` swallows its body whole; `fragment { }` and `vertex { }` do
            // the same for a ShaderEffect's GLSL, but not where a value or a declared name
            // is expected (there `vertex { x: 1 }` is an ordinary struct literal)
            let word = out.last().map(|t| t.text.as_str()).unwrap_or("");
            let native = word == "native";
            if native || ((word == "fragment" || word == "vertex") && !raw_block_excluded(out)) {
                let (save, sl, sc) = (self.i, self.line, self.col);
                let kept = out.len();
                self.skip_trivia(Some(out));
                if self.i < self.s.len() && self.s[self.i] == b'{' {
                    // GLSL is C-like: a shader stage always counts braces as dilc does
                    let lang = if native { self.opts.native } else { NativeLang::Cxx };
                    let t = self.raw_block(lang);
                    out.push(t);
                    return;
                }
                out.truncate(kept); // the comments are read again, where they belong
                self.i = save;
                self.line = sl;
                self.col = sc;
            }
            return;
        }

        if is_digit(c) || (c == b'.' && is_digit(self.at(self.i + 1)) && self.i + 1 < self.s.len()) {
            let t = self.number(loc);
            out.push(t);
            return;
        }

        // JavaScript's template literal, `${a}:${b}`: DIL's own "{a}:{b}"
        if c == b'`' {
            let t = self.template_lit(loc);
            out.push(t);
            return;
        }

        // JavaScript's single-quoted strings too, as JavaScript writes them
        if c == b'"' || c == b'\'' {
            let t = self.string_lit(loc, c);
            out.push(t);
            return;
        }

        // `/[0-9]+/` where a value starts is a regular expression literal; division
        // always follows a value, so the two never meet
        if c == b'/' {
            let mut k = out.len();
            while k > 0 && out[k - 1].kind == Tok::Comment {
                k -= 1;
            }
            // ...and after the ')' closing an if/while/for header, when one closes on the
            // line and is used: `if (x) /a/.test(s)`
            if k == 0 || regex_may_start(&out[k - 1]) || (k - 1 == self.ctl_close && self.regex_used_ahead()) {
                let t = self.regex_lit(loc);
                out.push(t);
                return;
            }
        }

        for p in PUNCT {
            if self.starts(self.i, p) {
                let n = p.len();
                // `c ?.5 : 1` is a ternary over .5: `?.` is optional chaining only when no
                // digit follows
                if *p == "?." && is_digit(self.at(self.i + 2)) && self.i + 2 < self.s.len() {
                    continue;
                }
                let mut t = self.make(Tok::Punct);
                t.loc = loc;
                t.text = match *p {
                    "===" => "==",
                    "!==" => "!=",
                    q => q,
                }
                .to_string();
                for _ in 0..n {
                    self.advance();
                }
                if t.text == "(" {
                    let mut b = out.len();
                    while b > 0 && out[b - 1].kind == Tok::Comment {
                        b -= 1;
                    }
                    let header = b > 0
                        && out[b - 1].kind == Tok::Ident
                        && matches!(out[b - 1].text.as_str(), "if" | "while" | "for" | "with");
                    self.parens.push(header);
                } else if t.text == ")"
                    && let Some(h) = self.parens.pop()
                    && h
                {
                    self.ctl_close = out.len();
                }
                out.push(t);
                return;
            }
        }

        // one error for one character, however many bytes UTF-8 writes it in
        let mut len = 1;
        if c >= 0xC0 {
            len = if c >= 0xF0 {
                4
            } else if c >= 0xE0 {
                3
            } else {
                2
            };
            for k in 1..len {
                if self.i + k >= self.s.len() || (self.s[self.i + k] & 0xC0) != 0x80 {
                    len = 1;
                    break;
                }
            }
        }
        if self.standin_at(self.i) {
            // a byte that was not UTF-8: said as dilc says it
            let b = crate::loader::source_bytes(&self.sub(self.i, self.i + 4))[0];
            self.d.error(loc, format!("unexpected byte 0x{b:02X}"));
        } else if len > 1 {
            let ch = self.sub(self.i, self.i + len);
            self.d.error(loc, format!("unexpected character '{ch}'; outside a string and a comment, DIL is written in ASCII"));
        } else if !(0x20..0x7F).contains(&c) {
            self.d.error(loc, format!("unexpected byte 0x{c:02X}"));
        } else {
            self.d.error(loc, format!("unexpected character '{}'", c as char));
        }
        for _ in 0..len {
            self.advance();
        }
    }

    /// Spaces, line breaks and comments; with keep_comments each comment goes into `out`.
    fn skip_trivia(&mut self, mut out: Option<&mut Vec<Token>>) {
        loop {
            while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\t' | b'\r' | b'\n') {
                self.advance();
            }
            let at = self.i;
            let loc = self.here();
            if self.starts(self.i, "//") {
                while self.i < self.s.len() && !self.eol(self.i) {
                    self.advance();
                }
                self.keep_comment(out.as_deref_mut(), loc, at);
                continue;
            }
            if self.starts(self.i, "/*") {
                self.advance();
                self.advance();
                loop {
                    if self.i + 1 >= self.s.len() {
                        self.d.error(loc, "unterminated /* comment");
                        self.i = self.s.len();
                        break;
                    }
                    if self.s[self.i] == b'*' && self.s[self.i + 1] == b'/' {
                        self.advance();
                        self.advance();
                        break;
                    }
                    self.advance();
                }
                self.keep_comment(out.as_deref_mut(), loc, at);
                continue;
            }
            return;
        }
    }

    fn keep_comment(&self, out: Option<&mut Vec<Token>>, loc: Loc, at: usize) {
        let Some(out) = out else { return };
        if !self.opts.keep_comments {
            return;
        }
        let mut e = self.i;
        while e > at && matches!(self.s[e - 1], b'\r' | b' ' | b'\t') {
            e -= 1; // a `//` comment's text stops at the line, not at its trailing spaces
        }
        out.push(Token { kind: Tok::Comment, loc, text: self.sub(at, e), begin: at, end: e, quote: b'"', ..Token::default() });
    }

    fn number(&mut self, loc: Loc) -> Token {
        let start = self.i;
        let mut dot = false;
        let mut t = Token { kind: Tok::Number, loc, quote: b'"', ..Token::default() };

        // `0x400`, a whole number in hex, as flag values are often written
        if self.s[self.i] == b'0' && self.i + 2 < self.s.len() && matches!(self.s[self.i + 1], b'x' | b'X') && self.s[self.i + 2].is_ascii_hexdigit() {
            self.advance();
            self.advance();
            let mut digits = 0; // past the leading zeros
            while self.i < self.s.len() && self.s[self.i].is_ascii_hexdigit() {
                if digits > 0 || self.s[self.i] != b'0' {
                    digits += 1;
                }
                self.advance();
            }
            t.text = self.sub(start, self.i);
            t.is_int = true;
            if digits > 16 {
                self.d.error(
                    loc,
                    format!(
                        "'{}' is too large: a hex number has at most 16 digits (64 bits), and an int holds 8 (0x7FFFFFFF)",
                        t.text
                    ),
                );
                t.num = 0.0;
                return t;
            }
            t.num = u64::from_str_radix(&t.text[2..], 16).unwrap_or(u64::MAX) as f64;
            return t;
        }

        while self.i < self.s.len() && (is_digit(self.s[self.i]) || (self.s[self.i] == b'.' && !dot)) {
            if self.s[self.i] == b'.' {
                // not a decimal point if a member access follows, unless it is an
                // exponent, `1.e5`
                let n1 = self.at(self.i + 1);
                let n2 = self.at(self.i + 2);
                let exp_next = self.i + 2 < self.s.len()
                    && (n1 == b'e' || n1 == b'E')
                    && (is_digit(n2) || ((n2 == b'+' || n2 == b'-') && self.i + 3 < self.s.len() && is_digit(self.at(self.i + 3))));
                if !exp_next && (self.i + 1 >= self.s.len() || !is_digit(n1)) {
                    break;
                }
                if exp_next {
                    dot = true;
                    self.advance(); // the '.', the exponent read below
                    break;
                }
                dot = true;
            }
            self.advance();
        }

        // JavaScript's exponent, only when digits follow the `e`
        let mut exp = false;
        if self.i < self.s.len() && matches!(self.s[self.i], b'e' | b'E') {
            let mut j = self.i + 1;
            if j < self.s.len() && matches!(self.s[j], b'+' | b'-') {
                j += 1;
            }
            if j < self.s.len() && is_digit(self.s[j]) {
                while self.i < j {
                    self.advance();
                }
                while self.i < self.s.len() && is_digit(self.s[self.i]) {
                    self.advance();
                }
                exp = true;
            }
        }

        t.text = self.sub(start, self.i);
        t.num = strtod(&t.text);
        if t.num.is_infinite() {
            self.d.error(loc, "number is too large: the most a DIL number (a double) holds is about 1.8e308");
            t.num = 0.0;
        }
        // 1e3 is the whole number 1000; 1e-2 is not one
        t.is_int = !dot && (!exp || t.num == t.num.floor());
        t.unit = Unit::None;

        // `50%` is a percentage; `10%3` is ten modulo three: the '%' is a unit only when
        // nothing that starts a value is glued to its other side
        let n1 = self.at(self.i + 1);
        let has1 = self.i + 1 < self.s.len();
        let not_unit_pct = has1
            && (is_ident_start(n1)
                || is_digit(n1)
                || n1 == b'('
                || (n1 == b'!' && !(self.i + 2 < self.s.len() && self.at(self.i + 2) == b'='))
                || n1 == b'~'
                || n1 == b'['
                || n1 == b'"'
                || n1 == b'\''
                || n1 == b'`'
                || (n1 == b'.' && self.i + 2 < self.s.len() && is_digit(self.at(self.i + 2))));
        let unit2 = |l: &Self, u: &str| l.starts(l.i, u) && (l.i + 2 >= l.s.len() || !is_ident_char(l.s[l.i + 2]));
        if self.i < self.s.len() && self.s[self.i] == b'%' && !not_unit_pct {
            t.unit = Unit::Percent;
            self.advance();
        } else if unit2(self, "px") {
            t.unit = Unit::Px;
            self.advance();
            self.advance();
        } else if unit2(self, "dp") {
            t.unit = Unit::Dp;
            self.advance();
            self.advance();
        } else if unit2(self, "sp") {
            // scale-independent, Android's own: 16sp is 16dp times the font-size setting
            t.unit = Unit::Sp;
            self.advance();
            self.advance();
        } else if unit2(self, "ms") {
            // a duration, which only an animation takes: 200ms, 0.3s
            t.unit = Unit::Ms;
            self.advance();
            self.advance();
        } else if self.i < self.s.len() && self.s[self.i] == b's' && (self.i + 1 >= self.s.len() || !is_ident_char(self.s[self.i + 1])) {
            t.unit = Unit::Sec;
            self.advance();
        }
        t
    }

    fn template_lit(&mut self, loc: Loc) -> Token {
        self.advance(); // the opening backtick
        let mut text: Vec<u8> = Vec::new();
        let mut at: Vec<Loc> = Vec::new(); // per byte of text, where in the file it came from
        // appends `s`, every byte of it written for the character at the cursor
        macro_rules! put {
            ($s:expr) => {{
                let l = self.here();
                for &b in $s {
                    text.push(b);
                    at.push(l);
                }
            }};
        }
        loop {
            if self.i >= self.s.len() {
                self.d.error(loc, "unterminated template literal");
                break;
            }
            let ch = self.s[self.i];
            if ch == b'`' {
                self.advance();
                break;
            }
            if ch == b'\\' && self.i + 1 < self.s.len() {
                // the template's own escapes, \` and \$, name characters a DIL string
                // needs no escape for
                let n = self.s[self.i + 1];
                if n != b'`' && n != b'$' {
                    put!(&[ch]);
                }
                self.advance();
                put!(&[self.s[self.i]]);
                self.advance();
                // `\u{1F600}`: the braces are the escape's own
                if n == b'u' && self.i < self.s.len() && self.s[self.i] == b'{' {
                    let mut j = self.i + 1;
                    while j < self.s.len() && self.s[j].is_ascii_hexdigit() {
                        j += 1;
                    }
                    if j < self.s.len() && self.s[j] == b'}' && j > self.i + 1 {
                        while self.i <= j {
                            put!(&[self.s[self.i]]);
                            self.advance();
                        }
                    }
                }
                continue;
            }
            if ch == b'$' && self.at(self.i + 1) == b'{' && self.i + 1 < self.s.len() {
                // A hole: its expression as written, in the form a DIL string's hole has
                // (a quote or a backslash in it escaped). Braces inside a nested string
                // are text; a template nested in the hole is such a string too.
                self.advance();
                put!(b"{");
                self.advance();
                let mut depth = 1;
                let mut quote = 0u8;
                while self.i < self.s.len() && depth > 0 {
                    let e = self.s[self.i];
                    if self.eol(self.i) {
                        break;
                    }
                    if quote != 0 {
                        if e == b'\\' && self.i + 1 < self.s.len() {
                            put!(b"\\\\");
                            self.advance();
                            // the escaped character in the form the hole's other characters take
                            match self.s[self.i] {
                                b'"' => put!(b"\\\""),
                                b'\\' => put!(b"\\\\"),
                                x => put!(&[x]),
                            }
                            self.advance();
                            continue;
                        }
                        if e == quote {
                            quote = 0;
                        }
                    } else if e == b'"' || e == b'\'' || e == b'`' {
                        quote = e;
                    } else if e == b'{' {
                        depth += 1;
                    } else if e == b'}' {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    match e {
                        b'"' => put!(b"\\\""),
                        b'\\' => put!(b"\\\\"),
                        x => put!(&[x]),
                    }
                    self.advance();
                }
                if self.i < self.s.len() && self.s[self.i] == b'}' {
                    put!(b"}");
                    self.advance(); // the hole's '}'
                } else {
                    self.d.error(loc, "a template literal's ${ } is never closed");
                    put!(b"}");
                }
                continue;
            }
            // JavaScript normalises a template's line endings: \r\n and a lone \r are \n
            if ch == b'\r' {
                if self.i + 1 >= self.s.len() || self.s[self.i + 1] != b'\n' {
                    put!(b"\\n");
                }
                self.advance();
                continue;
            }
            if ch == b'{' || ch == b'}' {
                put!(b"\\");
            }
            // a string token is one line; the line break is its escape
            if ch == b'\n' {
                put!(b"\\n");
            } else {
                put!(&[ch]);
            }
            self.advance();
        }
        Token {
            kind: Tok::String,
            loc,
            quote: b'`',
            text: String::from_utf8(text).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()),
            src_locs: at,
            ..Token::default()
        }
    }

    fn string_lit(&mut self, loc: Loc, quote: u8) -> Token {
        self.advance(); // opening quote
        let start = self.i;
        loop {
            if self.i >= self.s.len() || (self.eol(self.i) && !self.opts.multiline_strings) {
                self.d.error(loc, "unterminated string literal");
                break;
            }
            if self.s[self.i] == b'\\' && self.i + 1 < self.s.len() {
                // a backslash before a CRLF continues the line over both bytes
                let crlf = self.s[self.i + 1] == b'\r' && self.at(self.i + 2) == b'\n' && self.i + 2 < self.s.len();
                self.advance();
                self.advance();
                if crlf {
                    self.advance();
                }
                continue;
            }
            if self.s[self.i] == quote {
                break;
            }
            self.advance();
        }
        let t = Token { kind: Tok::String, loc, quote, text: self.sub(start, self.i), ..Token::default() };
        if self.i < self.s.len() && self.s[self.i] == quote {
            self.advance();
        }
        t
    }

    /// At a '/': whether a regex literal closes on this line and a '.' follows its flags.
    fn regex_used_ahead(&self) -> bool {
        let mut j = self.i + 1;
        let mut in_class = false;
        while j < self.s.len() && !self.eol(j) {
            match self.s[j] {
                b'\\' => {
                    j += 2;
                    continue;
                }
                b'[' => in_class = true,
                b']' => in_class = false,
                b'/' if !in_class => break,
                _ => {}
            }
            j += 1;
        }
        if j >= self.s.len() || self.s[j] != b'/' {
            return false;
        }
        j += 1;
        while j < self.s.len() && is_ident_char(self.s[j]) {
            j += 1;
        }
        j < self.s.len() && self.s[j] == b'.'
    }

    fn regex_lit(&mut self, loc: Loc) -> Token {
        self.advance(); // the opening '/'
        let start = self.i;
        let mut in_class = false; // a '/' inside [...] does not end it
        loop {
            if self.i >= self.s.len() || self.eol(self.i) {
                self.d.error(loc, "unterminated regular expression");
                break;
            }
            let ch = self.s[self.i];
            if ch == b'\\' && self.i + 1 < self.s.len() {
                self.advance();
                self.advance();
                continue;
            }
            match ch {
                b'[' => in_class = true,
                b']' => in_class = false,
                b'/' if !in_class => break,
                _ => {}
            }
            self.advance();
        }
        let mut t = Token { kind: Tok::Regex, loc, quote: b'"', text: self.sub(start, self.i), ..Token::default() };
        if self.i < self.s.len() && self.s[self.i] == b'/' {
            self.advance();
        }
        let flags = self.i;
        while self.i < self.s.len() && is_ident_char(self.s[self.i]) {
            self.advance();
        }
        t.flags = self.sub(flags, self.i);
        t
    }

    /// The body of a raw block, its braces counted as its language sees them: not inside
    /// a string, a character, a raw string or a comment.
    fn raw_block(&mut self, lang: NativeLang) -> Token {
        let loc = self.here();
        self.advance(); // '{'
        let start = self.i;
        let mut depth = 1;
        let n = self.s.len();
        while self.i < n {
            let ch = self.s[self.i];
            if ch == b'/' && self.at(self.i + 1) == b'/' && self.i + 1 < n {
                while self.i < n && !self.eol(self.i) {
                    self.advance();
                }
                continue;
            }
            if ch == b'/' && self.at(self.i + 1) == b'*' && self.i + 1 < n {
                self.block_comment_in_raw(lang);
                continue;
            }
            let skipped = match lang {
                NativeLang::Cxx => self.cxx_quoted(start),
                NativeLang::Rust => self.rust_quoted(start),
            };
            if skipped {
                continue;
            }
            if ch == b'{' {
                depth += 1;
            } else if ch == b'}' {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            self.advance();
        }
        let mut t = Token { kind: Tok::Raw, loc, quote: b'"', text: self.sub(start, self.i), begin: start - 1, ..Token::default() };
        if self.i < self.s.len() {
            self.advance(); // '}'
        } else {
            self.d.error(loc, "unterminated native { } block");
        }
        t.end = self.i;
        t
    }

    /// A `/* */` inside a raw block. One never closed would swallow the rest of the file:
    /// said once, where it opens, and taken to end with its line. Rust's nest.
    fn block_comment_in_raw(&mut self, lang: NativeLang) {
        let at = self.here();
        let (save, sl, sc) = (self.i, self.line, self.col);
        let n = self.s.len();
        self.advance();
        self.advance();
        let mut depth = 1;
        while self.i < n {
            if self.s[self.i] == b'*' && self.at(self.i + 1) == b'/' && self.i + 1 < n {
                self.advance();
                self.advance();
                depth -= 1;
                if depth == 0 || lang == NativeLang::Cxx {
                    return;
                }
                continue;
            }
            if lang == NativeLang::Rust && self.s[self.i] == b'/' && self.at(self.i + 1) == b'*' && self.i + 1 < n {
                self.advance();
                self.advance();
                depth += 1;
                continue;
            }
            self.advance();
        }
        self.d.error(at, format!("the block comment opened at line {} is never closed; end it with */", at.line));
        self.i = save;
        self.line = sl;
        self.col = sc;
        while self.i < n && !self.eol(self.i) {
            self.advance();
        }
    }

    /// The identifier characters right before the cursor, within the block.
    fn ident_before(&self, start: usize) -> &str {
        let mut j = self.i;
        while j > start && is_ident_char(self.s[j - 1]) {
            j -= 1;
        }
        &self.src[j..self.i]
    }

    /// A quoted body: from the opening quote to its close or the line's end.
    fn skip_quoted(&mut self, q: u8, multiline: bool) {
        self.advance(); // the opening quote
        while self.i < self.s.len() && self.s[self.i] != q && (multiline || !self.eol(self.i)) {
            if self.s[self.i] == b'\\' && self.i + 1 < self.s.len() {
                self.advance();
            }
            self.advance();
        }
        if self.i < self.s.len() && self.s[self.i] == q {
            self.advance();
        }
    }

    /// dilc's C++ rules at the cursor: a string, a raw string, a character; true when one
    /// was skipped.
    fn cxx_quoted(&mut self, start: usize) -> bool {
        let ch = self.s[self.i];
        if ch != b'"' && ch != b'\'' {
            return false;
        }
        // a literal's prefix (R, u8R, LR..., u8, u, U, L), a digit separator's number, or nothing
        let before = self.ident_before(start).to_string();
        if ch == b'"' && matches!(before.as_str(), "R" | "u8R" | "uR" | "UR" | "LR") {
            // R"delim( ... )delim"
            self.advance();
            let mut delim = String::new();
            while self.i < self.s.len() && self.s[self.i] != b'(' && delim.len() < 16 {
                delim.push(self.s[self.i] as char);
                self.advance();
            }
            let close = [")", &delim, "\""].concat();
            while self.i < self.s.len() && !self.starts(self.i, &close) {
                self.advance();
            }
            for _ in 0..close.len() {
                if self.i < self.s.len() {
                    self.advance();
                }
            }
            return true;
        }
        if ch == b'"' {
            self.skip_quoted(b'"', false);
            return true;
        }
        // a quote after a number is C++14's digit separator (1'000'000); after nothing
        // or a character prefix it is a character literal
        if matches!(before.as_str(), "" | "u8" | "u" | "U" | "L") {
            self.skip_quoted(b'\'', false);
            return true;
        }
        false
    }

    /// Rust's rules at the cursor: strings (which may span lines), raw strings
    /// (r"..", r#".."#, br, cr), byte and char literals; a quote that starts none of those
    /// is a lifetime or a label and is skipped alone. True when something was skipped.
    fn rust_quoted(&mut self, start: usize) -> bool {
        let ch = self.s[self.i];
        if ch == b'"' {
            // a raw string: r / br / cr, then #s, then the quote
            let mut j = self.i;
            let mut hashes = 0;
            while j > start && self.s[j - 1] == b'#' {
                j -= 1;
                hashes += 1;
            }
            let mut k = j;
            while k > start && is_ident_char(self.s[k - 1]) {
                k -= 1;
            }
            if matches!(&self.src[k..j], "r" | "br" | "cr") {
                self.advance();
                let close = ["\"", &"#".repeat(hashes)].concat();
                while self.i < self.s.len() && !self.starts(self.i, &close) {
                    self.advance();
                }
                for _ in 0..close.len() {
                    if self.i < self.s.len() {
                        self.advance();
                    }
                }
            } else {
                self.skip_quoted(b'"', true);
            }
            return true;
        }
        if ch == b'\'' {
            let before = self.ident_before(start);
            if !(before.is_empty() || before == "b") {
                return false;
            }
            // a char literal: '\..' up to its closing quote, or one character and a quote
            if self.at(self.i + 1) == b'\\' {
                self.skip_quoted(b'\'', false);
                return true;
            }
            let rest = &self.src[self.i + 1..];
            if let Some(c) = rest.chars().next()
                && c != '\''
                && rest[c.len_utf8()..].starts_with('\'')
            {
                for _ in 0..c.len_utf8() + 2 {
                    self.advance();
                }
                return true;
            }
            // a lifetime or a label: the quote alone
            self.advance();
            return true;
        }
        false
    }
}

/// Whether the identifier just pushed (native/fragment/vertex) sits where a value or a
/// declared name is expected, so a '{' after it is a struct literal or a body.
fn raw_block_excluded(out: &[Token]) -> bool {
    let mut k = out.len() - 1; // the identifier itself
    while k > 0 && out[k - 1].kind == Tok::Comment {
        k -= 1;
    }
    if k == 0 {
        return false;
    }
    let p = &out[k - 1];
    if p.kind == Tok::Ident {
        return matches!(p.text.as_str(), "return" | "struct" | "enum" | "component");
    }
    p.kind == Tok::Punct
        && matches!(
            p.text.as_str(),
            ":" | "=" | "(" | "," | "[" | "?" | "+" | "-" | "*" | "/" | "%" | "<" | ">" | "<=" | ">=" | "==" | "!=" | "&&" | "||" | "!" | "&" | "|" | "^" | "<=>" | "??" | "**"
        )
}

fn regex_may_start(prev: &Token) -> bool {
    if prev.kind == Tok::Ident {
        return matches!(prev.text.as_str(), "return" | "case" | "in" | "of" | "typeof" | "throw");
    }
    prev.kind == Tok::Punct
        && matches!(
            prev.text.as_str(),
            ":" | "(" | "," | "=" | "==" | "!=" | "[" | "!" | "&&" | "||" | "?" | "{" | ";" | "=>" | "+" | "-" | "*" | "/" | "%" | "<" | ">" | "<=" | ">=" | "&" | "|" | "^" | "~" | "<<" | "+=" | "-=" | "*=" | "/=" | "|=" | "&=" | "^=" | "<<=" | "??" | "<=>" | "**" | "**=" | "%=" | "&&=" | "||=" | "??="
        )
}

/// C's strtod over the forms the lexer reads (digits, a point, an exponent): Rust's
/// parser, which rounds the same way (correctly).
fn strtod(s: &str) -> f64 {
    // "1." and ".5" parse; a lone "." never reaches here
    s.parse::<f64>().unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(src: &str, native: NativeLang) -> (Vec<Token>, Diags) {
        let mut d = Diags::new("t.dil");
        let t = lex(src, &mut d, LexOptions { native, ..LexOptions::default() });
        (t, d)
    }

    fn kinds(src: &str) -> Vec<(Tok, String)> {
        toks(src, NativeLang::Rust).0.into_iter().map(|t| (t.kind, t.text)).collect()
    }

    #[test]
    fn basics() {
        let k = kinds("a === b && c?.d ?.5 : 1 /x/g 50% 10%3 2dp 1.e5 0x1F");
        let texts: Vec<&str> = k.iter().map(|(_, t)| t.as_str()).collect();
        // after a value, '/' divides
        assert_eq!(texts, ["a", "==", "b", "&&", "c", "?.", "d", "?", ".5", ":", "1", "/", "x", "/", "g", "50", "10", "%", "3", "2", "1.e5", "0x1F", ""]);
        // where a value starts, it opens a regex; after an if's ')', only when used
        let k = kinds("f(/x\\//g.test(s)) if (a) /b/.test(c) if (a + b) / 2");
        assert_eq!(k[2], (Tok::Regex, "x\\/".into()));
        assert_eq!(k[13], (Tok::Regex, "b".into()));
        assert_eq!(k[25], (Tok::Punct, "/".into()));
        let (t, _) = toks("50% 2dp 0x1F 1.e5", NativeLang::Rust);
        assert_eq!((t[0].unit, t[1].unit), (Unit::Percent, Unit::Dp));
        assert_eq!((t[2].num, t[2].is_int, t[3].num, t[3].is_int), (31.0, true, 100000.0, false));
        assert_eq!(t[0].loc, Loc::new(1, 1));
        assert_eq!(t[1].loc, Loc::new(1, 5));
    }

    #[test]
    fn errors_are_dilcs() {
        let (_, d) = toks("a \u{e9} \x01 \"x", NativeLang::Rust);
        let m: Vec<&str> = d.items().iter().map(|d| d.msg.as_str()).collect();
        assert_eq!(
            m,
            [
                "unexpected character '\u{e9}'; outside a string and a comment, DIL is written in ASCII",
                "unexpected byte 0x01",
                "unterminated string literal"
            ]
        );
    }

    #[test]
    fn templates() {
        let (t, d) = toks("`${a}:${b ? \"}\" : 1} {x}`", NativeLang::Rust);
        assert!(!d.failed());
        assert_eq!(t[0].text, "{a}:{b ? \\\"}\\\" : 1} \\{x\\}");
        assert_eq!(t[0].quote, b'`');
    }

    #[test]
    fn native_bodies_by_language() {
        // a lifetime: C++ rules read it as a character running to the line's end, hiding the '{'
        let src = "native {\n fn f<'a>(x: &'a str) -> &'a str { x }\n let s = r#\"}\"#; /* /* } */ */\n}\nafter";
        let (t, d) = toks(src, NativeLang::Rust);
        assert!(!d.failed(), "{:?}", d.items());
        assert_eq!(t[1].kind, Tok::Raw);
        assert_eq!(t[2].text, "after");
        let (_, d) = toks("native { auto s = R\"(})\"; char c = '}'; int n = 1'000; }\nafter", NativeLang::Cxx);
        assert!(!d.failed());
        // `vertex { x: 1 }` after ':' is a struct literal, not a raw block
        assert_eq!(kinds("p: vertex { x: 1 }")[2], (Tok::Ident, "vertex".into()));
    }

    #[test]
    fn crlf_columns() {
        let (t, _) = toks("a\r\n  b\rc", NativeLang::Rust);
        assert_eq!((t[1].loc, t[2].loc), (Loc::new(2, 3), Loc::new(3, 1)));
    }
}
