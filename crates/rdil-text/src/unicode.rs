//! Full case mapping, simple case folding and grapheme clusters (DIL's `dil_unicode`),
//! over Unicode 16.0's tables (`tables::unicode`, about 12 KB, linked only by a program
//! that uses one of these).
//!
//! Case is not locale-sensitive here: "Straße" upper-cases to "STRASSE", and a capital
//! sigma lower-cases to the final form at the end of a word. The locale rules (Turkish
//! dotted i, Lithuanian dot) are `toLocaleUpperCase`'s, elsewhere.

use crate::tables::unicode::{
    CaseMany, CaseRun, FOLD_RUNS, GRAPHEME, LOWER_MANY, LOWER_RUNS, UPPER_MANY, UPPER_RUNS,
};

// ---- case -------------------------------------------------------------------------

fn find_run(runs: &[CaseRun], c: u32) -> Option<&CaseRun> {
    // the last run starting at or before c
    let i = runs.partition_point(|r| (r.0 & 0x1F_FFFF) <= c);
    let r = runs.get(i.checked_sub(1)?)?;
    let start = r.0 & 0x1F_FFFF;
    let length = (r.0 >> 21) & 0x3FF;
    let stride = if r.0 >> 31 != 0 { 2 } else { 1 };
    let off = c - start;
    (off / stride < length && off.is_multiple_of(stride)).then_some(r)
}

fn map_one(runs: &[CaseRun], c: u32) -> u32 {
    match find_run(runs, c) {
        Some(r) => c.wrapping_add_signed(r.1),
        None => c,
    }
}

fn find_many(m: &[CaseMany], c: u32) -> Option<&CaseMany> {
    m.binary_search_by_key(&c, |e| e.0).ok().map(|i| &m[i])
}

fn to_char(c: u32) -> char {
    // the tables map code points to code points; nothing maps into the surrogates
    char::from_u32(c).unwrap_or('\u{FFFD}')
}

fn upper_one(c: u32) -> u32 {
    if c < 0x80 {
        if (b'a' as u32..=b'z' as u32).contains(&c) { c - 32 } else { c }
    } else {
        map_one(&UPPER_RUNS, c)
    }
}

fn lower_one(c: u32) -> u32 {
    if c < 0x80 {
        if (b'A' as u32..=b'Z' as u32).contains(&c) { c + 32 } else { c }
    } else {
        map_one(&LOWER_RUNS, c)
    }
}

/// The one-to-one upper-case mapping: a character whose full mapping is several
/// (U+00DF) maps to itself here.
pub fn simple_upper(c: char) -> char {
    to_char(upper_one(c as u32))
}

/// The one-to-one lower-case mapping.
pub fn simple_lower(c: char) -> char {
    to_char(lower_one(c as u32))
}

/// Simple case folding (CaseFolding.txt's C and S lines): what a comparison that
/// ignores case compares.
pub fn fold_char(c: char) -> char {
    let c = c as u32;
    to_char(if c < 0x80 {
        if (b'A' as u32..=b'Z' as u32).contains(&c) { c + 32 } else { c }
    } else {
        map_one(&FOLD_RUNS, c)
    })
}

/// Every character folded.
pub fn fold(s: &str) -> String {
    s.chars().map(fold_char).collect()
}

/// Whether the full upper-case mapping of `c` is several characters (U+00DF "SS",
/// U+FB00 "FF"): what JavaScript's Canonicalize asks of a character in a regexp with
/// the i flag and no u.
pub fn upper_expands(c: char) -> bool {
    (c as u32) >= 0x80 && find_many(&UPPER_MANY, c as u32).is_some()
}

/// Whether `c` has another case: what the final-sigma rule asks.
pub fn cased(c: char) -> bool {
    let u = c as u32;
    upper_one(u) != u || lower_one(u) != u || find_many(&UPPER_MANY, u).is_some()
}

/// Unicode's full upper-case mapping.
pub fn upper(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        let u = c as u32;
        if u >= 0x80
            && let Some(m) = find_many(&UPPER_MANY, u)
        {
            out.extend(m.1.iter().filter(|t| **t != 0).map(|t| to_char(*t)));
            continue;
        }
        out.push(to_char(upper_one(u)));
    }
    out
}

/// Unicode's full lower-case mapping, with the final sigma.
pub fn lower(s: &str) -> String {
    debug_assert!(LOWER_MANY.len() == 1, "U+0130 is the one unconditional full lower mapping");
    let mut out = String::with_capacity(s.len());
    for (at, c) in s.char_indices() {
        match c {
            '\u{3A3}' => {
                // Final sigma: after a cased letter and not before one, looking through
                // combining marks and apostrophes.
                let before = s[..at].chars().rev().find(|p| !ignorable(*p)).is_some_and(cased);
                let after = s[at + c.len_utf8()..].chars().find(|n| !ignorable(*n)).is_some_and(cased);
                out.push(if before && !after { '\u{3C2}' } else { '\u{3C3}' });
            }
            '\u{130}' => {
                out.push('i');
                out.push('\u{307}');
            }
            c => out.push(to_char(lower_one(c as u32))),
        }
    }
    out
}

// ---- graphemes --------------------------------------------------------------------

const OTHER: u8 = 0;
const CR: u8 = 1;
const LF: u8 = 2;
const CONTROL: u8 = 3;
const EXTEND: u8 = 4;
const ZWJ: u8 = 5;
const RI: u8 = 6;
const PREPEND: u8 = 7;
const SPACING_MARK: u8 = 8;
const L: u8 = 9;
const V: u8 = 10;
const T: u8 = 11;
const LV: u8 = 12;
const LVT: u8 = 13;
const PICT: u8 = 16;
const INCB_MASK: u8 = 96;
const INCB_LINKER: u8 = 32;
const INCB_CONSONANT: u8 = 64;
const INCB_EXTEND: u8 = 96;

fn gprop(c: u32) -> u8 {
    if (0xAC00..=0xD7A3).contains(&c) {
        return if (c - 0xAC00) % 28 == 0 { LV } else { LVT };
    }
    if c < 0x20 {
        return match c {
            0x0D => CR,
            0x0A => LF,
            _ => CONTROL,
        };
    }
    if c < 0x7F {
        return OTHER;
    }
    let i = GRAPHEME.partition_point(|r| r.0 <= c);
    match i.checked_sub(1).map(|i| GRAPHEME[i]) {
        Some(r) if c <= (r.1 & 0x1F_FFFF) => (r.1 >> 21) as u8,
        _ => OTHER,
    }
}

/// A combining mark, a zero-width joiner, or what the final-sigma rule also looks
/// through (an apostrophe, a soft hyphen).
fn ignorable(c: char) -> bool {
    let p = gprop(c as u32) & 15;
    p == EXTEND || p == ZWJ || matches!(c, '\'' | '\u{2019}' | '\u{AD}')
}

/// The boundary rules' memory of the cluster so far.
#[derive(Clone, Copy, Default)]
struct GState {
    prev: u8,
    /// regional indicators in a row
    ri_run: u32,
    /// 1: ExtPict Extend*   2: ExtPict Extend* ZWJ
    pict: u8,
    /// 1: Consonant [Extend|Linker]*   2: ... with a Linker among them
    incb: u8,
}

impl GState {
    fn start(p: u8) -> Self {
        GState {
            prev: p,
            ri_run: u32::from(p & 15 == RI),
            pict: u8::from(p & PICT != 0),
            incb: u8::from(p & INCB_MASK == INCB_CONSONANT),
        }
    }

    /// Whether no break comes before `next`; on a break the state starts over. One branch
    /// per UAX #29 rule, in the rules' order, so equal answers stay apart.
    #[allow(clippy::if_same_then_else)]
    fn joins(&mut self, next: u8) -> bool {
        let a = self.prev & 15;
        let b = next & 15;
        let join = if a == CR && b == LF {
            true // GB3
        } else if a == CR || a == LF || a == CONTROL || b == CR || b == LF || b == CONTROL {
            false // GB4, GB5
        } else if a == L && matches!(b, L | V | LV | LVT) {
            true // GB6
        } else if matches!(a, LV | V) && matches!(b, V | T) {
            true // GB7
        } else if matches!(a, LVT | T) && b == T {
            true // GB8
        } else if b == EXTEND || b == ZWJ || b == SPACING_MARK || a == PREPEND {
            true // GB9, GB9a, GB9b
        } else if self.incb == 2 && next & INCB_MASK == INCB_CONSONANT {
            true // GB9c
        } else if self.pict == 2 && next & PICT != 0 {
            true // GB11
        } else {
            a == RI && b == RI && self.ri_run % 2 == 1 // GB12/13, else GB999
        };
        if !join {
            *self = GState::start(next);
            return false;
        }
        self.pict = if next & PICT != 0 || (b == EXTEND && self.pict == 1) {
            1
        } else if b == ZWJ && self.pict == 1 {
            2
        } else {
            0
        };
        let incb = next & INCB_MASK;
        if incb == INCB_CONSONANT {
            self.incb = 1;
        } else if incb == INCB_LINKER && self.incb >= 1 {
            self.incb = 2;
        } else if incb == INCB_EXTEND && self.incb >= 1 {
            // stays
        } else {
            self.incb = 0;
        }
        self.ri_run = if b == RI { self.ri_run + 1 } else { 0 };
        self.prev = next;
        true
    }
}

/// The byte offset where the grapheme cluster starting at byte `i` of `s` ends.
pub fn grapheme_end(s: &str, i: usize) -> usize {
    let mut it = s[i..].char_indices();
    let Some((_, first)) = it.next() else { return s.len() };
    let mut st = GState::start(gprop(first as u32));
    for (off, c) in it {
        if !st.joins(gprop(c as u32)) {
            return i + off;
        }
    }
    s.len()
}

/// The same over code points: where the cluster starting at `i` of `s` ends.
pub fn grapheme_end_chars(s: &[char], i: usize) -> usize {
    if i >= s.len() {
        return s.len();
    }
    let mut st = GState::start(gprop(s[i] as u32));
    let mut j = i + 1;
    while j < s.len() && st.joins(gprop(s[j] as u32)) {
        j += 1;
    }
    j
}

/// Where the cluster holding `s[i - 1]` starts (0 for `i == 0`).
pub fn grapheme_start_before(s: &[char], i: usize) -> usize {
    let i = i.min(s.len());
    if i == 0 {
        return 0;
    }
    // there is always a break after a line feed (GB4): walk from the last one before i
    let mut at = i - 1;
    while at > 0 && s[at - 1] != '\n' {
        at -= 1;
    }
    loop {
        let end = grapheme_end_chars(s, at);
        if end >= i {
            return at;
        }
        at = end;
    }
}

/// The number of grapheme clusters: what a reader counts as characters
/// ("👨‍👩‍👧‍👦" is one, "🇦🇿🇿🇦" two).
pub fn grapheme_count(s: &str) -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < s.len() {
        i = grapheme_end(s, i);
        n += 1;
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn case_examples() {
        assert_eq!(upper("Straße"), "STRASSE");
        assert_eq!(upper("tschüß"), "TSCHÜSS");
        assert_eq!(lower("ὈΔΥΣΣΕΎΣ"), "ὀδυσσεύς");
        assert_eq!(lower("ΣΑΣ Σ"), "σας σ");
        assert_eq!(upper("农历新年"), "农历新年");
        assert_eq!(lower("İ"), "i\u{307}");
        assert_eq!(upper("ﬁ"), "FI");
        assert!(upper_expands('ß') && !upper_expands('a'));
        assert_eq!(fold("Straße ΣΑΣ"), "straße σασ");
    }

    #[test]
    fn counting() {
        assert_eq!(grapheme_count(""), 0);
        assert_eq!(grapheme_count("hello"), 5);
        assert_eq!(grapheme_count("あいうえお"), 5);
        assert_eq!(grapheme_count("😊𩸽"), 2);
        assert_eq!(grapheme_count("👍🏿"), 1);
        assert_eq!(grapheme_count("パ"), 1);
        assert_eq!(grapheme_count("👨‍👩‍👧‍👦"), 1);
        assert_eq!(grapheme_count("🇦🇿🇿🇦"), 2);
        assert_eq!(grapheme_count("🏴󠁧󠁢󠁥󠁮󠁧󠁿"), 1);
        assert_eq!(grapheme_count("\r\n"), 1);
        assert_eq!(grapheme_count("क्षि"), 1);
    }

    #[test]
    fn start_before() {
        let s: Vec<char> = "a👨‍👩‍👧b".chars().collect();
        assert_eq!(grapheme_start_before(&s, s.len() - 1), 1);
        assert_eq!(grapheme_start_before(&s, s.len()), s.len() - 1);
        assert_eq!(grapheme_start_before(&s, 0), 0);
    }
}
