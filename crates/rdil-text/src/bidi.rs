//! The Unicode Bidirectional Algorithm (UAX #9): which way each character of a paragraph
//! runs, and in what order a line of it is drawn (DIL's `dil_bidi`). Opt-in in an app
//! (rdil's `text_bidi` feature); checked against Unicode's BidiCharacterTest.txt.
//!
//! ```text
//! let mut level = vec![0; n];
//! let para = bidi::resolve(&text, Dir::Auto, false, &mut level);   // P2-I2
//! let line = bidi::line_levels(&text, &level, from, to, para);     // L1
//! let visual = bidi::reorder(&line);                               // L2
//! ```
//!
//! Rule by rule: P2-P3 the paragraph level, X1-X8 explicit levels with a directional
//! status stack, X10 isolating run sequences, W1-W7 weak types, N0 paired brackets,
//! N1-N2 neutrals, I1-I2 implicit levels, L1-L2 on a line. What X9 removes (embedding
//! controls, BN) stays in the arrays and is stepped over, so every index is the caller's.

use crate::tables::bidi::{BRACKETS, CLASS_RANGES, MIRRORS};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
#[allow(clippy::upper_case_acronyms)]
pub enum Class {
    L, R, AL, EN, ES, ET, AN, CS, NSM, BN, B, S, WS, ON, LRE, LRO, RLE, RLO, PDF, LRI, RLI, FSI, PDI,
}

use Class::*;

const BY_NUMBER: [Class; 23] =
    [L, R, AL, EN, ES, ET, AN, CS, NSM, BN, B, S, WS, ON, LRE, LRO, RLE, RLO, PDF, LRI, RLI, FSI, PDI];

/// The paragraph direction asked for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dir {
    Ltr,
    Rtl,
    /// the first strong character's (P2, P3)
    Auto,
}

const MAX_DEPTH: u8 = 125;
const MAX_BRACKET: usize = 63;
const NONE: usize = usize::MAX;

/// ASCII has a table of its own: most text never leaves it.
const ASCII: [Class; 128] = [
    BN, BN, BN, BN, BN, BN, BN, BN, BN, S, B, S, WS, B, BN, BN, //
    BN, BN, BN, BN, BN, BN, BN, BN, BN, BN, BN, BN, B, B, B, S, //
    WS, ON, ON, ET, ET, ET, ON, ON, ON, ON, ON, ES, CS, ES, CS, CS, //
    EN, EN, EN, EN, EN, EN, EN, EN, EN, EN, CS, ON, ON, ON, ON, ON, //
    ON, L, L, L, L, L, L, L, L, L, L, L, L, L, L, L, //
    L, L, L, L, L, L, L, L, L, L, L, ON, ON, ON, ON, ON, //
    ON, L, L, L, L, L, L, L, L, L, L, L, L, L, L, L, //
    L, L, L, L, L, L, L, L, L, L, L, ON, ON, ON, ON, BN,
];

fn is_isolate_init(c: Class) -> bool {
    matches!(c, LRI | RLI | FSI)
}
fn is_removed(c: Class) -> bool {
    matches!(c, RLE | LRE | RLO | LRO | PDF | BN)
}
fn is_ni(c: Class) -> bool {
    matches!(c, B | S | WS | ON | FSI | LRI | RLI | PDI)
}

/// Whether a class is strongly right to left (R or AL).
pub fn is_rtl_class(c: Class) -> bool {
    matches!(c, R | AL)
}

pub fn class_of(cp: char) -> Class {
    class_of_cp(cp as u32)
}

/// [`class_of`] for any number, as DIL's table answers one that is no character (a
/// surrogate, past U+10FFFF): by the range it falls in.
pub fn class_of_cp(c: u32) -> Class {
    if c < 128 {
        return ASCII[c as usize];
    }
    // the last range whose first code point is <= c
    let i = CLASS_RANGES.partition_point(|&r| (r >> 5) <= c);
    BY_NUMBER[(CLASS_RANGES[i.saturating_sub(1)] & 31) as usize]
}

/// The character that stands for `cp` at an odd level (a bracket's other hand).
pub fn mirror(cp: char) -> Option<char> {
    MIRRORS.binary_search_by_key(&(cp as u32), |m| m.0).ok().and_then(|i| char::from_u32(MIRRORS[i].1))
}

/// BD9: for every isolate initiator the PDI that closes it, and the reverse.
fn match_isolates(cls: &[Class]) -> Vec<usize> {
    let mut m = vec![NONE; cls.len()];
    let mut open = vec![];
    for (i, &c) in cls.iter().enumerate() {
        if is_isolate_init(c) {
            open.push(i);
        } else if c == PDI && !open.is_empty() {
            let o = open.pop().unwrap();
            m[i] = o;
            m[o] = i;
        } else if c == B {
            open.clear();
        }
    }
    m
}

/// P2-P3 over [from, to): the first L, R or AL outside any isolate; None if none.
fn first_strong_in(cls: &[Class], m: &[usize], from: usize, to: usize) -> Option<u8> {
    let mut i = from;
    while i < to {
        match cls[i] {
            L => return Some(0),
            R | AL => return Some(1),
            c if is_isolate_init(c) => {
                if m[i] == NONE {
                    return None;
                }
                i = m[i];
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// The first strong direction of the text: 0 left to right, 1 right to left, None.
pub fn first_strong(text: &[char]) -> Option<u8> {
    let cls: Vec<Class> = text.iter().map(|&c| class_of(c)).collect();
    let m = match_isolates(&cls);
    first_strong_in(&cls, &m, 0, text.len())
}

fn bracket_of(cp: u32) -> Option<(u32, bool)> {
    BRACKETS.binary_search_by_key(&cp, |b| b.0).ok().map(|i| (BRACKETS[i].1, BRACKETS[i].2))
}

fn canonical_bracket(cp: u32) -> u32 {
    match cp {
        0x2329 => 0x3008,
        0x232A => 0x3009,
        c => c,
    }
}

#[derive(Clone, Copy)]
struct Status {
    level: u8,
    /// None neutral, else L or R
    over: Option<Class>,
    isolate: bool,
}

/// One isolating run sequence (BD13).
struct Sequence {
    idx: Vec<usize>,
    level: u8,
    sos: Class,
    eos: Class,
}

/// Embedding levels of one paragraph, P2 to I2. Writes text.len() levels into `levels`
/// (formatting characters and BN take the level of the character before them) and
/// returns the paragraph level, 0 or 1.
pub fn resolve(text: &[char], dir: Dir, fallback_rtl: bool, levels: &mut [u8]) -> u8 {
    let n = text.len();
    if n == 0 {
        return 0;
    }
    let orig: Vec<Class> = text.iter().map(|&c| class_of(c)).collect();
    let m = match_isolates(&orig);
    let para = match dir {
        Dir::Ltr => 0,
        Dir::Rtl => 1,
        Dir::Auto => first_strong_in(&orig, &m, 0, n).unwrap_or(u8::from(fallback_rtl)),
    };

    // X1-X8: explicit levels
    let mut cls = orig.clone(); // classes after overrides
    let mut stack: Vec<Status> = Vec::with_capacity(MAX_DEPTH as usize + 2);
    stack.push(Status { level: para, over: None, isolate: false });
    let (mut overflow_isolates, mut overflow_embeddings, mut valid_isolates) = (0u32, 0u32, 0u32);
    let next_level = |level: u8, rtl: bool| -> u8 { if rtl { (level + 1) | 1 } else { (level + 2) & !1 } };

    for i in 0..n {
        let c = orig[i];
        let top = *stack.last().unwrap();
        let apply_override = |cls: &mut Vec<Class>, st: &Status| {
            if let Some(o) = st.over
                && !is_removed(orig[i])
            {
                cls[i] = o;
            }
        };
        match c {
            RLE | LRE | RLO | LRO => {
                levels[i] = top.level;
                let nl = next_level(top.level, matches!(c, RLE | RLO));
                if nl <= MAX_DEPTH && overflow_isolates == 0 && overflow_embeddings == 0 {
                    let over = match c {
                        RLO => Some(R),
                        LRO => Some(L),
                        _ => None,
                    };
                    stack.push(Status { level: nl, over, isolate: false });
                } else if overflow_isolates == 0 {
                    overflow_embeddings += 1;
                }
            }
            RLI | LRI | FSI => {
                levels[i] = top.level;
                apply_override(&mut cls, &top);
                let rtl = if c == FSI {
                    let end = if m[i] == NONE { n } else { m[i] };
                    first_strong_in(&orig, &m, i + 1, end) == Some(1)
                } else {
                    c == RLI
                };
                let nl = next_level(top.level, rtl);
                if nl <= MAX_DEPTH && overflow_isolates == 0 && overflow_embeddings == 0 {
                    valid_isolates += 1;
                    stack.push(Status { level: nl, over: None, isolate: true });
                } else {
                    overflow_isolates += 1;
                }
            }
            PDI => {
                if overflow_isolates > 0 {
                    overflow_isolates -= 1;
                } else if valid_isolates > 0 {
                    overflow_embeddings = 0;
                    while !stack.last().unwrap().isolate {
                        stack.pop();
                    }
                    stack.pop();
                    valid_isolates -= 1;
                }
                let st = *stack.last().unwrap();
                levels[i] = st.level;
                apply_override(&mut cls, &st);
            }
            PDF => {
                levels[i] = top.level;
                if overflow_isolates > 0 {
                } else if overflow_embeddings > 0 {
                    overflow_embeddings -= 1;
                } else if !top.isolate && stack.len() >= 2 {
                    stack.pop();
                }
            }
            B => levels[i] = para,
            BN => levels[i] = top.level,
            _ => {
                levels[i] = top.level;
                apply_override(&mut cls, &top);
            }
        }
    }

    // X10: level runs over the characters X9 keeps (first and last kept index)
    let mut runs: Vec<(usize, usize)> = vec![];
    {
        let (mut start, mut prev, mut lvl) = (NONE, 0, 0u8);
        for i in 0..n {
            if is_removed(orig[i]) {
                continue;
            }
            if start == NONE {
                (start, prev, lvl) = (i, i, levels[i]);
            } else if levels[i] != lvl {
                runs.push((start, prev));
                (start, prev, lvl) = (i, i, levels[i]);
            } else {
                prev = i;
            }
        }
        if start != NONE {
            runs.push((start, prev));
        }
    }
    // the run a kept index starts, to chain isolate initiators to their PDIs
    let mut run_starting = vec![NONE; n];
    for (r, run) in runs.iter().enumerate() {
        run_starting[run.0] = r;
    }
    let mut seqs: Vec<Sequence> = vec![];
    for r in 0..runs.len() {
        // a run that starts with a PDI matching an initiator joins that one's sequence
        let f = runs[r].0;
        if orig[f] == PDI && m[f] != NONE {
            continue;
        }
        let mut idx = vec![];
        let mut cur = r;
        loop {
            let (first, last) = runs[cur];
            idx.extend((first..=last).filter(|&i| !is_removed(orig[i])));
            if is_isolate_init(orig[last]) && m[last] != NONE && run_starting[m[last]] != NONE {
                cur = run_starting[m[last]];
            } else {
                break;
            }
        }
        let level = levels[idx[0]];
        seqs.push(Sequence { idx, level, sos: L, eos: L });
    }
    // sos and eos: the higher of the sequence's level and its neighbour's
    for s in &mut seqs {
        let (first, last) = (s.idx[0], *s.idx.last().unwrap());
        let before = (0..first).rev().find(|&i| !is_removed(orig[i])).map_or(para, |i| levels[i]);
        let open_isolate = is_isolate_init(orig[last]) && m[last] == NONE;
        let after = if open_isolate {
            para
        } else {
            (last + 1..n).find(|&i| !is_removed(orig[i])).map_or(para, |i| levels[i])
        };
        s.sos = if before.max(s.level) & 1 != 0 { R } else { L };
        s.eos = if after.max(s.level) & 1 != 0 { R } else { L };
    }

    // each sequence
    for s in &seqs {
        let mlen = s.idx.len();
        let mut t: Vec<Class> = s.idx.iter().map(|&i| cls[i]).collect();
        let was_nsm: Vec<bool> = s.idx.iter().zip(&t).map(|(&i, &c)| orig[i] == NSM && c == NSM).collect();

        // W1
        let mut prev = s.sos;
        for c in t.iter_mut() {
            if *c == NSM {
                *c = if matches!(prev, LRI | RLI | FSI | PDI) { ON } else { prev };
            }
            prev = *c;
        }
        // W2
        let mut strong = s.sos;
        for c in t.iter_mut() {
            if matches!(*c, L | R | AL) {
                strong = *c;
            } else if *c == EN && strong == AL {
                *c = AN;
            }
        }
        // W3
        for c in t.iter_mut() {
            if *c == AL {
                *c = R;
            }
        }
        // W4
        for k in 1..mlen.saturating_sub(1) {
            // a single ES or CS between two ENs, and a single CS between two ANs
            if matches!(t[k], ES | CS) && t[k - 1] == EN && t[k + 1] == EN {
                t[k] = EN;
            } else if t[k] == CS && t[k - 1] == AN && t[k + 1] == AN {
                t[k] = AN;
            }
        }
        // W5
        let mut k = 0;
        while k < mlen {
            if t[k] != ET {
                k += 1;
                continue;
            }
            let mut e = k;
            while e < mlen && t[e] == ET {
                e += 1;
            }
            if (k > 0 && t[k - 1] == EN) || (e < mlen && t[e] == EN) {
                t[k..e].fill(EN);
            }
            k = e;
        }
        // W6
        for c in t.iter_mut() {
            if matches!(*c, ES | ET | CS) {
                *c = ON;
            }
        }
        // W7
        let mut strong = s.sos;
        for c in t.iter_mut() {
            if matches!(*c, L | R) {
                strong = *c;
            } else if *c == EN && strong == L {
                *c = L;
            }
        }

        // N0: paired brackets
        {
            let mut pairs: Vec<(usize, usize)> = vec![];
            let mut stk: Vec<(u32, usize)> = vec![]; // (the pair it waits for, its position)
            for k in 0..mlen {
                if t[k] != ON {
                    continue;
                }
                let cp = text[s.idx[k]] as u32;
                let Some((pair, opens)) = bracket_of(cp) else { continue };
                if opens {
                    if stk.len() == MAX_BRACKET {
                        break;
                    }
                    stk.push((canonical_bracket(pair), k));
                } else {
                    let me = canonical_bracket(cp);
                    if let Some(j) = stk.iter().rposition(|o| o.0 == me) {
                        pairs.push((stk[j].1, k));
                        stk.truncate(j);
                    }
                }
            }
            pairs.sort_by_key(|p| p.0);
            let e = if s.level & 1 != 0 { R } else { L };
            let strong_of = |c: Class| if matches!(c, EN | AN) { R } else { c };
            for &(open, close) in &pairs {
                let (mut found_e, mut found_o) = (false, false);
                for &c in &t[open + 1..close] {
                    let c = strong_of(c);
                    if matches!(c, L | R) {
                        if c == e {
                            found_e = true;
                            break;
                        }
                        found_o = true;
                    }
                }
                let set = if found_e {
                    e
                } else if found_o {
                    let ctx = t[..open].iter().rev().map(|&c| strong_of(c)).find(|c| matches!(c, L | R)).unwrap_or(s.sos);
                    if ctx != e { ctx } else { e }
                } else {
                    continue;
                };
                t[open] = set;
                t[close] = set;
                // NSMs right after a bracket that changed follow it
                for b in [open, close] {
                    let mut k = b + 1;
                    while k < mlen && was_nsm[k] {
                        t[k] = set;
                        k += 1;
                    }
                }
            }
        }

        // N1, N2
        {
            let e = if s.level & 1 != 0 { R } else { L };
            let strong_of = |c: Class| if matches!(c, EN | AN) { R } else { c };
            let mut k = 0;
            while k < mlen {
                if !is_ni(t[k]) {
                    k += 1;
                    continue;
                }
                let mut end = k;
                while end < mlen && is_ni(t[end]) {
                    end += 1;
                }
                let lead = strong_of(if k == 0 { s.sos } else { t[k - 1] });
                let trail = strong_of(if end == mlen { s.eos } else { t[end] });
                let set = if lead == trail && matches!(lead, L | R) { lead } else { e };
                t[k..end].fill(set);
                k = end;
            }
        }

        // I1, I2
        for (k, &c) in t.iter().enumerate() {
            let mut lvl = s.level;
            if lvl & 1 == 0 {
                if c == R {
                    lvl += 1;
                } else if matches!(c, AN | EN) {
                    lvl += 2;
                }
            } else if matches!(c, L | EN | AN) {
                lvl += 1;
            }
            levels[s.idx[k]] = lvl;
        }
    }

    // what X9 removed takes the level of what is before it
    let mut prev = para;
    for i in 0..n {
        if is_removed(orig[i]) {
            levels[i] = prev;
        } else {
            prev = levels[i];
        }
    }
    para
}

/// L1 for the line [from, to): trailing white space and isolate controls, and any before
/// a separator, go back to the paragraph level. Returns to - from levels.
pub fn line_levels(text: &[char], levels: &[u8], from: usize, to: usize, para_level: u8) -> Vec<u8> {
    let mut out = levels[from..to].to_vec();
    let mut reset = true;
    for i in (from..to).rev() {
        let c = class_of(text[i]);
        if matches!(c, B | S) {
            out[i - from] = para_level;
            reset = true;
        } else if c == WS || is_isolate_init(c) || c == PDI || is_removed(c) {
            if reset {
                out[i - from] = para_level;
            }
        } else {
            reset = false;
        }
    }
    out
}

/// L2: element i is the index, within the line, of the character shown at position i
/// from the left.
pub fn reorder(levels: &[u8]) -> Vec<u32> {
    let count = levels.len();
    let mut visual: Vec<u32> = (0..count as u32).collect();
    let hi = levels.iter().copied().max().unwrap_or(0);
    let Some(lo_odd) = levels.iter().copied().filter(|l| l & 1 != 0).min() else {
        return visual;
    };
    for lvl in (lo_odd..=hi).rev() {
        let mut i = 0;
        while i < count {
            if levels[visual[i] as usize] < lvl {
                i += 1;
                continue;
            }
            let mut e = i;
            while e < count && levels[visual[e] as usize] >= lvl {
                e += 1;
            }
            visual[i..e].reverse();
            i = e;
        }
    }
    visual
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_and_mirroring() {
        assert_eq!(class_of('a'), L);
        assert_eq!(class_of('\u{5D0}'), R);
        assert_eq!(class_of('\u{627}'), AL);
        assert_eq!(class_of('\u{661}'), AN);
        assert_eq!(class_of('1'), EN);
        assert_eq!(class_of('\u{2067}'), RLI);
        assert_eq!(class_of('\u{20000}'), L);
        assert_eq!(mirror('('), Some(')'));
        assert_eq!(mirror('a'), None);
    }

    #[test]
    fn simple_paragraphs() {
        let heb = ['\u{5D0}', '\u{5D1}', '\u{5D2}'];
        let mut lv = [0u8; 3];
        assert_eq!(resolve(&heb, Dir::Auto, false, &mut lv), 1);
        assert_eq!(lv, [1, 1, 1]);
        assert_eq!(reorder(&lv), [2, 1, 0]);
        assert_eq!(first_strong(&heb), Some(1));
        assert_eq!(first_strong(&['a', 'b']), Some(0));
        assert_eq!(first_strong(&['1', '2']), None);
    }
}
