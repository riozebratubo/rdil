//! Hyphenation (DIL's dil_hyphen.h / .cpp): where a word may be broken across two lines,
//! by Liang's algorithm (the one TeX uses) over the TeX hyphenation patterns.
//!
//! Opt-in, a cargo feature a language (`hyph-en`, `hyph-de`, ...; DIL's `HYPHENATION en
//! de`): each compiles that language's table in (`tables::hyph`, made from the hyph-utf8
//! patterns by tools/hyph/gen.py), and [`find`] walks the ones that are there
//! (DECISIONS.md D18). With none, `find` finds nothing.

use crate::ucase;

/// One language's patterns. `blob` holds each pattern as [byte length][UTF-8 key, '.'
/// marking a word's edge][digits, one nibble each, one more than the key has characters];
/// `index` the offset of each in key order, four bytes little-endian; `exc_*` the same for
/// whole words with their break points ([byte length][UTF-8 word][one nibble per gap]).
#[derive(Clone, Copy, Debug)]
pub struct Patterns {
    /// "en", "en-GB", "de"
    pub lang: &'static str,
    pub blob: &'static [u8],
    pub index: &'static [u8],
    pub exc_blob: &'static [u8],
    pub exc_index: &'static [u8],
    /// the longest key, in characters
    pub max_len: u8,
    pub left_min: u8,
    pub right_min: u8,
}

fn same_tag(a: &[u8], b: &[u8]) -> bool {
    let norm = |c: u8| (if c == b'_' { b'-' } else { c }) | 0x20;
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| norm(*x) == norm(*y))
}

/// The patterns for a language tag ("de-CH" finds "de"; "en-GB" its own, else "en"), or
/// None: none compiled in for it.
pub fn find(lang: &str) -> Option<&'static Patterns> {
    find_in(crate::tables::hyph::PATTERNS, lang)
}

/// [`find`] over a list of one's own.
pub fn find_in(all: &'static [Patterns], lang: &str) -> Option<&'static Patterns> {
    let buf = lang.as_bytes();
    if buf.is_empty() || buf.len() >= 32 {
        return None;
    }
    let mut n = buf.len();
    loop {
        if let Some(p) = all.iter().find(|p| same_tag(&buf[..n], p.lang.as_bytes())) {
            return Some(p);
        }
        while n > 0 && buf[n - 1] != b'-' && buf[n - 1] != b'_' {
            n -= 1;
        }
        if n <= 1 {
            return None;
        }
        n -= 1;
    }
}

fn index_at(index: &[u8], i: usize) -> usize {
    u32::from_le_bytes([index[4 * i], index[4 * i + 1], index[4 * i + 2], index[4 * i + 3]]) as usize
}

/// The entry for `key`, as its offset into the blob.
fn find_entry(blob: &[u8], index: &[u8], key: &[u8]) -> Option<usize> {
    let (mut lo, mut hi) = (0isize, (index.len() / 4) as isize - 1);
    while lo <= hi {
        let mid = (lo + hi) / 2;
        let off = index_at(index, mid as usize);
        let len = blob[off] as usize;
        // memcmp over the shorter, then the shorter first: a slice's own order
        match blob[off + 1..off + 1 + len].cmp(key) {
            std::cmp::Ordering::Equal => return Some(off),
            std::cmp::Ordering::Less => lo = mid + 1,
            std::cmp::Ordering::Greater => hi = mid - 1,
        }
    }
    None
}

fn nibble(p: &[u8], i: usize) -> u8 {
    if i & 1 != 0 { p[i / 2] & 15 } else { p[i / 2] >> 4 }
}

fn put_utf8(s: &mut Vec<u8>, c: u32) {
    if c < 0x80 {
        s.push(c as u8);
    } else if c < 0x800 {
        s.push((0xC0 | (c >> 6)) as u8);
        s.push((0x80 | (c & 0x3F)) as u8);
    } else if c < 0x10000 {
        s.push((0xE0 | (c >> 12)) as u8);
        s.push((0x80 | ((c >> 6) & 0x3F)) as u8);
        s.push((0x80 | (c & 0x3F)) as u8);
    } else {
        s.push((0xF0 | (c >> 18)) as u8);
        s.push((0x80 | ((c >> 12) & 0x3F)) as u8);
        s.push((0x80 | ((c >> 6) & 0x3F)) as u8);
        s.push((0x80 | (c & 0x3F)) as u8);
    }
}

/// For the word `w` of n characters: `allowed[i]`, i in 1..n-1, is true where a hyphen may
/// go before character i. n + 1 entries.
#[allow(clippy::needless_range_loop, clippy::collapsible_if)]
pub fn hyphenate(p: &Patterns, w: &[u32]) -> Vec<bool> {
    let n = w.len();
    let mut allowed = vec![false; n + 1];
    if n < p.left_min as usize + p.right_min as usize {
        return allowed;
    }
    // the word lower-cased, with its edges marked: ".word."
    let mut t = Vec::with_capacity(n + 2);
    t.push(0x2E);
    t.extend(w.iter().map(|&c| ucase::to_lower(c)));
    t.push(0x2E);
    let m = t.len();

    // cumulative UTF-8 offsets, so that a key is a slice of one string
    let mut utf8 = Vec::new();
    let mut off = vec![0usize; m + 1];
    for i in 0..m {
        off[i] = utf8.len();
        put_utf8(&mut utf8, t[i]);
    }
    off[m] = utf8.len();

    // a whole word with its own break points overrides the patterns
    if !p.exc_index.is_empty() {
        if let Some(e) = find_entry(p.exc_blob, p.exc_index, &utf8[off[1]..off[m - 1]]) {
            let len = p.exc_blob[e] as usize;
            let gaps = &p.exc_blob[e + 1 + len..];
            for i in 1..n {
                allowed[i] = nibble(gaps, i - 1) != 0;
            }
            return allowed;
        }
    }

    let mut level = vec![0u8; m + 1];
    for i in 0..m {
        let longest = (p.max_len as usize).min(m - i);
        for len in 1..=longest {
            let Some(e) = find_entry(p.blob, p.index, &utf8[off[i]..off[i + len]]) else { continue };
            let klen = p.blob[e] as usize;
            let digits = &p.blob[e + 1 + klen..];
            for k in 0..=len {
                let d = nibble(digits, k);
                if d > level[i + k] {
                    level[i + k] = d;
                }
            }
        }
    }
    // level[j] is the gap before t[j]; t[1] is the word's first character, so the gap
    // before word character i is level[i + 1], odd meaning a break
    let mut i = p.left_min as usize;
    while i + p.right_min as usize <= n {
        allowed[i] = level[i + 1] & 1 != 0;
        i += 1;
    }
    allowed
}

#[cfg(all(test, feature = "hyph-en"))]
mod tests {
    use super::*;

    fn breaks(lang: &str, word: &str) -> String {
        let p = find(lang).expect("the language's patterns");
        let w: Vec<u32> = word.chars().map(|c| c as u32).collect();
        let allowed = hyphenate(p, &w);
        let mut out = String::new();
        for (i, c) in word.chars().enumerate() {
            if allowed[i] {
                out.push('-');
            }
            out.push(c);
        }
        out
    }

    #[test]
    fn english() {
        assert_eq!(breaks("en", "hyphenation"), "hy-phen-ation");
        assert_eq!(breaks("en-US", "Computer"), "Com-puter");
        // an exception word overrides the patterns
        assert_eq!(breaks("EN_us", "associate"), "as-so-ciate");
        assert!(find("xx").is_none());
        assert!(find("").is_none());
    }
}
