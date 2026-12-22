//! Collation: comparing strings the way a language sorts them (DIL's `dil_collate`).
//!
//! The Unicode Collation Algorithm over CLDR's root order (`tables::collate_root`, trimmed
//! to Latin, Greek, Cyrillic, Hebrew, Arabic, Devanagari and the common symbols; every
//! other character sorts after them by code point), plus, per language, the CLDR tailoring
//! of a locale the app lists (`tables::coll::<tag>`): Swedish puts å ä ö after z, Spanish
//! ñ after n, Czech ch after h.
//!
//! Defaults are ICU's and JavaScript's Intl.Collator's: tertiary strength (base letters,
//! then accents, then case), numeric off ("10" < "2"). Ties at the chosen strength compare
//! equal (0).
//!
//! A tailoring is registered by the app (its generated code registers the locales its
//! `[package.metadata.rdil] locales` lists) with `register_tailoring`, handing over NFD:
//! an app with no tailoring links no normalization tables.

use crate::tables::collate_root::{CES, CONTRACTIONS, CPS, INFO};
use std::cell::RefCell;
use std::sync::RwLock;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub enum Strength {
    /// base letters: a = A = á
    Primary = 1,
    /// and accents: a = A < á
    Secondary = 2,
    /// and case: a < A < á (the default)
    #[default]
    Tertiary = 3,
    /// and then code points: nothing distinct compares equal
    Identical = 4,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Options {
    pub strength: Strength,
    /// digit runs compare by value: "2" < "10"
    pub numeric: bool,
}

impl Options {
    /// "base", "accent", "variant" (JS's sensitivity names) and "numeric", in any order,
    /// separated by spaces or commas: what localeCompare's third argument takes in a
    /// `.dil`. Unknown words are ignored.
    pub fn parse(words: &str) -> Options {
        let mut o = Options::default();
        for w in words.split([' ', ',']).filter(|w| !w.is_empty()) {
            match w {
                "numeric" => o.numeric = true,
                "base" => o.strength = Strength::Primary,
                "accent" => o.strength = Strength::Secondary,
                "variant" | "case" | "tertiary" => o.strength = Strength::Tertiary,
                "identical" => o.strength = Strength::Identical,
                _ => {}
            }
        }
        o
    }
}

// ---- the tables' shapes -----------------------------------------------------------

/// A collation element as compared: the root's weights scaled up (primary * 256,
/// secondary * 16, tertiary * 8) so a tailoring fits between them.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Ce {
    pub p: u32,
    pub s: u16,
    pub t: u8,
    /// the case bit [caseFirst upper] sorts by, above the tertiary
    pub upper: u8,
}

/// A contraction of the root: up to four code points weighed as one.
#[derive(Clone, Copy, Debug)]
pub struct Contraction {
    pub cps: [u32; 4],
    pub len: u8,
    /// index into the root's CES
    pub ce: u16,
    pub count: u8,
}

/// A string a tailoring weighs itself (one character, or a contraction like "ch").
#[derive(Clone, Copy, Debug)]
pub struct TailoredEntry {
    pub cps: [u32; 4],
    pub len: u8,
    /// index into the tailoring's ces
    pub ce: u16,
    pub count: u8,
}

/// [reorder Cyrl]: a script's block of primaries moved.
#[derive(Clone, Copy, Debug)]
pub struct Reorder {
    /// scaled primaries, inclusive
    pub lo: u32,
    pub hi: u32,
    pub delta: i32,
}

#[derive(Debug)]
pub struct Tailoring {
    pub tag: &'static str,
    /// by first code point, longest first
    pub entries: &'static [TailoredEntry],
    pub ces: &'static [Ce],
    /// [caseFirst upper] (Danish)
    pub upper_first: bool,
    pub reorder: &'static [Reorder],
}

// ---- the registry -----------------------------------------------------------------

type Nfd = fn(&mut Vec<u32>);

struct Registry {
    tailorings: Vec<&'static Tailoring>,
    nfd: Option<Nfd>,
}

static REGISTRY: RwLock<Registry> = RwLock::new(Registry { tailorings: Vec::new(), nfd: None });

/// Registers a language's tailoring. A tailoring is compared on decomposed text, as ICU
/// compares it, so it hands over the decomposition (`normalize::nfd`) itself.
pub fn register_tailoring(t: &'static Tailoring, nfd: Nfd) {
    let mut r = REGISTRY.write().unwrap_or_else(|e| e.into_inner());
    r.nfd = Some(nfd);
    match r.tailorings.iter_mut().find(|e| e.tag == t.tag) {
        Some(e) => *e = t,
        None => r.tailorings.push(t),
    }
}

fn same_lang(tag: &str, want: &str) -> bool {
    tag.len() == want.len()
        && tag.bytes().zip(want.bytes()).all(|(a, b)| {
            let a = if a == b'_' { b'-' } else { a };
            let b = if b == b'_' { b'-' } else { b };
            a.eq_ignore_ascii_case(&b)
        })
}

/// The tailoring for a language tag ("sv-SE" finds "sv"), or None: the root.
pub fn find_tailoring(tag: &str) -> Option<&'static Tailoring> {
    let r = REGISTRY.read().unwrap_or_else(|e| e.into_inner());
    if tag.is_empty() || r.tailorings.is_empty() {
        return None;
    }
    // Norwegian Nynorsk sorts as Bokmal
    let b = tag.as_bytes();
    if b.len() >= 2 && b[0].eq_ignore_ascii_case(&b'n') && b[1].eq_ignore_ascii_case(&b'n') && (b.len() == 2 || matches!(b[2], b'-' | b'_')) {
        drop(r);
        return find_tailoring("nb");
    }
    let mut n = tag.len();
    loop {
        let want = &tag[..n];
        if let Some(t) = r.tailorings.iter().find(|t| same_lang(t.tag, want)) {
            return Some(t);
        }
        while n > 0 && !matches!(b[n - 1], b'-' | b'_') {
            n -= 1;
        }
        if n == 0 {
            return None;
        }
        n -= 1;
    }
}

// ---- collation elements -------------------------------------------------------------

fn unpack(v: u32) -> Ce {
    let base = v & 0x1F;
    Ce {
        p: ((v >> 14) & 0xFFFF) << 8,
        s: (((v >> 5) & 0x1FF) << 4) as u16,
        t: ((v & 0x1F) << 3) as u8,
        // UCA's upper-case tertiary weights: upper, wide, compat, font and circled upper
        upper: u8::from((0x08..=0x0C).contains(&base)),
    }
}

fn implicit(cp: u32, out: &mut Vec<Ce>) {
    let base = if (0x4E00..=0x9FFF).contains(&cp) || (0xF900..=0xFAFF).contains(&cp) {
        0xFB40
    } else if (0x3400..=0x4DBF).contains(&cp) || (0x20000..=0x3FFFF).contains(&cp) {
        0xFB80
    } else {
        0xFBC0
    };
    out.push(Ce { p: (base + (cp >> 15)) << 8, s: 0x20 << 4, t: 0x02 << 3, upper: 0 });
    out.push(Ce { p: ((cp & 0x7FFF) | 0x8000) << 8, s: 0, t: 0, upper: 0 });
}

fn find_root(cp: u32) -> Option<usize> {
    if cp > 0xFFFF {
        return None;
    }
    CPS.binary_search(&(cp as u16)).ok()
}

fn matches_at(ecps: &[u32; 4], len: u8, cps: &[u32], i: usize) -> bool {
    let len = len as usize;
    i + len <= cps.len() && cps[i..i + len] == ecps[..len]
}

/// The root's weights for cps[i..]; how many code points were used.
fn root_ces(cps: &[u32], i: usize, out: &mut Vec<Ce>) -> usize {
    let Some(at) = find_root(cps[i]) else {
        implicit(cps[i], out);
        return 1;
    };
    let info = INFO[at];
    if info & (1 << 30) != 0 {
        // contractions starting here, longest first
        let lo = CONTRACTIONS.partition_point(|c| c.cps[0] < cps[i]);
        for c in CONTRACTIONS[lo..].iter().take_while(|c| c.cps[0] == cps[i]) {
            if matches_at(&c.cps, c.len, cps, i) {
                out.extend((0..c.count as usize).map(|j| unpack(CES[c.ce as usize + j])));
                return c.len as usize;
            }
        }
    }
    if info & (1 << 31) != 0 {
        out.push(unpack(info & 0x3FFF_FFFF));
    } else {
        let start = ((info >> 8) & 0x3F_FFFF) as usize;
        let count = (info & 0xFF) as usize;
        out.extend((start..start + count).map(|j| unpack(CES[j])));
    }
    1
}

fn tailored_ces(t: &Tailoring, cps: &[u32], i: usize, out: &mut Vec<Ce>) -> usize {
    let lo = t.entries.partition_point(|e| e.cps[0] < cps[i]);
    for e in t.entries[lo..].iter().take_while(|e| e.cps[0] == cps[i]) {
        if matches_at(&e.cps, e.len, cps, i) {
            out.extend_from_slice(&t.ces[e.ce as usize..e.ce as usize + e.count as usize]);
            return e.len as usize;
        }
    }
    0
}

/// A decimal digit's value: ASCII, Arabic-Indic, Persian, Devanagari, full-width.
fn digit(c: u32) -> Option<u32> {
    [0x30, 0x660, 0x6F0, 0x966, 0xFF10].iter().find(|&&z| (z..=z + 9).contains(&c)).map(|z| c - z)
}

/// The primary of '0', where a numeric run's weights start.
fn zero_primary() -> u32 {
    match find_root('0' as u32) {
        Some(at) if INFO[at] & (1 << 31) != 0 => unpack(INFO[at] & 0x3FFF_FFFF).p,
        _ => 0,
    }
}

/// The weights of what starts at cps[i] (a character, a contraction or a numeric run),
/// added to `out`; where the next one starts.
fn ces_step(cps: &[u32], i: usize, t: Option<&Tailoring>, o: &Options, out: &mut Vec<Ce>) -> usize {
    if o.numeric && digit(cps[i]).is_some() {
        // a digit run by value: its length, then its digits, weighted between '0' and '1'
        let zero = zero_primary();
        let mut j = i;
        while j < cps.len() && digit(cps[j]).is_some() {
            j += 1;
        }
        let mut k = i;
        while k + 1 < j && digit(cps[k]) == Some(0) {
            k += 1; // leading zeros do not count
        }
        let len = (j - k).min(200) as u32;
        out.push(Ce { p: zero + len, s: 0x20 << 4, t: 0x02 << 3, upper: 0 });
        for &c in &cps[k..j] {
            out.push(Ce { p: zero + 200 + digit(c).unwrap_or(0), s: 0x20 << 4, t: 0x02 << 3, upper: 0 });
        }
        return j;
    }
    if let Some(t) = t {
        let n = tailored_ces(t, cps, i, out);
        if n > 0 {
            return i + n;
        }
    }
    i + root_ces(cps, i, out)
}

/// The tertiary as compared: with [caseFirst upper] the case bit sits above it, inverted.
fn tertiary(c: &Ce, upper_first: bool) -> u16 {
    if !upper_first { c.t as u16 } else { (u16::from(c.upper == 0) << 8) | c.t as u16 }
}

fn compare_level<K: Ord + Copy>(a: &[Ce], b: &[Ce], key: impl Fn(&Ce) -> K, zero: K) -> i32 {
    let (mut i, mut j) = (0, 0);
    loop {
        while i < a.len() && key(&a[i]) == zero {
            i += 1;
        }
        while j < b.len() && key(&b[j]) == zero {
            j += 1;
        }
        if i == a.len() || j == b.len() {
            return if i != a.len() {
                1
            } else if j != b.len() {
                -1
            } else {
                0
            };
        }
        let (x, y) = (key(&a[i]), key(&b[j]));
        if x != y {
            return if x < y { -1 } else { 1 };
        }
        i += 1;
        j += 1;
    }
}

fn compare_levels(a: &[Ce], b: &[Ce], o: &Options, upper_first: bool) -> i32 {
    // primaries were compared on the way in; secondaries and tertiaries here
    if o.strength >= Strength::Secondary {
        let c = compare_level(a, b, |c| c.s, 0);
        if c != 0 {
            return c;
        }
    }
    if o.strength >= Strength::Tertiary {
        // a zero tertiary is ignorable whatever the case bit says
        let c = compare_level(a, b, |c| if c.t == 0 { 0 } else { tertiary(c, upper_first) }, 0);
        if c != 0 {
            return c;
        }
    }
    0
}

fn reorder(ces: &mut [Ce], t: Option<&Tailoring>) {
    let Some(t) = t else { return };
    if t.reorder.is_empty() {
        return;
    }
    for c in ces {
        if let Some(r) = t.reorder.iter().find(|r| c.p >= r.lo && c.p <= r.hi) {
            c.p = (c.p as i64 + r.delta as i64) as u32;
        }
    }
}

struct Scratch {
    ca: Vec<u32>,
    cb: Vec<u32>,
    ea: Vec<Ce>,
    eb: Vec<Ce>,
}

thread_local! {
    // each thread's own: sorting a list calls this a few thousand times
    #[allow(clippy::missing_const_for_thread_local)] // a false positive on Android: it is const
    static SCRATCH: RefCell<Scratch> = const { RefCell::new(Scratch { ca: Vec::new(), cb: Vec::new(), ea: Vec::new(), eb: Vec::new() }) };
}

fn compare_with(a: &str, b: &str, t: Option<&Tailoring>, o: &Options) -> i32 {
    // the same text is equal at every strength, without building its weights
    if a == b {
        return 0;
    }
    let nfd = if t.is_some() { REGISTRY.read().unwrap_or_else(|e| e.into_inner()).nfd } else { None };
    SCRATCH.with_borrow_mut(|sc| {
        let Scratch { ca, cb, ea, eb } = sc;
        ca.clear();
        ca.extend(a.chars().map(|c| c as u32));
        cb.clear();
        cb.extend(b.chars().map(|c| c as u32));
        if let Some(nfd) = nfd {
            nfd(ca);
            nfd(cb);
        }
        // Weights are made as the first level needs them: most pairs differ in a primary
        // near the front, so most compares stop without weighing the rest.
        ea.clear();
        eb.clear();
        let (mut ia, mut ib, mut pa, mut pb) = (0, 0, 0, 0);
        let next_primary = |cps: &[u32], at: &mut usize, ces: &mut Vec<Ce>, p: &mut usize| -> bool {
            loop {
                while *p < ces.len() && ces[*p].p == 0 {
                    *p += 1;
                }
                if *p < ces.len() || *at >= cps.len() {
                    return *p < ces.len();
                }
                let from = ces.len();
                *at = ces_step(cps, *at, t, o, ces);
                reorder(&mut ces[from..], t);
            }
        };
        loop {
            let ha = next_primary(ca, &mut ia, ea, &mut pa);
            let hb = next_primary(cb, &mut ib, eb, &mut pb);
            if !ha || !hb {
                if ha {
                    return 1;
                }
                if hb {
                    return -1;
                }
                break; // both weighed to the end, and equal so far
            }
            if ea[pa].p != eb[pb].p {
                return if ea[pa].p < eb[pb].p { -1 } else { 1 };
            }
            pa += 1;
            pb += 1;
        }
        let c = compare_levels(ea, eb, o, t.is_some_and(|t| t.upper_first));
        if c != 0 || o.strength < Strength::Identical {
            return c;
        }
        match ca.as_slice().cmp(cb.as_slice()) {
            core::cmp::Ordering::Less => -1,
            core::cmp::Ordering::Equal => 0,
            core::cmp::Ordering::Greater => 1,
        }
    })
}

/// -1, 0 or 1, by `locale`, or by the active language when it is None or empty.
pub fn compare(a: &str, b: &str, o: &Options, locale: Option<&str>) -> i32 {
    let tag = match locale {
        Some(l) if !l.is_empty() => l.to_string(),
        _ => crate::i18n::current_language(),
    };
    compare_with(a, b, find_tailoring(&tag), o)
}

/// One language's order, looked up once.
#[derive(Debug, Clone, Copy)]
pub struct Collator {
    t: Option<&'static Tailoring>,
    o: Options,
}

impl Collator {
    pub fn new(locale: Option<&str>, o: Options) -> Self {
        let tag = match locale {
            Some(l) if !l.is_empty() => l.to_string(),
            _ => crate::i18n::current_language(),
        };
        Collator { t: find_tailoring(&tag), o }
    }

    pub fn compare(&self, a: &str, b: &str) -> i32 {
        compare_with(a, b, self.t, &self.o)
    }

    /// For `sort_by`.
    pub fn ordering(&self, a: &str, b: &str) -> core::cmp::Ordering {
        self.compare(a, b).cmp(&0)
    }
}
