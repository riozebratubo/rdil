//! Regular expressions (dil_sema.cpp's section of that name): a RegularExpressionValidator's
//! pattern, compiled here into the instructions the runtime's RegexProgram matches with, so
//! the device carries a matcher and no parser.
//!
//! The subset is what input patterns are written with: literals and escapes, '.', classes
//! and negated classes, \d \D \w \W \s \S, * + ? {n} {n,} {n,m} (a lazy '?' after one
//! changes nothing, since the whole text is matched), groups, (?: ) groups and alternation,
//! '^' at the start and '$' at the end, and the flag i. Anything else is refused by name.

use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum Kind {
    #[default]
    Empty,
    Set,
    #[allow(dead_code)] // as in dilc: emitted for, never made (`.` is a negated Set)
    Any,
    Concat,
    Alt,
    Repeat,
}

#[derive(Clone, Debug, Default)]
struct RegexNode {
    kind: Kind,
    /// Set
    ranges: Vec<(u32, u32)>,
    neg: bool,
    /// Concat, Alt; Repeat's one
    kids: Vec<RegexNode>,
    min: i32,
    /// -1: no limit
    max: i32,
}

struct RegexParser<'a> {
    p: &'a [u32],
    icase: bool,
    i: usize,
    err: String,
}

/// The pairs (c, upper) of every code point whose simple upper case is another one, as
/// JavaScript's Canonicalize takes it without the u flag: a code point at 128 or above
/// never becomes one below (U+017F is not 'S'). Made once, from rdil-text's tables.
fn case_pairs() -> &'static [(u32, u32)] {
    static PAIRS: OnceLock<Vec<(u32, u32)>> = OnceLock::new();
    PAIRS.get_or_init(|| {
        let mut out = Vec::new();
        for c in 0..=0x10FFFFu32 {
            let Some(ch) = char::from_u32(c) else { continue }; // not the surrogates
            let u = rdil_text::unicode::simple_upper(ch) as u32;
            if u != c && !(c >= 128 && u < 128) {
                out.push((c, u));
            }
        }
        out
    })
}

fn in_ranges(r: &[(u32, u32)], c: u32) -> bool {
    r.iter().any(|x| c >= x.0 && c <= x.1)
}

/// One of \d \w \s and their capitals, into `r`; true for a capital (the class negated).
/// \s is JavaScript's: its white space and line terminators, Unicode's spaces among them.
fn class_escape(c: u32, r: &mut Vec<(u32, u32)>) -> Option<bool> {
    let neg = matches!(c, 0x44 | 0x57 | 0x53); // D W S
    match char::from_u32(c)? {
        'd' | 'D' => r.push((b'0' as u32, b'9' as u32)),
        'w' | 'W' => {
            r.push((b'0' as u32, b'9' as u32));
            r.push((b'A' as u32, b'Z' as u32));
            r.push((b'_' as u32, b'_' as u32));
            r.push((b'a' as u32, b'z' as u32));
        }
        's' | 'S' => {
            r.extend_from_slice(&[
                (9, 13),
                (0x20, 0x20),
                (0xA0, 0xA0),
                (0x1680, 0x1680),
                (0x2000, 0x200A),
                (0x2028, 0x2029),
                (0x202F, 0x202F),
                (0x205F, 0x205F),
                (0x3000, 0x3000),
                (0xFEFF, 0xFEFF),
            ]);
        }
        _ => return None,
    }
    Some(neg)
}

fn complement(mut r: Vec<(u32, u32)>) -> Vec<(u32, u32)> {
    r.sort();
    let mut out = Vec::new();
    let mut next = 0u32;
    for x in &r {
        if x.0 > next {
            out.push((next, x.0 - 1));
        }
        if x.1 + 1 > next {
            next = x.1 + 1;
        }
    }
    if next <= 0x10FFFF {
        out.push((next, 0x10FFFF));
    }
    out
}

fn hex(c: u32) -> i32 {
    char::from_u32(c).and_then(|c| c.to_digit(16)).map_or(-1, |d| d as i32)
}

impl RegexParser<'_> {
    fn parse(&mut self, out: &mut RegexNode) -> Result<(), String> {
        let ok = self.alt(out, 0) && (self.i == self.p.len() || self.fail("an unmatched ')'"));
        if ok { Ok(()) } else { Err(self.err.clone()) }
    }

    fn fail(&mut self, why: &str) -> bool {
        if self.err.is_empty() {
            self.err = why.to_string();
        }
        false
    }

    fn at_end(&self) -> bool {
        self.i >= self.p.len()
    }

    fn peek(&self) -> u32 {
        if self.at_end() { 0 } else { self.p[self.i] }
    }

    fn alt(&mut self, out: &mut RegexNode, depth: i32) -> bool {
        if depth > 50 {
            return self.fail("groups nest too deeply");
        }
        let mut first = RegexNode::default();
        if !self.concat(&mut first, depth) {
            return false;
        }
        if self.peek() != b'|' as u32 {
            *out = first;
            return true;
        }
        out.kind = Kind::Alt;
        out.kids.push(first);
        while self.peek() == b'|' as u32 {
            self.i += 1;
            let mut next = RegexNode::default();
            if !self.concat(&mut next, depth) {
                return false;
            }
            out.kids.push(next);
        }
        true
    }

    fn concat(&mut self, out: &mut RegexNode, depth: i32) -> bool {
        out.kind = Kind::Concat;
        while !self.at_end() && self.peek() != b'|' as u32 && self.peek() != b')' as u32 {
            let mut piece = RegexNode::default();
            if !self.repeat(&mut piece, depth) {
                return false;
            }
            if piece.kind != Kind::Empty {
                out.kids.push(piece);
            }
        }
        true
    }

    fn number(&mut self, n: &mut i32) -> bool {
        let is_digit = |c: u32| (b'0' as u32..=b'9' as u32).contains(&c);
        if self.at_end() || !is_digit(self.peek()) {
            return false;
        }
        *n = 0;
        while !self.at_end() && is_digit(self.peek()) {
            *n = *n * 10 + (self.peek() - b'0' as u32) as i32;
            if *n > 1000 {
                return self.fail("a count past 1000");
            }
            self.i += 1;
        }
        true
    }

    fn repeat(&mut self, out: &mut RegexNode, depth: i32) -> bool {
        let mut a = RegexNode::default();
        if !self.atom(&mut a, depth) {
            return false;
        }
        let mut quantified = false;
        loop {
            let (min, max);
            let q = self.i;
            let c = self.peek();
            if c == b'*' as u32 {
                self.i += 1;
                (min, max) = (0, -1);
            } else if c == b'+' as u32 {
                self.i += 1;
                (min, max) = (1, -1);
            } else if c == b'?' as u32 {
                self.i += 1;
                (min, max) = (0, 1);
            } else if c == b'{' as u32 {
                self.i += 1;
                let (mut n, mut m) = (0, -1);
                if !self.number(&mut n) {
                    if !self.err.is_empty() {
                        return false;
                    }
                    self.i = q; // not a count: a literal '{', which atom() takes next time
                    break;
                }
                if self.peek() == b',' as u32 {
                    self.i += 1;
                    if !self.number(&mut m) {
                        if !self.err.is_empty() {
                            return false;
                        }
                        m = -1;
                    }
                } else {
                    m = n;
                }
                if self.peek() != b'}' as u32 {
                    return self.fail("a count that does not end in '}'");
                }
                self.i += 1;
                if m >= 0 && m < n {
                    return self.fail("a count whose maximum is below its minimum");
                }
                (min, max) = (n, m);
            } else {
                break;
            }
            if quantified {
                return self.fail("a quantifier on a quantifier");
            }
            // only `^` (and `$`) make an Empty atom: an anchor, which JavaScript will
            // not repeat either
            if a.kind == Kind::Empty {
                return self.fail("nothing to repeat");
            }
            quantified = true;
            if self.peek() == b'+' as u32 {
                return self.fail("possessive quantifiers are not supported");
            }
            if self.peek() == b'?' as u32 {
                self.i += 1; // lazy: the same, matching the whole text
            }
            a = RegexNode { kind: Kind::Repeat, min, max, kids: vec![a], ..RegexNode::default() };
        }
        *out = a;
        true
    }

    /// Flag i, as JavaScript has it: the class takes every code point whose upper case is
    /// the upper case of one in it -- [a] is [aA], [é] is [éÉ], [σ] is [σςΣ].
    fn fold_set(&self, n: &mut RegexNode) {
        if !self.icase || n.ranges.is_empty() {
            return;
        }
        let pairs = case_pairs();
        let mut r = n.ranges.clone();
        r.sort();
        // the upper cases the class holds: its own code points and the pairs' upper halves
        let mut uppers: Vec<u32> = pairs.iter().filter(|p| in_ranges(&r, p.0)).map(|p| p.1).collect();
        uppers.sort();
        uppers.dedup();
        let has_upper = |u: u32| in_ranges(&r, u) || uppers.binary_search(&u).is_ok();
        let mut extra: Vec<u32> = uppers.iter().copied().filter(|&u| !in_ranges(&r, u)).collect();
        for p in pairs {
            if !in_ranges(&r, p.0) && has_upper(p.1) {
                extra.push(p.0);
            }
        }
        extra.sort();
        extra.dedup();
        let mut i = 0;
        while i < extra.len() {
            let mut j = i;
            while j + 1 < extra.len() && extra[j + 1] == extra[j] + 1 {
                j += 1;
            }
            n.ranges.push((extra[i], extra[j]));
            i = j + 1;
        }
    }

    /// After a '\\': a single character, or None with the reason set.
    fn single_escape(&mut self) -> Option<u32> {
        if self.at_end() {
            self.fail("a pattern that ends in '\\'");
            return None;
        }
        let c = self.p[self.i];
        self.i += 1;
        let ch = char::from_u32(c).unwrap_or('\0');
        match ch {
            't' => Some(9),
            'n' => Some(10),
            'r' => Some(13),
            'f' => Some(12),
            'v' => Some(11),
            '0' => {
                // \0 alone is NUL; with octal digits, JavaScript's legacy octal escape, up
                // to three digits, at most 0377
                let (mut v, mut n) = (0u32, 1);
                while n < 3 && !self.at_end() && (b'0' as u32..=b'7' as u32).contains(&self.p[self.i]) && v * 8 + (self.p[self.i] - b'0' as u32) <= 0o377 {
                    v = v * 8 + (self.p[self.i] - b'0' as u32);
                    self.i += 1;
                    n += 1;
                }
                Some(v)
            }
            'x' | 'u' => {
                let digits = if ch == 'x' { 2 } else { 4 };
                let mut v = 0u32;
                for _ in 0..digits {
                    let h = if self.at_end() { -1 } else { hex(self.p[self.i]) };
                    if h < 0 {
                        self.fail(&format!("\\{ch} without its hex digits"));
                        return None;
                    }
                    v = v * 16 + h as u32;
                    self.i += 1;
                }
                Some(v)
            }
            'b' | 'B' => {
                self.fail("word boundaries (\\b) are not supported");
                None
            }
            'p' | 'P' => {
                self.fail("Unicode properties (\\p) are not supported");
                None
            }
            'k' => {
                self.fail("named backreferences are not supported");
                None
            }
            '1'..='9' => {
                self.fail("backreferences are not supported");
                None
            }
            c if c.is_ascii_alphabetic() => {
                self.fail(&format!("the escape \\{c} is not supported"));
                None
            }
            _ => Some(c), // an escaped punctuation character is itself
        }
    }

    fn set(&mut self, out: &mut RegexNode) -> bool {
        out.kind = Kind::Set;
        if self.peek() == b'^' as u32 {
            out.neg = true;
            self.i += 1;
        }
        let mut first = true;
        while !self.at_end() && (self.peek() != b']' as u32 || first) {
            first = false;
            let mut lo = self.p[self.i];
            self.i += 1;
            if lo == b'\\' as u32 {
                let c = self.peek();
                let mut r = Vec::new();
                if !self.at_end()
                    && let Some(neg) = class_escape(c, &mut r)
                {
                    self.i += 1;
                    out.ranges.extend(if neg { complement(r) } else { r });
                    continue;
                }
                // inside a class \b is a backspace, as in JavaScript
                if c == b'b' as u32 {
                    self.i += 1;
                    lo = 8;
                } else {
                    match self.single_escape() {
                        Some(v) => lo = v,
                        None => return false,
                    }
                }
            } else if lo == b'[' as u32 && self.peek() == b':' as u32 {
                return self.fail("POSIX classes ([:alpha:]) are not supported");
            }
            let mut hi = lo;
            if self.peek() == b'-' as u32 && self.i + 1 < self.p.len() && self.p[self.i + 1] != b']' as u32 {
                self.i += 1;
                hi = self.p[self.i];
                self.i += 1;
                if hi == b'\\' as u32 && self.peek() == b'b' as u32 {
                    self.i += 1;
                    hi = 8;
                } else if hi == b'\\' as u32 {
                    match self.single_escape() {
                        Some(v) => hi = v,
                        None => return false,
                    }
                }
                if hi < lo {
                    return self.fail("a range that runs backwards");
                }
            }
            out.ranges.push((lo, hi));
        }
        if self.at_end() {
            return self.fail("a '[' with no ']'");
        }
        self.i += 1; // ']'
        self.fold_set(out);
        true
    }

    fn atom(&mut self, out: &mut RegexNode, depth: i32) -> bool {
        let c = self.p[self.i];
        self.i += 1;
        match char::from_u32(c).unwrap_or('\0') {
            '(' => {
                if self.peek() == b'?' as u32 {
                    let n1 = self.p.get(self.i + 1).copied();
                    if n1 == Some(b':' as u32) {
                        self.i += 2;
                    } else if matches!(n1, Some(x) if x == b'=' as u32 || x == b'!' as u32 || x == b'<' as u32) {
                        return self.fail("lookarounds and named groups are not supported");
                    } else {
                        return self.fail("inline options are not supported; write the flag after the pattern");
                    }
                }
                if !self.alt(out, depth + 1) {
                    return false;
                }
                if self.peek() != b')' as u32 {
                    return self.fail("a '(' with no ')'");
                }
                self.i += 1;
                true
            }
            ')' => self.fail("an unmatched ')'"),
            '[' => self.set(out),
            '.' => {
                // JavaScript's `.` without the s flag: anything but a line terminator
                out.kind = Kind::Set;
                out.neg = true;
                out.ranges.extend_from_slice(&[(10, 10), (13, 13), (0x2028, 0x2029)]);
                true
            }
            '^' => {
                if self.i != 1 {
                    return self.fail("'^' anywhere but the start");
                }
                out.kind = Kind::Empty;
                true
            }
            '$' => {
                if self.i != self.p.len() {
                    return self.fail("'$' anywhere but the end");
                }
                out.kind = Kind::Empty;
                true
            }
            '*' | '+' | '?' => self.fail("nothing to repeat"),
            '\\' => {
                let e = self.peek();
                let mut r = Vec::new();
                if !self.at_end()
                    && let Some(neg) = class_escape(e, &mut r)
                {
                    self.i += 1;
                    out.kind = Kind::Set;
                    out.neg = neg;
                    out.ranges.extend(r);
                    self.fold_set(out);
                    return true;
                }
                let Some(ch) = self.single_escape() else { return false };
                out.kind = Kind::Set;
                out.ranges.push((ch, ch));
                self.fold_set(out);
                true
            }
            _ => {
                out.kind = Kind::Set;
                out.ranges.push((c, c));
                self.fold_set(out);
                true
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Inst {
    op: i32,
    neg: i32,
    a: i32,
    b: i32,
}

#[derive(Default)]
struct RegexCode {
    insts: Vec<Inst>,
    ranges: Vec<u32>,
    too_big: bool,
}

// the runtime RegexProgram's instruction numbers
const RE_CLASS: i32 = 0;
const RE_ANY: i32 = 1;
const RE_SPLIT: i32 = 2;
const RE_JUMP: i32 = 3;
const RE_MATCH: i32 = 4;

fn inst(op: i32, neg: i32, a: i32, b: i32) -> Inst {
    Inst { op, neg, a, b }
}

fn regex_emit(n: &RegexNode, code: &mut RegexCode) {
    if code.insts.len() > 4000 {
        code.too_big = true;
        return;
    }
    match n.kind {
        Kind::Empty => {}
        Kind::Set => {
            code.insts.push(inst(RE_CLASS, i32::from(n.neg), (code.ranges.len() / 2) as i32, n.ranges.len() as i32));
            for r in &n.ranges {
                code.ranges.push(r.0);
                code.ranges.push(r.1);
            }
        }
        Kind::Any => code.insts.push(inst(RE_ANY, 0, 0, 0)),
        Kind::Concat => {
            for k in &n.kids {
                regex_emit(k, code);
            }
        }
        Kind::Alt => {
            let mut jumps = Vec::new();
            for (i, kid) in n.kids.iter().enumerate() {
                if i + 1 == n.kids.len() {
                    regex_emit(kid, code);
                    break;
                }
                let split = code.insts.len();
                code.insts.push(inst(RE_SPLIT, 0, split as i32 + 1, 0));
                regex_emit(kid, code);
                jumps.push(code.insts.len());
                code.insts.push(inst(RE_JUMP, 0, 0, 0));
                code.insts[split].b = code.insts.len() as i32;
            }
            let end = code.insts.len() as i32;
            for j in jumps {
                code.insts[j].a = end;
            }
        }
        Kind::Repeat => {
            let kid = &n.kids[0];
            for _ in 0..n.min {
                regex_emit(kid, code);
            }
            if n.max < 0 {
                let lp = code.insts.len();
                code.insts.push(inst(RE_SPLIT, 0, lp as i32 + 1, 0));
                regex_emit(kid, code);
                code.insts.push(inst(RE_JUMP, 0, lp as i32, 0));
                code.insts[lp].b = code.insts.len() as i32;
                return;
            }
            let mut splits = Vec::new();
            for _ in n.min..n.max {
                splits.push(code.insts.len());
                code.insts.push(inst(RE_SPLIT, 0, code.insts.len() as i32 + 1, 0));
                regex_emit(kid, code);
            }
            let end = code.insts.len() as i32;
            for s in splits {
                code.insts[s].b = end;
            }
        }
    }
}

/// The pattern's code points (a byte that starts no sequence is taken as itself).
fn pattern_code_points(s: &str) -> Vec<u32> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let len = if c < 0x80 {
            1
        } else if c & 0xE0 == 0xC0 {
            2
        } else if c & 0xF0 == 0xE0 {
            3
        } else if c & 0xF8 == 0xF0 {
            4
        } else {
            1
        };
        let mut cp = if len == 1 { c as u32 } else { (c & (0x7F >> len)) as u32 };
        for k in 1..len {
            if i + k < b.len() {
                cp = (cp << 6) | (b[i + k] & 0x3F) as u32;
            }
        }
        out.push(cp);
        i += len;
    }
    out
}

/// The pattern compiled, as the constructor spells it: "<count>:<insts>|<ranges>"; the
/// reason when it is refused.
pub fn compile_regex(pattern: &str, icase: bool) -> Result<String, String> {
    let p = pattern_code_points(pattern);
    let mut root = RegexNode::default();
    RegexParser { p: &p, icase, i: 0, err: String::new() }.parse(&mut root)?;
    let mut code = RegexCode::default();
    regex_emit(&root, &mut code);
    code.insts.push(inst(RE_MATCH, 0, 0, 0));
    if code.too_big || code.insts.len() > 4000 {
        return Err("the pattern compiles to more than 4000 states".into());
    }
    // the runtime's Inst holds a class's first range and its count in 16 bits each
    if code.ranges.len() / 2 > 65535 {
        return Err("the pattern's classes hold more than 65535 ranges".into());
    }
    let mut out = format!("{}:", code.insts.len());
    for (i, x) in code.insts.iter().enumerate() {
        out += &format!("{}{{{}, {}, {}, {}}}", if i > 0 { ", " } else { "" }, x.op, x.neg, x.a, x.b);
    }
    out.push('|');
    for (i, r) in code.ranges.iter().enumerate() {
        out += &format!("{}{}", if i > 0 { ", " } else { "" }, r);
    }
    Ok(out)
}

pub fn trimmed(s: &str) -> &str {
    s.trim_matches(' ')
}

pub fn lowered(s: &str) -> String {
    s.to_ascii_lowercase()
}

/// A key's name as written in a sequence, in any case: 0 when it is none.
pub fn key_code(name: &str) -> i32 {
    rdil_core::keys::seq::code_of_name(name)
}

/// One key combination from its text: (key, modifiers), or None when it is not one.
pub fn parse_combo(text: &str) -> Option<(i32, i32)> {
    rdil_core::keys::seq::combo_of(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiles_as_dilc() {
        assert_eq!(compile_regex("[0-9]+", false).unwrap(), "5:{0, 0, 0, 1}, {2, 0, 2, 4}, {0, 0, 1, 1}, {3, 0, 1, 0}, {4, 0, 0, 0}|48, 57, 48, 57");
        assert_eq!(compile_regex("a(?=b)", false).unwrap_err(), "lookarounds and named groups are not supported");
        assert_eq!(compile_regex("^*", false).unwrap_err(), "nothing to repeat");
        let folded = compile_regex("a", true).unwrap();
        assert!(folded.ends_with("|97, 97, 65, 65"), "{folded}");
        // what dilc compiled for these (a RegularExpressionValidator, 2026-12-06)
        assert_eq!(
            compile_regex("[a-z]+", true).unwrap(),
            "5:{0, 0, 0, 2}, {2, 0, 2, 4}, {0, 0, 2, 2}, {3, 0, 1, 0}, {4, 0, 0, 0}|97, 122, 65, 90, 97, 122, 65, 90"
        );
        let s = "8192, 8202, 8232, 8233, 8239, 8239, 8287, 8287, 12288, 12288, 65279, 65279";
        let space = format!("9, 13, 32, 32, 160, 160, 5760, 5760, {s}");
        assert_eq!(
            compile_regex(r"^\d{2,4}(-[A-F\s]){0,3}$", false).unwrap(),
            format!(
                "16:{{0, 0, 0, 1}}, {{0, 0, 1, 1}}, {{2, 0, 3, 6}}, {{0, 0, 2, 1}}, {{2, 0, 5, 6}}, {{0, 0, 3, 1}}, {{2, 0, 7, 15}}, {{0, 0, 4, 1}}, {{0, 0, 5, 11}}, {{2, 0, 10, 15}}, {{0, 0, 16, 1}}, {{0, 0, 17, 11}}, {{2, 0, 13, 15}}, {{0, 0, 28, 1}}, {{0, 0, 29, 11}}, {{4, 0, 0, 0}}|48, 57, 48, 57, 48, 57, 48, 57, 45, 45, 65, 70, {space}, 45, 45, 65, 70, {space}, 45, 45, 65, 70, {space}"
            )
        );
    }
}
