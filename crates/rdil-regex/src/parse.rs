//! The parser: JavaScript's syntax into a `Program` (DIL's dil_regex_parse.cpp, with
//! the same rules and the same error messages).
//!
//! What it takes: characters and escapes (`\n \r \t \v \f \0 \xHH \uHHHH \u{H...} \cX`
//! and any escaped punctuation), `.`, classes with ranges and negation, `\d \D \w \W \s
//! \S` (inside classes too), `^ $ \b \B`, groups, `(?:...)`, named groups `(?<name>...)`
//! and `\k<name>`, lookahead `(?=...) (?!...)` and lookbehind `(?<=...) (?<!...)`,
//! alternation, `* + ? {n} {n,} {n,m}` and their lazy forms, back references `\1..\99`,
//! and `\p{...} \P{...}` with the `props` feature.

use crate::program::{Inst, Op, Program, Range, flag};
use crate::run::canon;
use std::sync::OnceLock;

/// A pattern bigger than this many instructions is refused.
const MAX_CODE: usize = 30000;

/// Every code point canon() changes, in order, without u ([0]) and with it ([1]):
/// worked out once, the first time a class is made under i. No code point past Adlam
/// has a case.
fn cased(unicode: bool) -> &'static [u32] {
    static CASED: [OnceLock<Vec<u32>>; 2] = [OnceLock::new(), OnceLock::new()];
    CASED[usize::from(unicode)].get_or_init(|| (0..=0x1E95F).filter(|&m| canon(m, unicode) != m).collect())
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Kind {
    #[default]
    Empty,
    Char,
    Any,
    Class,
    Cat,
    Alt,
    Repeat,
    Group,
    Bol,
    Eol,
    WordB,
    BackRef,
    Look,
}

#[derive(Clone, Debug)]
struct Node {
    kind: Kind,
    c: u32,
    /// Class: class index; Group: capture group or -1; BackRef: the group
    index: i32,
    neg: bool,
    behind: bool,
    min: i32,
    /// -1: unbounded
    max: i32,
    greedy: bool,
    /// BackRef by \k<name>, until it is resolved
    name: String,
    kids: Vec<Node>,
}

impl Default for Node {
    fn default() -> Self {
        Node {
            kind: Kind::Empty,
            c: 0,
            index: -1,
            neg: false,
            behind: false,
            min: 0,
            max: 0,
            greedy: true,
            name: String::new(),
            kids: vec![],
        }
    }
}

fn utf8(c: u32) -> String {
    char::from_u32(c).map(String::from).unwrap_or_else(|| "\u{FFFD}".into())
}

fn hex(c: u32) -> i32 {
    match c {
        0x30..=0x39 => (c - 0x30) as i32,
        0x61..=0x66 => (c - 0x61 + 10) as i32,
        0x41..=0x46 => (c - 0x41 + 10) as i32,
        _ => -1,
    }
}

fn is(c: u32, ch: char) -> bool {
    c == ch as u32
}

/// Sorts and merges ranges.
pub(crate) fn normalize(r: &mut Vec<Range>) {
    r.sort_by_key(|x| x.lo);
    let mut out: Vec<Range> = Vec::with_capacity(r.len());
    for &x in r.iter() {
        match out.last_mut() {
            Some(last) if x.lo <= last.hi.saturating_add(1) => {
                if x.hi > last.hi {
                    last.hi = x.hi;
                }
            }
            _ => out.push(x),
        }
    }
    *r = out;
}

/// Everything not in `r`.
pub(crate) fn complement(mut r: Vec<Range>) -> Vec<Range> {
    normalize(&mut r);
    let mut out = vec![];
    let mut next = 0u32;
    for x in &r {
        if x.lo > next {
            out.push(Range { lo: next, hi: x.lo - 1 });
        }
        next = x.hi + 1;
    }
    if next <= 0x10FFFF {
        out.push(Range { lo: next, hi: 0x10FFFF });
    }
    out
}

fn digit_ranges(r: &mut Vec<Range>) {
    r.push(Range { lo: '0' as u32, hi: '9' as u32 });
}
fn word_ranges(r: &mut Vec<Range>) {
    r.push(Range { lo: '0' as u32, hi: '9' as u32 });
    r.push(Range { lo: 'A' as u32, hi: 'Z' as u32 });
    r.push(Range { lo: '_' as u32, hi: '_' as u32 });
    r.push(Range { lo: 'a' as u32, hi: 'z' as u32 });
}
fn space_ranges(r: &mut Vec<Range>) {
    for (lo, hi) in [
        (0x09, 0x0D),
        (0x20, 0x20),
        (0xA0, 0xA0),
        (0x1680, 0x1680),
        (0x2000, 0x200A),
        (0x2028, 0x2029),
        (0x202F, 0x202F),
        (0x205F, 0x205F),
        (0x3000, 0x3000),
        (0xFEFF, 0xFEFF),
    ] {
        r.push(Range { lo, hi });
    }
}

struct Parser<'a> {
    p: &'a [u32],
    prog: &'a mut Program,
    i: usize,
    groups: i32,
    backrefs: Vec<i32>,
    names: Vec<String>,
    name_refs: Vec<String>,
    named: bool,
    err: String,
}

impl Parser<'_> {
    fn fail(&mut self, why: impl Into<String>) -> bool {
        if self.err.is_empty() {
            self.err = why.into();
        }
        false
    }

    fn at(&self, c: char) -> bool {
        self.i < self.p.len() && is(self.p[self.i], c)
    }

    fn parse(&mut self, out: &mut Node) -> Result<(), String> {
        // `\k` is a named back reference only in a pattern that names a group, as
        // JavaScript reads it without the u flag
        let p = self.p;
        let mut j = 0;
        while j + 3 < p.len() {
            if is(p[j], '\\') {
                j += 1;
            } else if is(p[j], '(') && is(p[j + 1], '?') && is(p[j + 2], '<') && !is(p[j + 3], '=') && !is(p[j + 3], '!') {
                self.named = true;
            }
            j += 1;
        }
        if !self.alt(out, 0) {
            return Err(core::mem::take(&mut self.err));
        }
        if self.i < self.p.len() {
            return Err(if is(self.p[self.i], ')') {
                "an unmatched ')'".into()
            } else {
                format!("unexpected '{}'", utf8(self.p[self.i]))
            });
        }
        for &b in &self.backrefs {
            if b >= self.groups {
                return Err(format!("\\{b} names a group the pattern does not have"));
            }
        }
        for n in &self.name_refs {
            if !self.names.iter().any(|h| h == n) {
                return Err(format!("\\k<{n}> names a group the pattern does not have"));
            }
        }
        self.prog.groups = self.groups as usize;
        if self.named {
            self.names.resize(self.groups as usize, String::new());
            self.prog.names = self.names.clone();
        }
        Ok(())
    }

    /// A group's name after `(?<` or `\k<`, up to the `>`.
    fn group_name(&mut self, out: &mut String) -> bool {
        out.clear();
        let start = self.i;
        while self.i < self.p.len() && !is(self.p[self.i], '>') {
            let c = self.p[self.i];
            let ok = c >= 0x80
                || is(c, '$')
                || is(c, '_')
                || (0x61..=0x7A).contains(&c)
                || (0x41..=0x5A).contains(&c)
                || (self.i > start && (0x30..=0x39).contains(&c));
            if !ok {
                return self.fail("a group's name is a letter, '$' or '_', then those and digits");
            }
            out.push_str(&utf8(c));
            self.i += 1;
        }
        if !self.at('>') || out.is_empty() {
            return self.fail("a group's name ends with '>'");
        }
        self.i += 1;
        true
    }

    /// \p{name}, \p{name=value} and \P{...}, the cursor on the 'p'.
    fn property(&mut self, r: &mut Vec<Range>) -> bool {
        let neg = is(self.p[self.i], 'P');
        self.i += 1;
        if !self.at('{') {
            return self.fail("\\p takes a property in braces: \\p{L}, \\p{Script=Greek}");
        }
        self.i += 1;
        let (mut name, mut value) = (String::new(), String::new());
        let mut in_value = false;
        while self.i < self.p.len() && !is(self.p[self.i], '}') {
            let c = self.p[self.i];
            self.i += 1;
            if is(c, '=') && !in_value {
                in_value = true;
                continue;
            }
            let ok = (0x61..=0x7A).contains(&c) || (0x41..=0x5A).contains(&c) || (0x30..=0x39).contains(&c) || is(c, '_');
            if !ok {
                return self.fail("\\p{...} holds a property's name, and '=' and a value");
            }
            if in_value { &mut value } else { &mut name }.push(c as u8 as char);
        }
        if !self.at('}') || name.is_empty() || (in_value && value.is_empty()) {
            return self.fail("\\p{...} holds a property's name, and '=' and a value");
        }
        self.i += 1;
        match crate::props_lookup(&name, &value) {
            Ok(got) => {
                r.extend(if neg { complement(got) } else { got });
                true
            }
            Err(why) => self.fail(why),
        }
    }

    fn alt(&mut self, out: &mut Node, depth: i32) -> bool {
        if depth > 200 {
            return self.fail("the pattern nests too deeply");
        }
        let mut first = Node::default();
        if !self.concat(&mut first, depth) {
            return false;
        }
        if !self.at('|') {
            *out = first;
            return true;
        }
        out.kind = Kind::Alt;
        out.kids.push(first);
        while self.at('|') {
            self.i += 1;
            let mut next = Node::default();
            if !self.concat(&mut next, depth) {
                return false;
            }
            out.kids.push(next);
        }
        true
    }

    fn concat(&mut self, out: &mut Node, depth: i32) -> bool {
        out.kind = Kind::Cat;
        while self.i < self.p.len() && !is(self.p[self.i], '|') && !is(self.p[self.i], ')') {
            let mut piece = Node::default();
            if !self.quantified(&mut piece, depth) {
                return false;
            }
            if piece.kind != Kind::Empty {
                out.kids.push(piece);
            }
        }
        true
    }

    /// {n}, {n,}, {n,m}: None (and the cursor untouched) when what follows '{' is not
    /// one, and then the brace is a character, as JavaScript reads it.
    fn braces(&mut self) -> Option<(i32, i32)> {
        let p = self.p;
        let mut j = self.i + 1;
        let number = |j: &mut usize| -> Option<i32> {
            let s = *j;
            let mut n: i64 = 0;
            while *j < p.len() && (0x30..=0x39).contains(&p[*j]) {
                n = (n * 10 + (p[*j] - 0x30) as i64).min(100000);
                *j += 1;
            }
            (*j > s).then_some(n as i32)
        };
        let lo = number(&mut j)?;
        let mut hi = lo;
        if j < p.len() && is(p[j], ',') {
            j += 1;
            hi = number(&mut j).unwrap_or(-1);
        }
        if j >= p.len() || !is(p[j], '}') {
            return None;
        }
        self.i = j + 1;
        Some((lo, hi))
    }

    fn quantified(&mut self, out: &mut Node, depth: i32) -> bool {
        let atom_at = self.i;
        let mut a = Node::default();
        if !self.atom(&mut a, depth) {
            return false;
        }
        let (lo, hi);
        if self.at('*') {
            (lo, hi) = (0, -1);
            self.i += 1;
        } else if self.at('+') {
            (lo, hi) = (1, -1);
            self.i += 1;
        } else if self.at('?') {
            (lo, hi) = (0, 1);
            self.i += 1;
        } else if self.at('{')
            && let Some((l, h)) = self.braces()
        {
            if h >= 0 && h < l {
                return self.fail(format!("{{{l},{h}}}: the numbers are out of order"));
            }
            (lo, hi) = (l, h);
        } else {
            *out = a;
            return true;
        }
        if matches!(a.kind, Kind::Bol | Kind::Eol | Kind::WordB | Kind::Look) || self.i - 1 == atom_at {
            return self.fail("nothing to repeat");
        }
        let mut r = Node { kind: Kind::Repeat, min: lo, max: hi, ..Node::default() };
        if self.at('?') {
            r.greedy = false;
            self.i += 1;
        }
        r.kids.push(a);
        *out = r;
        true
    }

    fn add_class(&mut self, mut ranges: Vec<Range>) -> i32 {
        normalize(&mut ranges);
        if self.prog.flags & flag::IGNORE_CASE != 0 {
            close_over_canon(&mut ranges, self.prog.flags & flag::UNICODE != 0);
        }
        self.prog.classes.push(ranges);
        self.prog.classes.len() as i32 - 1
    }

    /// An escape's character, after the backslash: None when it is none (a class escape
    /// or a back reference: the cursor is put back on it), or on an error (`err` set).
    fn escaped_char(&mut self) -> Option<u32> {
        if self.i >= self.p.len() {
            self.fail("a pattern cannot end with '\\'");
            return None;
        }
        let c = self.p[self.i];
        self.i += 1;
        match char::from_u32(c).unwrap_or('\0') {
            'n' => return Some(0x0A),
            'r' => return Some(0x0D),
            't' => return Some(0x09),
            'v' => return Some(0x0B),
            'f' => return Some(0x0C),
            '0' => {
                if self.i < self.p.len() && (0x30..=0x39).contains(&self.p[self.i]) {
                    self.fail("octal escapes are not supported");
                    return None;
                }
                return Some(0);
            }
            'c' => {
                if self.i < self.p.len() && char::from_u32(self.p[self.i]).is_some_and(|x| x.is_ascii_alphabetic()) {
                    let v = self.p[self.i] % 32;
                    self.i += 1;
                    return Some(v);
                }
                self.fail("\\c takes a letter");
                return None;
            }
            'x' => {
                if self.i + 1 < self.p.len() && hex(self.p[self.i]) >= 0 && hex(self.p[self.i + 1]) >= 0 {
                    let v = (hex(self.p[self.i]) * 16 + hex(self.p[self.i + 1])) as u32;
                    self.i += 2;
                    return Some(v);
                }
                self.fail("\\x takes two hexadecimal digits");
                return None;
            }
            'u' => {
                if self.at('{') {
                    self.i += 1;
                    let mut v: u32 = 0;
                    let mut n = 0;
                    while self.i < self.p.len() && hex(self.p[self.i]) >= 0 {
                        v = v * 16 + hex(self.p[self.i]) as u32;
                        self.i += 1;
                        if v > 0x10FFFF {
                            self.fail("\\u{...} is past U+10FFFF");
                            return None;
                        }
                        n += 1;
                    }
                    if n == 0 || !self.at('}') {
                        self.fail("\\u{...} takes hexadecimal digits and a '}'");
                        return None;
                    }
                    self.i += 1;
                    return Some(v);
                }
                if self.i + 3 < self.p.len() && (0..4).all(|k| hex(self.p[self.i + k]) >= 0) {
                    let v = (0..4).fold(0u32, |acc, k| acc << 4 | hex(self.p[self.i + k]) as u32);
                    self.i += 4;
                    return Some(v);
                }
                self.fail("\\u takes four hexadecimal digits, or {...}");
                return None;
            }
            _ => {}
        }
        if (0x61..=0x7A).contains(&c) || (0x41..=0x5A).contains(&c) || (0x31..=0x39).contains(&c) {
            self.i -= 1;
            return None; // a class escape or a back reference: not a character
        }
        Some(c) // \/ \. \\ \( and any other punctuation, or a character as it is
    }

    /// \d \D \w \W \s \S: its ranges, and whether it was one.
    fn class_escape(&self, c: u32, r: &mut Vec<Range>) -> bool {
        let mut base = vec![];
        match char::from_u32(c).unwrap_or('\0') {
            'd' | 'D' => digit_ranges(&mut base),
            'w' | 'W' => {
                word_ranges(&mut base);
                // with i and u, JavaScript's word characters are those whose fold is
                // one: U+017F (s) and U+212A (k) too
                if self.prog.flags & flag::IGNORE_CASE != 0 && self.prog.flags & flag::UNICODE != 0 {
                    base.push(Range { lo: 0x17F, hi: 0x17F });
                    base.push(Range { lo: 0x212A, hi: 0x212A });
                }
            }
            's' | 'S' => space_ranges(&mut base),
            _ => return false,
        }
        if matches!(char::from_u32(c), Some('D' | 'W' | 'S')) {
            base = complement(base);
        }
        r.extend(base);
        true
    }

    fn set(&mut self, out: &mut Node) -> bool {
        self.i += 1; // '['
        let mut neg = false;
        if self.at('^') {
            neg = true;
            self.i += 1;
        }
        let mut r: Vec<Range> = vec![];
        while self.i < self.p.len() && !is(self.p[self.i], ']') {
            let lo;
            if is(self.p[self.i], '\\') {
                self.i += 1;
                if self.i < self.p.len() && self.class_escape(self.p[self.i], &mut r) {
                    self.i += 1;
                    continue;
                }
                if self.i < self.p.len() && (is(self.p[self.i], 'p') || is(self.p[self.i], 'P')) {
                    if !self.property(&mut r) {
                        return false;
                    }
                    continue;
                }
                if self.i < self.p.len() && is(self.p[self.i], 'b') {
                    self.i += 1;
                    lo = 0x08; // [\b] is a backspace
                } else if self.i < self.p.len() && is(self.p[self.i], '-') {
                    self.i += 1;
                    lo = '-' as u32;
                } else {
                    match self.escaped_char() {
                        Some(v) => lo = v,
                        None => {
                            let msg = if self.err.is_empty() {
                                format!("\\{} is not an escape a class takes", utf8(self.p.get(self.i).copied().unwrap_or(0)))
                            } else {
                                self.err.clone()
                            };
                            return self.fail(msg);
                        }
                    }
                }
            } else {
                lo = self.p[self.i];
                self.i += 1;
            }
            if self.at('-') && self.i + 1 < self.p.len() && !is(self.p[self.i + 1], ']') {
                self.i += 1; // '-'
                let hi;
                if is(self.p[self.i], '\\') {
                    self.i += 1;
                    let mut probe = vec![];
                    if self.i < self.p.len()
                        && (self.class_escape(self.p[self.i], &mut probe) || is(self.p[self.i], 'p') || is(self.p[self.i], 'P'))
                    {
                        return self.fail("a range cannot end in a class such as \\d");
                    }
                    match self.escaped_char() {
                        Some(v) => hi = v,
                        None => {
                            let msg = if self.err.is_empty() { "a bad escape in a range".to_string() } else { self.err.clone() };
                            return self.fail(msg);
                        }
                    }
                } else {
                    hi = self.p[self.i];
                    self.i += 1;
                }
                if hi < lo {
                    return self.fail(format!("[{}-{}]: the range is out of order", utf8(lo), utf8(hi)));
                }
                r.push(Range { lo, hi });
            } else {
                r.push(Range { lo, hi: lo });
            }
        }
        if !self.at(']') {
            return self.fail("an unterminated character class");
        }
        self.i += 1;
        normalize(&mut r);
        out.kind = Kind::Class;
        out.neg = neg;
        out.index = self.add_class(r);
        true
    }

    fn atom(&mut self, out: &mut Node, depth: i32) -> bool {
        let c = self.p[self.i];
        match char::from_u32(c).unwrap_or('\0') {
            '(' => {
                self.i += 1;
                let mut group = Node { kind: Kind::Group, ..Node::default() };
                if self.at('?') {
                    self.i += 1;
                    if self.at(':') {
                        self.i += 1;
                    } else if self.at('=') || self.at('!') {
                        group.kind = Kind::Look;
                        group.neg = is(self.p[self.i], '!');
                        self.i += 1;
                    } else if self.at('<')
                        && self.i + 1 < self.p.len()
                        && (is(self.p[self.i + 1], '=') || is(self.p[self.i + 1], '!'))
                    {
                        group.kind = Kind::Look;
                        group.behind = true;
                        group.neg = is(self.p[self.i + 1], '!');
                        self.i += 2;
                    } else if self.at('<') {
                        self.i += 1;
                        let mut name = String::new();
                        if !self.group_name(&mut name) {
                            return false;
                        }
                        if self.names.contains(&name) {
                            return self.fail(format!("the group name '{name}' is given twice"));
                        }
                        group.index = self.groups;
                        self.groups += 1;
                        self.names.resize(self.groups as usize, String::new());
                        self.names[group.index as usize] = name;
                    } else {
                        return self.fail("(? must be followed by :, =, !, <=, <! or <name>");
                    }
                } else {
                    group.index = self.groups;
                    self.groups += 1;
                }
                let mut inner = Node::default();
                if !self.alt(&mut inner, depth + 1) {
                    return false;
                }
                if !self.at(')') {
                    return self.fail("an unterminated group");
                }
                self.i += 1;
                group.kids.push(inner);
                *out = group;
                true
            }
            '[' => self.set(out),
            '.' => {
                self.i += 1;
                out.kind = Kind::Any;
                true
            }
            '^' => {
                self.i += 1;
                out.kind = Kind::Bol;
                true
            }
            '$' => {
                self.i += 1;
                out.kind = Kind::Eol;
                true
            }
            '*' | '+' | '?' => self.fail("nothing to repeat"),
            '{' => {
                let save = self.i;
                if self.braces().is_some() {
                    self.i = save;
                    return self.fail("nothing to repeat");
                }
                self.i += 1;
                out.kind = Kind::Char;
                out.c = '{' as u32;
                true
            }
            '\\' => {
                self.i += 1;
                if self.i >= self.p.len() {
                    return self.fail("a pattern cannot end with '\\'");
                }
                let e = self.p[self.i];
                if is(e, 'b') || is(e, 'B') {
                    self.i += 1;
                    out.kind = Kind::WordB;
                    out.neg = is(e, 'B');
                    return true;
                }
                let mut r = vec![];
                if self.class_escape(e, &mut r) {
                    self.i += 1;
                    out.kind = Kind::Class;
                    out.index = self.add_class(r);
                    return true;
                }
                if (0x31..=0x39).contains(&e) {
                    let mut n = 0;
                    while self.i < self.p.len() && (0x30..=0x39).contains(&self.p[self.i]) && n < 10 {
                        n = n * 10 + (self.p[self.i] - 0x30) as i32;
                        self.i += 1;
                    }
                    out.kind = Kind::BackRef;
                    out.index = n;
                    self.backrefs.push(n);
                    return true;
                }
                if is(e, 'k') {
                    if !self.named {
                        return self.fail("\\k<name> names a group, and this pattern names none");
                    }
                    self.i += 1;
                    if !self.at('<') {
                        return self.fail("\\k takes a group's name: \\k<name>");
                    }
                    self.i += 1;
                    let mut name = String::new();
                    if !self.group_name(&mut name) {
                        return false;
                    }
                    out.kind = Kind::BackRef;
                    out.name = name.clone();
                    self.name_refs.push(name);
                    return true;
                }
                if is(e, 'p') || is(e, 'P') {
                    let mut pr = vec![];
                    if !self.property(&mut pr) {
                        return false;
                    }
                    normalize(&mut pr);
                    out.kind = Kind::Class;
                    out.index = self.add_class(pr);
                    return true;
                }
                match self.escaped_char() {
                    Some(ch) => {
                        out.kind = Kind::Char;
                        out.c = ch;
                        true
                    }
                    None => {
                        let msg = if self.err.is_empty() { format!("\\{} is not a known escape", utf8(e)) } else { self.err.clone() };
                        self.fail(msg)
                    }
                }
            }
            _ => {
                self.i += 1;
                out.kind = Kind::Char;
                out.c = c;
                true
            }
        }
    }
}

/// Under i, a class takes in the canonical form of every member, so a character matches
/// when it or its canon() is in it. Only the code points canon() moves are looked at.
fn close_over_canon(r: &mut Vec<Range>, unicode: bool) {
    let moved = cased(unicode);
    let n = r.len();
    for i in 0..n {
        let (lo, hi) = (r[i].lo, r[i].hi);
        let start = moved.partition_point(|&m| m < lo);
        for &m in moved[start..].iter().take_while(|&&m| m <= hi) {
            let k = canon(m, unicode);
            if k < lo || k > hi {
                r.push(Range { lo: k, hi: k });
            }
        }
    }
    if r.len() != n {
        normalize(r);
    }
}

fn nullable(n: &Node) -> bool {
    match n.kind {
        Kind::Char | Kind::Any | Kind::Class => false,
        Kind::Cat => n.kids.iter().all(nullable),
        Kind::Alt => n.kids.iter().any(nullable),
        Kind::Repeat => n.min == 0 || nullable(&n.kids[0]),
        Kind::Group => nullable(&n.kids[0]),
        _ => true,
    }
}

struct Emitter<'a> {
    p: &'a mut Program,
    icase: bool,
    /// inside a lookbehind: matching right to left
    back: bool,
}

impl Emitter<'_> {
    fn here(&self) -> i32 {
        self.p.code.len() as i32
    }

    fn put(&mut self, op: Op, neg: bool, a: i32, b: i32) -> i32 {
        self.p.code.push(Inst { op, neg, a, b });
        self.here() - 1
    }

    fn emit(&mut self, n: &Node) -> bool {
        if self.p.code.len() > MAX_CODE {
            return false;
        }
        match n.kind {
            Kind::Empty => true,
            Kind::Char => {
                let c = if self.icase { canon(n.c, self.p.flags & flag::UNICODE != 0) } else { n.c };
                self.put(if self.back { Op::CharB } else { Op::Char }, false, c as i32, 0);
                true
            }
            Kind::Any => {
                self.put(if self.back { Op::AnyB } else { Op::Any }, false, 0, 0);
                true
            }
            Kind::Class => {
                self.put(if self.back { Op::ClassB } else { Op::Class }, n.neg, n.index, 0);
                true
            }
            Kind::Bol => {
                self.put(Op::Bol, false, 0, 0);
                true
            }
            Kind::Eol => {
                self.put(Op::Eol, false, 0, 0);
                true
            }
            Kind::WordB => {
                self.put(Op::WordB, n.neg, 0, 0);
                true
            }
            Kind::BackRef => {
                let mut g = n.index;
                if g < 0 {
                    g = self.p.names.iter().position(|x| *x == n.name).map_or(-1, |k| k as i32);
                }
                self.put(if self.back { Op::BackRefB } else { Op::BackRef }, false, g, 0);
                true
            }
            // matched backwards, a sequence is matched from its last piece
            Kind::Cat => {
                if self.back {
                    n.kids.iter().rev().all(|k| self.emit(k))
                } else {
                    n.kids.iter().all(|k| self.emit(k))
                }
            }
            // ...and a group's end is reached before its start
            Kind::Group => {
                if n.index >= 0 {
                    self.put(Op::Save, false, 2 * n.index + i32::from(self.back), 0);
                }
                if !self.emit(&n.kids[0]) {
                    return false;
                }
                if n.index >= 0 {
                    self.put(Op::Save, false, 2 * n.index + i32::from(!self.back), 0);
                }
                true
            }
            // a lookahead's body runs forwards and a lookbehind's backwards, from the
            // position, whichever way the pattern around it runs
            Kind::Look => {
                let look = self.put(Op::Look, n.neg, 0, 0);
                let outer = self.back;
                self.back = n.behind;
                let ok = self.emit(&n.kids[0]);
                self.back = outer;
                if !ok {
                    return false;
                }
                self.put(Op::LookEnd, false, 0, 0);
                self.p.code[look as usize].a = self.here();
                true
            }
            Kind::Alt => {
                let mut jumps = vec![];
                for (i, kid) in n.kids.iter().enumerate() {
                    let last = i + 1 == n.kids.len();
                    let split = if last { -1 } else { self.put(Op::Split, false, 0, 0) };
                    if split >= 0 {
                        self.p.code[split as usize].a = self.here();
                    }
                    if !self.emit(kid) {
                        return false;
                    }
                    if !last {
                        jumps.push(self.put(Op::Jmp, false, 0, 0));
                        self.p.code[split as usize].b = self.here();
                    }
                }
                let end = self.here();
                for j in jumps {
                    self.p.code[j as usize].a = end;
                }
                true
            }
            Kind::Repeat => self.repeat(n),
        }
    }

    /// A Split whose preferred branch is the body when greedy.
    fn branch(&mut self, split: i32, body: i32, out: i32, greedy: bool) {
        let s = &mut self.p.code[split as usize];
        (s.a, s.b) = if greedy { (body, out) } else { (out, body) };
    }

    /// The capture groups inside `n`: [lo, hi).
    fn groups_in(n: &Node, lo: &mut i32, hi: &mut i32) {
        if n.kind == Kind::Group && n.index >= 0 {
            if *lo < 0 || n.index < *lo {
                *lo = n.index;
            }
            if n.index + 1 > *hi {
                *hi = n.index + 1;
            }
        }
        for k in &n.kids {
            Self::groups_in(k, lo, hi);
        }
    }

    fn repeat(&mut self, n: &Node) -> bool {
        let kid = &n.kids[0];
        // each pass starts with the kid's groups unset (ECMAScript's RepeatMatcher)
        let (mut glo, mut ghi) = (-1, -1);
        Self::groups_in(kid, &mut glo, &mut ghi);
        let pass = |e: &mut Self| {
            if glo >= 0 && glo < ghi {
                e.put(Op::Reset, false, 2 * glo, 2 * ghi);
            }
            e.emit(kid)
        };
        for _ in 0..n.min {
            if !pass(self) {
                return false;
            }
        }
        if n.max < 0 {
            // L: split(body, out); [mark r]; body; [progress r]; jmp L; out:
            let guard = nullable(kid);
            let reg = if guard {
                self.p.regs += 1;
                self.p.regs as i32 - 1
            } else {
                -1
            };
            let lp = self.put(Op::Split, false, 0, 0);
            let body = self.here();
            if guard {
                self.put(Op::Mark, false, reg, 0);
            }
            if !pass(self) {
                return false;
            }
            if guard {
                self.put(Op::Progress, false, reg, 0);
            }
            self.put(Op::Jmp, false, lp, 0);
            let out = self.here();
            self.branch(lp, body, out, n.greedy);
            return true;
        }
        // up to max - min more, each optional; an optional pass that matched nothing
        // fails, as the starred loop's does
        let guard = nullable(kid);
        let reg = if guard && n.max > n.min {
            self.p.regs += 1;
            self.p.regs as i32 - 1
        } else {
            -1
        };
        let mut splits = vec![];
        for _ in n.min..n.max {
            splits.push(self.put(Op::Split, false, 0, 0));
            if guard {
                self.put(Op::Mark, false, reg, 0);
            }
            if !pass(self) {
                return false;
            }
            if guard {
                self.put(Op::Progress, false, reg, 0);
            }
            if self.p.code.len() > MAX_CODE {
                return false;
            }
        }
        let out = self.here();
        for s in splits {
            self.branch(s, s + 1, out, n.greedy);
        }
        true
    }
}

/// Parses just the flags ("gimsuy"); an error for a letter that is none, or one given
/// twice.
pub fn parse_flags(flags: &str) -> Result<u8, String> {
    let mut out = 0u8;
    for f in flags.chars() {
        let bit = match f {
            'g' => flag::GLOBAL,
            'i' => flag::IGNORE_CASE,
            'm' => flag::MULTILINE,
            's' => flag::DOT_ALL,
            'u' => flag::UNICODE,
            'y' => flag::STICKY,
            _ => return Err(format!("'{f}' is not a flag; a regexp takes g, i, m, s, u and y")),
        };
        if out & bit != 0 {
            return Err(format!("the flag '{f}' is given twice"));
        }
        out |= bit;
    }
    Ok(out)
}

/// Parses `pattern` (JavaScript syntax) with `flags`. rdilc and the runtime both call
/// this, so a literal and a pattern built while running mean the same.
pub fn parse(pattern: &str, flags: &str) -> Result<Program, String> {
    let mut out = Program { flags: parse_flags(flags)?, ..Program::default() };
    let p: Vec<u32> = pattern.chars().map(|c| c as u32).collect();
    let mut root = Node::default();
    {
        let mut parser = Parser {
            p: &p,
            prog: &mut out,
            i: 0,
            groups: 1,
            backrefs: vec![],
            names: vec![],
            name_refs: vec![],
            named: false,
            err: String::new(),
        };
        parser.parse(&mut root)?;
    }
    let icase = out.flags & flag::IGNORE_CASE != 0;
    out.code.push(Inst { op: Op::Save, neg: false, a: 0, b: 0 });
    {
        let mut e = Emitter { p: &mut out, icase, back: false };
        if !e.emit(&root) {
            return Err("the pattern is too large once its repetitions are written out".into());
        }
    }
    out.code.push(Inst { op: Op::Save, neg: false, a: 1, b: 0 });
    out.code.push(Inst::new(Op::Match));
    Ok(out)
}
