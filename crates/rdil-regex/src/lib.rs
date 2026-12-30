// (a target with no operating system: the standard library is there, with a platform that
// does nothing behind it, and has to be asked for by name)
#![cfg_attr(target_os = "none", feature(restricted_std))]
//! Regular expressions (DIL's `dil_regex`): JavaScript's syntax, one backtracking
//! machine over code points.
//!
//! A pattern comes in one of two ways:
//! - written literally in a `.dil` (`/[0-9]+/g`): rdilc parses it and writes a Rust
//!   matcher for exactly that pattern (R3), made into a `Regex` by `Regex::compiled`;
//! - built while running (`RegExp(field.text, "i")`): parsed here and run by the
//!   interpreter (`Regex::new`); an app links that only with rdil's `regex` feature.
//!
//! Both are the same machine, so they answer alike. Every index (lastIndex, a match's
//! index, search's answer) counts code points.

pub mod parse;
pub mod program;
pub mod run;

#[cfg(feature = "props")]
mod props;

pub use parse::{parse, parse_flags};
pub use program::{Program, Range, flag};
pub use run::{Ctx, MatchFn, STEP_BUDGET};

use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};

/// Whether Unicode's property tables are built in (the `props` feature, the app's
/// REGEX_UNICODE): without them a `\p{...}` in a pattern made while running is no pattern.
/// (Cargo turns the feature on for a whole build when any crate in it asks: a workspace
/// test build has it through rdilc, which dil2rdil links.)
pub const PROPS: bool = cfg!(feature = "props");

/// \p{name} or \p{name=value}: the property's ranges, or why the name is none.
pub(crate) fn props_lookup(name: &str, value: &str) -> Result<Vec<Range>, String> {
    #[cfg(feature = "props")]
    {
        props::lookup(name, value)
    }
    #[cfg(not(feature = "props"))]
    {
        let _ = (name, value);
        Err("\\p{...} in a pattern made while running needs Unicode's property tables: build the app with \
             REGEX_UNICODE in place of REGEX"
            .into())
    }
}

#[derive(Clone)]
enum Matcher {
    Interpreted(Arc<Program>),
    Compiled(MatchFn),
}

/// The `regexp` value. A clone shares its program, and its lastIndex, as JavaScript's
/// regexp is one object however many names it has.
#[derive(Clone)]
pub struct Regex {
    /// the pattern as written
    pub source: String,
    /// the flag letters as written
    pub flags: String,
    /// why it is not valid, when it is not
    pub error: Option<String>,
    matcher: Option<Matcher>,
    groups: usize,
    bits: u8,
    names: Option<Arc<[String]>>,
    last: Arc<AtomicI32>,
}

/// The `regexp` nothing was given: no pattern, and it matches nothing.
impl Default for Regex {
    fn default() -> Self {
        Regex { source: String::new(), flags: String::new(), error: None, matcher: None, groups: 1, bits: 0, names: None, last: Arc::new(AtomicI32::new(0)) }
    }
}

impl core::fmt::Debug for Regex {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "/{}/{}", self.source, self.flags)
    }
}

impl PartialEq for Regex {
    fn eq(&self, o: &Self) -> bool {
        self.source == o.source && self.flags == o.flags
    }
}

/// What `exec` and `match_all` give: JavaScript's match array, typed. `index` is where
/// the match starts in code points, -1 for none; `captures` is the match and each group
/// ("" for one that took no part).
#[derive(Clone, Debug, Default)]
pub struct RegexMatch {
    pub index: i32,
    pub input: String,
    pub captures: Vec<String>,
    pub names: Option<Arc<[String]>>,
}

impl PartialEq for RegexMatch {
    fn eq(&self, o: &Self) -> bool {
        self.index == o.index && self.input == o.input && self.captures == o.captures
    }
}

impl RegexMatch {
    pub fn found(&self) -> bool {
        self.index >= 0
    }

    /// A group by its name: "" when the pattern names none so.
    pub fn group(&self, name: &str) -> &str {
        if let Some(names) = &self.names {
            for (g, n) in names.iter().enumerate() {
                if n == name && g < self.captures.len() {
                    return &self.captures[g];
                }
            }
        }
        ""
    }
}

/// The subject as code points, and each one's byte offset (one more at the end).
struct Subject {
    cps: Vec<u32>,
    bytes: Vec<usize>,
}

impl Subject {
    fn new(s: &str) -> Self {
        let mut cps = Vec::with_capacity(s.len());
        let mut bytes = Vec::with_capacity(s.len() + 1);
        for (i, c) in s.char_indices() {
            bytes.push(i);
            cps.push(c as u32);
        }
        bytes.push(s.len());
        Subject { cps, bytes }
    }
    fn n(&self) -> i32 {
        self.cps.len() as i32
    }
}

impl Regex {
    /// `RegExp(pattern, flags)` built while running. An invalid one keeps its `error`
    /// and matches nothing.
    pub fn new(pattern: &str, flags: &str) -> Regex {
        let mut r = Regex {
            source: pattern.into(),
            flags: flags.into(),
            error: None,
            matcher: None,
            groups: 1,
            bits: 0,
            names: None,
            last: Arc::new(AtomicI32::new(0)),
        };
        match parse::parse(pattern, flags) {
            Err(e) => r.error = Some(e),
            Ok(prog) => {
                r.groups = prog.groups;
                r.bits = prog.flags;
                if !prog.names.is_empty() {
                    r.names = Some(prog.names.clone().into());
                }
                r.matcher = Some(Matcher::Interpreted(Arc::new(prog)));
            }
        }
        r
    }

    /// A literal rdilc compiled: its matcher, its group count, its flag bits, and its
    /// groups' names ("" for an unnamed one), or None when it names none.
    pub fn compiled(source: &str, flags: &str, f: MatchFn, groups: usize, bits: u8, names: Option<&[&str]>) -> Regex {
        Regex {
            source: source.into(),
            flags: flags.into(),
            error: None,
            matcher: Some(Matcher::Compiled(f)),
            groups,
            bits,
            names: names.map(|n| n.iter().map(|s| s.to_string()).collect()),
            last: Arc::new(AtomicI32::new(0)),
        }
    }

    /// A literal with g or y, evaluated: JavaScript makes a new regexp object each time,
    /// so its lastIndex starts at 0.
    pub fn fresh(&self) -> Regex {
        let mut r = self.clone();
        r.last = Arc::new(AtomicI32::new(0));
        r
    }

    pub fn is_valid(&self) -> bool {
        self.matcher.is_some()
    }

    /// JavaScript's lastIndex.
    pub fn last_index(&self) -> i32 {
        self.last.load(Ordering::Relaxed)
    }

    pub fn set_last_index(&self, v: i32) {
        self.last.store(v, Ordering::Relaxed)
    }

    pub fn groups(&self) -> usize {
        self.groups
    }

    fn stateful(&self) -> bool {
        self.bits & (flag::GLOBAL | flag::STICKY) != 0
    }

    /// The first match starting at `from` or later (exactly there when sticky, unless
    /// `scan`: split ignores the sticky flag). `steps` is the budget, refilled after a
    /// search that found one.
    fn find(&self, sub: &Subject, from: i32, caps: &mut Vec<i32>, steps: &mut i64, scan: bool) -> bool {
        let Some(m) = &self.matcher else { return false };
        caps.clear();
        caps.resize(2 * self.groups, -1);
        let (f, prog): (MatchFn, Option<&Program>) = match m {
            Matcher::Interpreted(p) => (run::interpret, Some(p)),
            Matcher::Compiled(f) => (*f, None),
        };
        let last = if self.bits & flag::STICKY != 0 && !scan { from } else { sub.n() };
        let mut c = Ctx { s: &sub.cps, start: from, caps, prog, steps: *steps };
        let mut start = from;
        while start <= last {
            c.caps.fill(-1);
            c.start = start;
            if f(&mut c) {
                *steps = STEP_BUDGET;
                return true;
            }
            if c.steps < 0 {
                break;
            }
            start += 1;
        }
        *steps = c.steps;
        false
    }

    /// RegExpBuiltinExec: the first match, from lastIndex under g or y (only there under
    /// y), with lastIndex moved past it, or put back to 0 when there is none.
    fn builtin_exec(&self, sub: &Subject, caps: &mut Vec<i32>) -> bool {
        let stateful = self.stateful();
        let mut from = 0;
        if stateful {
            let li = self.last_index().max(0);
            if li > sub.n() {
                self.set_last_index(0);
                return false;
            }
            from = li;
        }
        let mut steps = STEP_BUDGET;
        let ok = self.find(sub, from, caps, &mut steps, false);
        if stateful {
            self.set_last_index(if ok { caps[1] } else { 0 });
        }
        ok
    }

    fn group(s: &str, sub: &Subject, caps: &[i32], g: usize) -> String {
        let (a, b) = (caps[2 * g], caps[2 * g + 1]);
        if a < 0 || b < 0 {
            return String::new();
        }
        s[sub.bytes[a as usize]..sub.bytes[b as usize]].to_string()
    }

    fn make_match(&self, s: &str, sub: &Subject, caps: &[i32], found: bool) -> RegexMatch {
        let mut m = RegexMatch {
            index: -1,
            input: s.into(),
            captures: vec![String::new(); self.groups.max(1)],
            names: self.names.clone(),
        };
        if found {
            m.index = caps[0];
            for (g, slot) in m.captures.iter_mut().enumerate().take(self.groups) {
                *slot = Self::group(s, sub, caps, g);
            }
        }
        m
    }

    /// re.test(s): whether it matches anywhere (from lastIndex, and moving it, under g
    /// or y).
    pub fn test(&self, s: &str) -> bool {
        let sub = Subject::new(s);
        let mut caps = vec![];
        self.builtin_exec(&sub, &mut caps)
    }

    /// re.exec(s): the first match (from lastIndex under g or y, moving it).
    pub fn exec(&self, s: &str) -> RegexMatch {
        let sub = Subject::new(s);
        let mut caps = vec![];
        let found = self.builtin_exec(&sub, &mut caps);
        self.make_match(s, &sub, &caps, found)
    }

    /// s.matchAll(re): every match with its groups; empty without g (JavaScript throws).
    /// This regexp's lastIndex is not moved.
    pub fn match_all(&self, s: &str) -> Vec<RegexMatch> {
        let mut out = vec![];
        if self.bits & flag::GLOBAL == 0 {
            return out;
        }
        let sub = Subject::new(s);
        let mut caps = vec![];
        let mut steps = STEP_BUDGET;
        let mut from = self.last_index().max(0);
        while from <= sub.n() && self.find(&sub, from, &mut caps, &mut steps, false) {
            out.push(self.make_match(s, &sub, &caps, true));
            from = if caps[1] > caps[0] { caps[1] } else { caps[1] + 1 };
        }
        out
    }

    /// s.search(re): where the first match starts, in code points, or -1.
    pub fn search(&self, s: &str) -> i32 {
        let sub = Subject::new(s);
        let mut caps = vec![];
        let mut steps = STEP_BUDGET;
        if self.find(&sub, 0, &mut caps, &mut steps, false) { caps[0] } else { -1 }
    }

    /// s.match(re): without g, the match and its groups; with g, every match. Nothing
    /// matched is an empty list.
    pub fn match_(&self, s: &str) -> Vec<String> {
        let sub = Subject::new(s);
        let mut caps = vec![];
        let mut out = vec![];
        if self.bits & flag::GLOBAL == 0 {
            if self.builtin_exec(&sub, &mut caps) {
                for g in 0..self.groups {
                    out.push(Self::group(s, &sub, &caps, g));
                }
            }
            return out;
        }
        let mut steps = STEP_BUDGET;
        let mut from = 0;
        while from <= sub.n() && self.find(&sub, from, &mut caps, &mut steps, false) {
            out.push(Self::group(s, &sub, &caps, 0));
            from = if caps[1] > caps[0] { caps[1] } else { caps[1] + 1 };
        }
        self.set_last_index(0);
        out
    }

    /// A replacement, with $1..$99, $<name>, $&, $`, $' and $$.
    fn expand(&self, out: &mut String, with: &str, s: &str, sub: &Subject, caps: &[i32]) {
        let w = with.as_bytes();
        let mut i = 0;
        while i < w.len() {
            if w[i] != b'$' || i + 1 >= w.len() {
                // copy one UTF-8 character
                let ch = with[i..].chars().next().unwrap();
                out.push(ch);
                i += ch.len_utf8();
                continue;
            }
            let n = w[i + 1];
            match n {
                b'$' => {
                    out.push('$');
                    i += 2;
                    continue;
                }
                b'<' if self.names.is_some() => {
                    if let Some(close) = with[i + 2..].find('>') {
                        let name = &with[i + 2..i + 2 + close];
                        if let Some(names) = &self.names
                            && let Some(g) = names.iter().take(self.groups).position(|x| x == name)
                        {
                            out.push_str(&Self::group(s, sub, caps, g));
                        }
                        i = i + 2 + close + 1;
                        continue;
                    }
                }
                b'&' => {
                    out.push_str(&Self::group(s, sub, caps, 0));
                    i += 2;
                    continue;
                }
                b'`' => {
                    out.push_str(&s[..sub.bytes[caps[0] as usize]]);
                    i += 2;
                    continue;
                }
                b'\'' => {
                    out.push_str(&s[sub.bytes[caps[1] as usize]..]);
                    i += 2;
                    continue;
                }
                b'0'..=b'9' => {
                    // two digits when they name a group, else one, else the text as it is
                    let mut g = (n - b'0') as usize;
                    let mut used = 1;
                    if i + 2 < w.len() && w[i + 2].is_ascii_digit() {
                        let two = g * 10 + (w[i + 2] - b'0') as usize;
                        if two >= 1 && two < self.groups {
                            g = two;
                            used = 2;
                        }
                    }
                    if g >= 1 && g < self.groups {
                        out.push_str(&Self::group(s, sub, caps, g));
                        i += 1 + used;
                        continue;
                    }
                }
                _ => {}
            }
            out.push('$');
            i += 1;
        }
    }

    /// s.replace(re, with), or replaceAll when `all`: the first match, or every one
    /// under g, replaced by `with`.
    pub fn replace(&self, s: &str, with: &str, all: bool) -> String {
        let sub = Subject::new(s);
        let mut caps = vec![];
        let mut out = String::new();
        let mut steps = STEP_BUDGET;
        let g = self.bits & flag::GLOBAL != 0;
        let all = all || g;
        if !all {
            if self.builtin_exec(&sub, &mut caps) {
                out.push_str(&s[..sub.bytes[caps[0] as usize]]);
                self.expand(&mut out, with, s, &sub, &caps);
                out.push_str(&s[sub.bytes[caps[1] as usize]..]);
                return out;
            }
            return s.into();
        }
        let mut copied = 0i32; // code points of s already in out
        let mut from = 0;
        while from <= sub.n() && self.find(&sub, from, &mut caps, &mut steps, false) {
            out.push_str(&s[sub.bytes[copied as usize]..sub.bytes[caps[0] as usize]]);
            self.expand(&mut out, with, s, &sub, &caps);
            copied = caps[1];
            if caps[1] > caps[0] {
                from = caps[1];
            } else {
                // an empty match: keep the character after it and move on
                if caps[1] < sub.n() {
                    out.push_str(&s[sub.bytes[caps[1] as usize]..sub.bytes[caps[1] as usize + 1]]);
                }
                copied = caps[1] + 1;
                from = caps[1] + 1;
            }
        }
        if copied <= sub.n() {
            out.push_str(&s[sub.bytes[copied as usize]..]);
        }
        if g {
            self.set_last_index(0);
        }
        out
    }

    /// s.split(re, limit): split at every match, with each match's groups between the
    /// pieces, as JavaScript does. `limit` < 0: no limit.
    pub fn split(&self, s: &str, limit: i32) -> Vec<String> {
        let mut out = vec![];
        if limit == 0 {
            return out;
        }
        let most = if limit < 0 { usize::MAX } else { limit as usize };
        let sub = Subject::new(s);
        let mut caps = vec![];
        let mut steps = STEP_BUDGET;
        if sub.n() == 0 {
            if !self.find(&sub, 0, &mut caps, &mut steps, false) {
                out.push(s.into());
            }
            return out;
        }
        // SplitMatcher: p is where the current piece starts, q where the next match is
        // looked for; a match ending where the piece starts splits nothing
        let (mut p, mut q) = (0i32, 0i32);
        while q < sub.n() {
            if !self.find(&sub, q, &mut caps, &mut steps, true) || caps[0] >= sub.n() {
                break;
            }
            let (start, e) = (caps[0], caps[1]);
            if e == p {
                q = start + 1;
                continue;
            }
            out.push(s[sub.bytes[p as usize]..sub.bytes[start as usize]].into());
            if out.len() >= most {
                return out;
            }
            for g in 1..self.groups {
                out.push(Self::group(s, &sub, &caps, g));
                if out.len() >= most {
                    return out;
                }
            }
            p = e;
            q = p;
        }
        out.push(s[sub.bytes[p as usize]..].into());
        out
    }
}
