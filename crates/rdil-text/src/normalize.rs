//! NFC and NFD (DIL's `dil_normalize`): UAX #15's full canonical decomposition,
//! canonical ordering of the combining marks, then (for NFC) canonical composition;
//! Hangul by arithmetic. NFKC and NFKD are not in DIL, nor here.
//!
//! Most text is in NFC already: `normalize` first checks whether the result would be the
//! input unchanged (one walk and a few lookups per character) and returns it then.

use crate::tables::normalize::{CCC, COMPOSE, DECOMP};

/// A normal form.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Form {
    Nfc,
    Nfd,
}

impl Form {
    /// "NFC" or "NFD"; anything else is `None` (NFKC and NFKD are not in DIL).
    pub fn parse(name: &str) -> Option<Form> {
        match name {
            "NFC" => Some(Form::Nfc),
            "NFD" => Some(Form::Nfd),
            _ => None,
        }
    }
}

const S_BASE: u32 = 0xAC00;
const L_BASE: u32 = 0x1100;
const V_BASE: u32 = 0x1161;
const T_BASE: u32 = 0x11A7;
const L_COUNT: u32 = 19;
const V_COUNT: u32 = 21;
const T_COUNT: u32 = 28;
const N_COUNT: u32 = V_COUNT * T_COUNT;
const S_COUNT: u32 = L_COUNT * N_COUNT;

fn d_cp(r: u64) -> u32 {
    ((r >> 42) & 0x1F_FFFF) as u32
}
fn d_a(r: u64) -> u32 {
    ((r >> 21) & 0x1F_FFFF) as u32
}
fn d_b(r: u64) -> u32 {
    (r & 0x1F_FFFF) as u32
}

fn find_decomp(c: u32) -> Option<usize> {
    DECOMP.binary_search_by_key(&c, |r| d_cp(*r)).ok()
}

fn is_hangul_syllable(c: u32) -> bool {
    (S_BASE..S_BASE + S_COUNT).contains(&c)
}

/// The canonical combining class of `c` (0 for a starter).
pub fn combining_class(c: u32) -> u8 {
    if c < 0x300 {
        return 0;
    }
    match CCC.binary_search_by_key(&c, |v| v >> 8) {
        Ok(i) => (CCC[i] & 0xFF) as u8,
        Err(_) => 0,
    }
}

fn decompose(c: u32, out: &mut Vec<u32>) {
    if is_hangul_syllable(c) {
        let s = c - S_BASE;
        out.push(L_BASE + s / N_COUNT);
        out.push(V_BASE + (s % N_COUNT) / T_COUNT);
        if !s.is_multiple_of(T_COUNT) {
            out.push(T_BASE + s % T_COUNT);
        }
        return;
    }
    match find_decomp(c) {
        None => out.push(c),
        Some(at) => {
            decompose(d_a(DECOMP[at]), out);
            let b = d_b(DECOMP[at]);
            if b != 0 {
                decompose(b, out);
            }
        }
    }
}

/// Sorts each run of non-starters by combining class, keeping equal classes in order.
fn order(v: &mut [u32]) {
    let mut i = 0;
    while i < v.len() {
        if combining_class(v[i]) == 0 {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < v.len() && combining_class(v[j]) != 0 {
            j += 1;
        }
        v[i..j].sort_by_key(|c| combining_class(*c)); // stable
        i = j;
    }
}

/// The primary composite of (a, b), or 0.
fn compose_pair(a: u32, b: u32) -> u32 {
    if (L_BASE..L_BASE + L_COUNT).contains(&a) && (V_BASE..V_BASE + V_COUNT).contains(&b) {
        return S_BASE + ((a - L_BASE) * V_COUNT + (b - V_BASE)) * T_COUNT;
    }
    if is_hangul_syllable(a) && (a - S_BASE).is_multiple_of(T_COUNT) && b > T_BASE && b < T_BASE + T_COUNT {
        return a + (b - T_BASE);
    }
    match COMPOSE.binary_search_by(|&i| {
        let r = DECOMP[i as usize];
        (d_a(r), d_b(r)).cmp(&(a, b))
    }) {
        Ok(k) => d_cp(DECOMP[COMPOSE[k] as usize]),
        Err(_) => 0,
    }
}

/// The one letter a letter and a combining mark of U+0300..U+036F after it make, where Unicode
/// has it (NFC's pairs).
pub fn compose_mark(letter: u32, mark: u32) -> Option<u32> {
    if letter >= 0x2000 || !(0x300..=0x36F).contains(&mark) {
        return None;
    }
    Some(compose_pair(letter, mark)).filter(|&c| c != 0)
}

fn compose(v: &mut Vec<u32>) {
    if v.is_empty() {
        return;
    }
    let mut starter = 0;
    let mut have = combining_class(v[0]) == 0;
    let mut last_cc: u32 = if have { 0 } else { 256 };
    let mut out = 1;
    for i in 1..v.len() {
        let c = v[i];
        let cc = combining_class(c) as u32;
        if have && (last_cc < cc || (last_cc == 0 && out == starter + 1)) {
            let comp = compose_pair(v[starter], c);
            if comp != 0 {
                v[starter] = comp;
                continue; // c is gone; the last class stays what it was
            }
        }
        if cc == 0 {
            starter = out;
            have = true;
            last_cc = 0;
        } else {
            last_cc = cc;
        }
        v[out] = c;
        out += 1;
    }
    v.truncate(out);
}

/// Whether normalizing `s` would give `s` back unchanged (see DIL's `already_normal`,
/// whose rules this keeps; a Rust string is always the shortest UTF-8, so the
/// byte-level checks are not needed).
fn already_normal(s: &str, f: Form) -> bool {
    let mut starter = 0u32;
    let mut have_starter = false;
    let mut starter_split = false;
    let mut last_cc = 0u32;
    for ch in s.chars() {
        let c = ch as u32;
        if c < 0xC0 {
            starter = c;
            have_starter = true;
            starter_split = false;
            last_cc = 0;
            continue;
        }
        let cc = combining_class(c) as u32;
        // -2: a Hangul syllable; None: no decomposition
        let at_d: Option<isize> = if is_hangul_syllable(c) { Some(-2) } else { find_decomp(c).map(|i| i as isize) };
        let split = at_d.is_some();
        if f == Form::Nfd {
            if split || (cc != 0 && last_cc > cc) {
                return false;
            }
            last_cc = cc;
            continue;
        }
        if cc == 0 {
            if let Some(i) = at_d
                && i >= 0
            {
                let r = DECOMP[i as usize];
                if compose_pair(d_a(r), d_b(r)) != c {
                    return false;
                }
            }
            // what meets the starter before it is the head of this one's full
            // decomposition, not this one
            let mut head = c;
            match at_d {
                Some(-2) => head = L_BASE + (c - S_BASE) / N_COUNT,
                Some(i) => {
                    let mut k = Some(i as usize);
                    while let Some(at) = k {
                        head = d_a(DECOMP[at]);
                        k = find_decomp(head);
                    }
                }
                None => {}
            }
            if have_starter && last_cc == 0 && compose_pair(starter, head) != 0 {
                return false;
            }
            starter = c;
            have_starter = true;
            starter_split = split;
            last_cc = 0;
            continue;
        }
        if split || last_cc > cc {
            return false;
        }
        if have_starter && (starter_split || (last_cc < cc && compose_pair(starter, c) != 0)) {
            return false;
        }
        last_cc = cc;
    }
    true
}

/// Canonical decomposition and ordering of code points, in place.
pub fn nfd(cps: &mut Vec<u32>) {
    let mut out = Vec::with_capacity(cps.len() + 4);
    for &c in cps.iter() {
        decompose(c, &mut out);
    }
    order(&mut out);
    *cps = out;
}

/// `s` in normal form `f`.
pub fn normalize(s: &str, f: Form) -> String {
    if s.is_ascii() || already_normal(s, f) {
        return s.to_string();
    }
    let mut cps: Vec<u32> = s.chars().map(|c| c as u32).collect();
    nfd(&mut cps);
    if f == Form::Nfc {
        compose(&mut cps);
    }
    // every code point here came from a char, a decomposition or a composition: none is
    // a surrogate
    cps.into_iter().map(|c| char::from_u32(c).unwrap_or('\u{FFFD}')).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everyday() {
        let composed = "é";
        let decomposed = "e\u{301}";
        assert_eq!(normalize(decomposed, Form::Nfc), composed);
        assert_eq!(normalize(composed, Form::Nfd), decomposed);
        assert_eq!(normalize("한국어", Form::Nfd).chars().count(), 8);
        assert_eq!(normalize(&normalize("한국어", Form::Nfd), Form::Nfc), "한국어");
        assert_eq!(normalize("\u{212B}", Form::Nfc), "\u{C5}", "the angstrom sign is a singleton");
        assert_eq!(normalize("a\u{323}\u{302}", Form::Nfc), "\u{1EAD}");
        assert_eq!(normalize("a\u{302}\u{323}", Form::Nfc), "\u{1EAD}", "marks are put in order first");
    }
}
