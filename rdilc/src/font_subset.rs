//! `rdilc --subset-font` (dilc's dil_font_subset.cpp, re-created): a bundled font marked
//! `GLYPHS` (`fonts = ["ui/fonts/fa.otf GLYPHS"]`, DECISIONS D88) cut down to the
//! characters the app's `.dil` files write, the controls' included.
//!
//! What is kept: .notdef, a glyph for each character written (and its other case), printable
//! ASCII and U+00A0 always, the parts of composite glyphs, and with `LIGATURES` whatever GSUB
//! can put in their place. Glyph ids stay as they were, so metrics, kerning and GPOS are
//! untouched; only the tables rdil reads are written. TrueType and CFF (named or CID-keyed)
//! outlines; a `.ttc` or a variable CFF2 font is refused.

use std::collections::{BTreeMap, BTreeSet};

// ---------------------------------------------------------------------------------------
// The characters a source writes
// ---------------------------------------------------------------------------------------

fn hex_value(c: u8) -> Option<u32> {
    (c as char).to_digit(16)
}

/// Up to `max` hex digits from `s[i..]`: (value, digits read).
fn read_hex(s: &[u8], i: usize, max: usize) -> (u32, usize) {
    let mut v: u32 = 0;
    let mut used = 0;
    while used < max && i + used < s.len() {
        let Some(d) = hex_value(s[i + used]) else { break };
        v = v.wrapping_mul(16).wrapping_add(d);
        used += 1;
    }
    (v, used)
}

fn is_char(cp: u32) -> bool {
    cp <= 0x10FFFF && !(0xD800..=0xDFFF).contains(&cp)
}

/// A number written out: 61441, 0xf001 or 0XF001, with spaces round it.
fn number_literal(a: &str) -> Option<u32> {
    let a = a.trim();
    let (digits, radix) = match a.strip_prefix("0x").or_else(|| a.strip_prefix("0X")) {
        Some(h) if a.len() > 2 => (h, 16),
        _ => (a, 10),
    };
    if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
        return None;
    }
    u32::from_str_radix(digits, radix).ok()
}

/// Every character `s` writes, into `out`: as itself (UTF-8), `\uXXXX`, `\u{...}`,
/// `\UXXXXXXXX`, a surrogate pair of escapes, `&#...;` / `&#x...;`, and the numbers given to
/// `fromCharCode(` / `fromCodePoint(`. Each call of those with an argument that is not a
/// number written out is returned as "line N", for a warning.
pub fn glyphs_written(s: &str, out: &mut BTreeSet<u32>) -> Vec<String> {
    let b = s.as_bytes();
    let mut unknown = Vec::new();
    let mut line = 1;
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'\n' {
            line += 1;
            i += 1;
            continue;
        }
        if c >= 0x80 {
            // (the text is a str: a char starts here or this is a continuation byte)
            if let Some(ch) = s.get(i..).and_then(|r| r.chars().next()) {
                out.insert(ch as u32);
                i += ch.len_utf8();
            } else {
                i += 1;
            }
            continue;
        }
        if c == b'\\' && i + 1 < b.len() && (b[i + 1] == b'u' || b[i + 1] == b'U') {
            let (mut cp, used) = if b[i + 1] == b'u' && i + 2 < b.len() && b[i + 2] == b'{' {
                read_hex(b, i + 3, 8)
            } else {
                read_hex(b, i + 2, if b[i + 1] == b'u' { 4 } else { 8 })
            };
            // a surrogate pair, written as two escapes
            if (0xD800..=0xDBFF).contains(&cp) && used == 4 && b.get(i + 6..i + 8) == Some(b"\\u") {
                let (lo, used2) = read_hex(b, i + 8, 4);
                if used2 == 4 && (0xDC00..=0xDFFF).contains(&lo) {
                    cp = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
                }
            }
            if used > 0 && is_char(cp) {
                out.insert(cp);
            }
            i += 1;
            continue;
        }
        if c == b'&' && i + 2 < b.len() && b[i + 1] == b'#' {
            let hex = b[i + 2] == b'x' || b[i + 2] == b'X';
            let from = i + if hex { 3 } else { 2 };
            let mut to = from;
            while to < b.len() && (if hex { hex_value(b[to]).is_some() } else { b[to].is_ascii_digit() }) {
                to += 1;
            }
            if to > from && to < b.len() && b[to] == b';' && to - from <= 8 {
                let cp = u32::from_str_radix(&s[from..to], if hex { 16 } else { 10 }).unwrap_or(u32::MAX);
                if is_char(cp) {
                    out.insert(cp);
                }
            }
            i += 1;
            continue;
        }
        for name in ["fromCharCode(", "fromCodePoint("] {
            if !b[i..].starts_with(name.as_bytes()) {
                continue;
            }
            let open = i + name.len();
            let mut close = open;
            let mut depth = 1;
            while close < b.len() && depth > 0 {
                match b[close] {
                    b'(' => depth += 1,
                    b')' => depth -= 1,
                    _ => {}
                }
                if depth > 0 {
                    close += 1;
                }
            }
            let mut all = true;
            for a in s[open..close].split(',') {
                match number_literal(a).filter(|&cp| is_char(cp)) {
                    Some(cp) => {
                        out.insert(cp);
                    }
                    None => all = false,
                }
            }
            if !all {
                unknown.push(format!("line {line}"));
            }
        }
        i += 1;
    }
    unknown
}

/// What every cut keeps: printable ASCII (an icon font maps it too, and a screen writes it
/// as plain text) and the no-break space.
pub fn glyphs_always_kept(out: &mut BTreeSet<u32>) {
    out.extend(0x20..=0x7E);
    out.insert(0xA0);
}

// ---------------------------------------------------------------------------------------
// Reading and writing a font's big-endian fields
// ---------------------------------------------------------------------------------------

/// One table's bytes; every read is checked against its end.
#[derive(Clone, Copy, Default)]
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn has(&self, at: usize, len: usize) -> bool {
        !self.0.is_empty() && at <= self.0.len() && len <= self.0.len() - at
    }
    fn is_some(&self) -> bool {
        !self.0.is_empty()
    }
    fn u8(&self, at: usize) -> u32 {
        self.0.get(at).copied().unwrap_or(0) as u32
    }
    fn be16(&self, at: usize) -> u32 {
        self.u8(at) << 8 | self.u8(at + 1)
    }
    fn be32(&self, at: usize) -> u32 {
        self.be16(at) << 16 | self.be16(at + 2)
    }
    fn from(&self, at: usize) -> Bytes<'a> {
        Bytes(self.0.get(at..).unwrap_or(&[]))
    }
    fn range(&self, from: usize, to: usize) -> &'a [u8] {
        self.0.get(from..to).unwrap_or(&[])
    }
}

fn put8(v: &mut Vec<u8>, x: u32) {
    v.push(x as u8);
}
fn put16(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&(x as u16).to_be_bytes());
}
fn put32(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_be_bytes());
}
fn set16(v: &mut [u8], at: usize, x: u32) {
    v[at..at + 2].copy_from_slice(&(x as u16).to_be_bytes());
}
fn set32(v: &mut [u8], at: usize, x: u32) {
    v[at..at + 4].copy_from_slice(&x.to_be_bytes());
}

/// (2^floor(log2 n), floor(log2 n)) for the binary-search headers; (1, 0) for n < 2.
fn pow2_floor(n: u32) -> (u32, u32) {
    let (mut pow2, mut log2) = (1u32, 0u32);
    while pow2 * 2 <= n {
        pow2 *= 2;
        log2 += 1;
    }
    (pow2, log2)
}

// ---------------------------------------------------------------------------------------
// cmap: which glyph draws a character
// ---------------------------------------------------------------------------------------

/// The best Unicode subtable: a full-range one (format 12) if there is one, else a BMP one
/// (format 4).
fn find_cmap<'a>(cmap: Bytes<'a>) -> Option<(Bytes<'a>, u32)> {
    if !cmap.has(0, 4) {
        return None;
    }
    let n = cmap.be16(2) as usize;
    let mut best = None;
    let mut score = 0;
    for i in 0..n {
        if !cmap.has(4 + 8 * i, 8) {
            return None;
        }
        let (platform, encoding, off) = (cmap.be16(4 + 8 * i), cmap.be16(6 + 8 * i), cmap.be32(8 + 8 * i) as usize);
        if !(platform == 0 || (platform == 3 && (encoding == 1 || encoding == 10))) || !cmap.has(off, 2) {
            continue;
        }
        let f = cmap.be16(off);
        let s = match f {
            12 => 2,
            4 => 1,
            _ => 0,
        };
        if s > score {
            score = s;
            best = Some((cmap.from(off), f));
        }
    }
    best
}

/// The glyph `cp` maps to, 0 for none. Both formats keep their ranges sorted, so a
/// character is found by halving (a CJK font has thousands of ranges).
fn glyph_of(sub: Bytes, format: u32, cp: u32) -> u32 {
    if format == 12 {
        if !sub.has(0, 16) {
            return 0;
        }
        // a table cut short: the groups that are there
        let groups = (sub.be32(12) as usize).min((sub.0.len() - 16) / 12);
        let (mut lo, mut hi) = (0, groups);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if sub.be32(16 + 12 * mid + 4) < cp {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        if lo == groups {
            return 0;
        }
        let e = 16 + 12 * lo;
        let first = sub.be32(e);
        return if cp >= first { sub.be32(e + 8).wrapping_add(cp - first) } else { 0 };
    }
    // format 4
    if cp > 0xFFFF || !sub.has(0, 14) {
        return 0;
    }
    let segs = (sub.be16(6) / 2) as usize;
    let ends = 14;
    let starts = ends + 2 * segs + 2;
    let deltas = starts + 2 * segs;
    let ranges = deltas + 2 * segs;
    if !sub.has(ranges, 2 * segs) {
        return 0;
    }
    let (mut lo, mut hi) = (0, segs);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if sub.be16(ends + 2 * mid) < cp {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    if lo == segs {
        return 0;
    }
    let i = lo;
    let start = sub.be16(starts + 2 * i);
    if cp < start {
        return 0;
    }
    let delta = sub.be16(deltas + 2 * i);
    let range = sub.be16(ranges + 2 * i) as usize;
    if range == 0 {
        return (cp + delta) & 0xFFFF;
    }
    let at = ranges + 2 * i + range + 2 * (cp - start) as usize;
    if !sub.has(at, 2) {
        return 0;
    }
    let g = sub.be16(at);
    if g != 0 { (g + delta) & 0xFFFF } else { 0 }
}

/// A cmap of exactly `map` (character -> glyph, sorted): format 4 under (3,1) for the BMP,
/// and format 12 under (3,10) as well when a character is past it.
fn write_cmap(map: &[(u32, u32)]) -> Vec<u8> {
    #[derive(Clone, Copy)]
    struct Run {
        first: u32,
        last: u32,
        glyph: u32,
    }
    // runs of characters whose glyphs follow on
    let mut runs: Vec<Run> = Vec::new();
    for &(cp, g) in map {
        match runs.last_mut() {
            Some(r) if cp == r.last + 1 && g == r.glyph + (r.last - r.first) + 1 => r.last += 1,
            _ => runs.push(Run { first: cp, last: cp, glyph: g }),
        }
    }
    let mut bmp: Vec<Run> = runs.iter().filter(|r| r.first <= 0xFFFE).map(|r| Run { last: r.last.min(0xFFFE), ..*r }).collect();
    bmp.push(Run { first: 0xFFFF, last: 0xFFFF, glyph: 0x10000 }); // the closing segment: to glyph 0
    // a format 4 table's length is 16 bits: past 8190 segments format 12 alone maps the BMP
    let f4_fits = 16 + 8 * bmp.len() <= 0xFFFF;
    let mut f4 = Vec::new();
    if f4_fits {
        let segs = bmp.len() as u32;
        let (pow2, log2) = pow2_floor(segs);
        put16(&mut f4, 4);
        put16(&mut f4, 16 + 8 * segs);
        put16(&mut f4, 0); // language
        put16(&mut f4, segs * 2);
        put16(&mut f4, pow2 * 2);
        put16(&mut f4, log2);
        put16(&mut f4, segs * 2 - pow2 * 2);
        for r in &bmp {
            put16(&mut f4, r.last);
        }
        put16(&mut f4, 0); // reserved
        for r in &bmp {
            put16(&mut f4, r.first);
        }
        for r in &bmp {
            put16(&mut f4, r.glyph.wrapping_sub(r.first) & 0xFFFF);
        }
        for _ in &bmp {
            put16(&mut f4, 0);
        }
    }
    let full = !f4_fits || map.last().is_some_and(|m| m.0 > 0xFFFF);
    let mut f12 = Vec::new();
    if full {
        put16(&mut f12, 12);
        put16(&mut f12, 0);
        put32(&mut f12, 16 + 12 * runs.len() as u32);
        put32(&mut f12, 0); // language
        put32(&mut f12, runs.len() as u32);
        for r in &runs {
            put32(&mut f12, r.first);
            put32(&mut f12, r.last);
            put32(&mut f12, r.glyph);
        }
    }
    let records: u32 = if full { 2 } else { 1 };
    let mut out = Vec::new();
    put16(&mut out, 0);
    put16(&mut out, records);
    // (3,1) is the format 4 table, or the format 12 one when there is none: a reader that
    // looks for (3,1) alone still finds the BMP
    put16(&mut out, 3);
    put16(&mut out, 1);
    put32(&mut out, 4 + 8 * records);
    if full {
        put16(&mut out, 3);
        put16(&mut out, 10);
        put32(&mut out, 4 + 8 * records + f4.len() as u32);
    }
    out.extend(f4);
    out.extend(f12);
    out
}

// ---------------------------------------------------------------------------------------
// TrueType outlines: glyf and loca
// ---------------------------------------------------------------------------------------

fn glyph_range(loca: Bytes, long_loca: bool, g: usize) -> Option<(usize, usize)> {
    let (from, to) = if long_loca {
        if !loca.has(4 * g, 8) {
            return None;
        }
        (loca.be32(4 * g) as usize, loca.be32(4 * g + 4) as usize)
    } else {
        if !loca.has(2 * g, 4) {
            return None;
        }
        (loca.be16(2 * g) as usize * 2, loca.be16(2 * g + 2) as usize * 2)
    };
    (from <= to).then_some((from, to))
}

/// The glyphs a composite glyph is built from join the set, and theirs, and so on.
fn close_composites(glyf: Bytes, loca: Bytes, long_loca: bool, keep: &mut [bool]) -> Result<(), String> {
    let glyphs = keep.len();
    let mut todo: Vec<usize> = (0..glyphs).filter(|&g| keep[g]).collect();
    while let Some(g) = todo.pop() {
        let Some((from, to)) = glyph_range(loca, long_loca, g).filter(|&(f, t)| glyf.has(f, t - f)) else {
            return Err("a glyph outside the glyf table".into());
        };
        if to - from < 10 || (glyf.be16(from) as u16 as i16) >= 0 {
            continue; // empty, or simple
        }
        let mut at = from + 10;
        loop {
            if at + 4 > to {
                return Err("a composite glyph cut short".into());
            }
            let (flags, part) = (glyf.be16(at), glyf.be16(at + 2) as usize);
            if part < glyphs && !keep[part] {
                keep[part] = true;
                todo.push(part);
            }
            at += 4 + if flags & 0x0001 != 0 { 4 } else { 2 }; // ARG_1_AND_2_ARE_WORDS
            at += if flags & 0x0008 != 0 {
                2
            } else if flags & 0x0040 != 0 {
                4
            } else if flags & 0x0080 != 0 {
                8
            } else {
                0
            }; // the scale
            if flags & 0x0020 == 0 {
                break; // no MORE_COMPONENTS
            }
        }
    }
    Ok(())
}

fn write_glyf(glyf: Bytes, loca: Bytes, long_loca: bool, keep: &[bool]) -> Result<(Vec<u8>, Vec<u8>, bool), String> {
    let mut new_glyf = Vec::new();
    let mut offsets = Vec::with_capacity(keep.len() + 1);
    for (g, &k) in keep.iter().enumerate() {
        offsets.push(new_glyf.len() as u32);
        if !k {
            continue;
        }
        let Some((from, to)) = glyph_range(loca, long_loca, g).filter(|&(f, t)| glyf.has(f, t - f)) else {
            return Err("a glyph outside the glyf table".into());
        };
        new_glyf.extend_from_slice(glyf.range(from, to));
        while new_glyf.len() % 4 != 0 {
            new_glyf.push(0);
        }
    }
    offsets.push(new_glyf.len() as u32);
    let new_long = long_loca || new_glyf.len() / 2 > 0xFFFF;
    let mut new_loca = Vec::new();
    for o in offsets {
        if new_long {
            put32(&mut new_loca, o);
        } else {
            put16(&mut new_loca, o / 2);
        }
    }
    Ok((new_glyf, new_loca, new_long))
}

/// A kern table with only the pairs whose glyphs are both kept, for the one form the
/// renderer reads (version 0, one format 0 subtable); anything else is kept as it was.
fn write_kern(kern: Bytes, keep: &[bool]) -> Vec<u8> {
    let same = kern.0.to_vec();
    if !kern.has(0, 18) || kern.be16(0) != 0 || kern.be16(2) != 1 || (kern.be16(8) >> 8) != 0 {
        return same;
    }
    let pairs = kern.be16(10) as usize;
    if !kern.has(18, 6 * pairs) {
        return same;
    }
    let kept_glyph = |g: usize| keep.get(g).copied().unwrap_or(false);
    let mut kept = Vec::new();
    let mut n: u32 = 0;
    for i in 0..pairs {
        let p = 18 + 6 * i;
        if kept_glyph(kern.be16(p) as usize) && kept_glyph(kern.be16(p + 2) as usize) {
            kept.extend_from_slice(kern.range(p, p + 6));
            n += 1;
        }
    }
    let (pow2, log2) = pow2_floor(n);
    let mut out = Vec::new();
    put16(&mut out, 0);
    put16(&mut out, 1);
    put16(&mut out, 0); // the subtable's version
    put16(&mut out, (14 + 6 * n) & 0xFFFF);
    put16(&mut out, kern.be16(8)); // coverage
    put16(&mut out, n);
    put16(&mut out, if n > 0 { pow2 * 6 } else { 0 });
    put16(&mut out, if n > 0 { log2 } else { 0 });
    put16(&mut out, if n > 0 { (n - pow2) * 6 } else { 0 });
    out.extend(kept);
    out
}

// ---------------------------------------------------------------------------------------
// GSUB: the glyphs shaping can put in place of the kept ones
// ---------------------------------------------------------------------------------------

/// Each glyph an OpenType coverage table at `at` names, with its coverage index. False when
/// the table is not one that can be read.
fn each_covered(t: Bytes, at: usize, mut f: impl FnMut(u32, u32)) -> bool {
    if !t.has(at, 4) {
        return false;
    }
    let (format, n) = (t.be16(at), t.be16(at + 2) as usize);
    match format {
        1 => {
            if !t.has(at + 4, 2 * n) {
                return false;
            }
            for i in 0..n {
                f(t.be16(at + 4 + 2 * i), i as u32);
            }
            true
        }
        2 => {
            if !t.has(at + 4, 6 * n) {
                return false;
            }
            for i in 0..n {
                let r = at + 4 + 6 * i;
                let (from, to, first) = (t.be16(r), t.be16(r + 2), t.be16(r + 4));
                for g in from..=to {
                    f(g, first + (g - from));
                }
            }
            true
        }
        _ => false,
    }
}

/// One GSUB subtable of lookup type `ty` at `s`: every glyph it can write where the kept
/// glyphs are joins `keep`. True when any did.
fn gsub_subtable(t: Bytes, s: usize, ty: u32, keep: &mut [bool]) -> bool {
    let glyphs = keep.len();
    if !t.has(s, 6) {
        return false;
    }
    let format = t.be16(s);
    // an extension: the real subtable, of its own type, 32 bits away
    if ty == 7 {
        if format != 1 || !t.has(s, 8) {
            return false;
        }
        let real = t.be16(s + 2);
        return real != 7 && gsub_subtable(t, s + t.be32(s + 4) as usize, real, keep);
    }
    let cov = s + t.be16(s + 2) as usize;
    // (what to add is gathered first: the coverage walk only reads `keep`)
    let mut adds: Vec<u32> = Vec::new();
    {
        let kept = |g: u32| (g as usize) < glyphs && keep[g as usize];
        match ty {
            // single: g becomes g + delta, or the i-th substitute
            1 if format == 1 => {
                let delta = t.be16(s + 4);
                each_covered(t, cov, |g, _| {
                    if kept(g) {
                        adds.push((g + delta) & 0xFFFF);
                    }
                });
            }
            1 if format == 2 => {
                let n = t.be16(s + 4);
                if t.has(s + 6, 2 * n as usize) {
                    each_covered(t, cov, |g, i| {
                        if kept(g) && i < n {
                            adds.push(t.be16(s + 6 + 2 * i as usize));
                        }
                    });
                }
            }
            // multiple: g becomes a sequence; alternate: one of a set -- the same shape
            2 | 3 => {
                let n = t.be16(s + 4);
                if format == 1 && t.has(s + 6, 2 * n as usize) {
                    each_covered(t, cov, |g, i| {
                        if !kept(g) || i >= n {
                            return;
                        }
                        let seq = s + t.be16(s + 6 + 2 * i as usize) as usize;
                        if !t.has(seq, 2) {
                            return;
                        }
                        let m = t.be16(seq) as usize;
                        if t.has(seq + 2, 2 * m) {
                            adds.extend((0..m).map(|k| t.be16(seq + 2 + 2 * k)));
                        }
                    });
                }
            }
            // ligature: g and the components after it become one glyph
            4 => {
                let n = t.be16(s + 4);
                if format == 1 && t.has(s + 6, 2 * n as usize) {
                    each_covered(t, cov, |g, i| {
                        if !kept(g) || i >= n {
                            return;
                        }
                        let set = s + t.be16(s + 6 + 2 * i as usize) as usize;
                        if !t.has(set, 2) {
                            return;
                        }
                        let m = t.be16(set) as usize;
                        if !t.has(set + 2, 2 * m) {
                            return;
                        }
                        for k in 0..m {
                            let lig = set + t.be16(set + 2 + 2 * k) as usize;
                            if !t.has(lig, 4) {
                                continue;
                            }
                            let (out, parts) = (t.be16(lig), t.be16(lig + 2) as usize);
                            if parts == 0 || !t.has(lig + 4, 2 * (parts - 1)) {
                                continue;
                            }
                            if (0..parts - 1).all(|c| kept(t.be16(lig + 4 + 2 * c))) {
                                adds.push(out);
                            }
                        }
                    });
                }
            }
            // reverse chaining single: g becomes the i-th substitute
            8 if format == 1 => {
                let mut at = s + 4;
                let ok = (|| {
                    if !t.has(at, 2) {
                        return None;
                    }
                    at += 2 + 2 * t.be16(at) as usize; // backtrack coverages
                    if !t.has(at, 2) {
                        return None;
                    }
                    at += 2 + 2 * t.be16(at) as usize; // lookahead coverages
                    if !t.has(at, 2) {
                        return None;
                    }
                    let n = t.be16(at);
                    t.has(at + 2, 2 * n as usize).then_some(n)
                })();
                if let Some(n) = ok {
                    each_covered(t, cov, |g, i| {
                        if kept(g) && i < n {
                            adds.push(t.be16(at + 2 + 2 * i as usize));
                        }
                    });
                }
            }
            // contextual (5, 6): what they call is a lookup of its own, read on its own
            _ => {}
        }
    }
    let mut added = false;
    for g in adds {
        if (g as usize) < glyphs && !keep[g as usize] {
            keep[g as usize] = true;
            added = true;
        }
    }
    added
}

/// Every glyph GSUB can produce from the kept ones -- a ligature such as Material Icons'
/// "home", an alternate, a contextual form -- joins `keep`, and again from those, until
/// nothing more does. Contextual lookups are read as if their context always held: a glyph
/// too many costs little, one too few draws nothing.
fn close_gsub(gsub: Bytes, keep: &mut [bool]) {
    if !gsub.has(0, 10) {
        return;
    }
    let list = gsub.be16(8) as usize;
    if !gsub.has(list, 2) {
        return;
    }
    let lookups = gsub.be16(list) as usize;
    if !gsub.has(list + 2, 2 * lookups) {
        return;
    }
    for _round in 0..=keep.len() {
        let mut added = false;
        for l in 0..lookups {
            let lk = list + gsub.be16(list + 2 + 2 * l) as usize;
            if !gsub.has(lk, 6) {
                continue;
            }
            let (ty, subs) = (gsub.be16(lk), gsub.be16(lk + 4) as usize);
            if !gsub.has(lk + 6, 2 * subs) {
                continue;
            }
            for k in 0..subs {
                added |= gsub_subtable(gsub, lk + gsub.be16(lk + 6 + 2 * k) as usize, ty, keep);
            }
        }
        if !added {
            break;
        }
    }
}

// ---------------------------------------------------------------------------------------
// CFF outlines
// ---------------------------------------------------------------------------------------

/// An INDEX: where each item's bytes are ([from, to) in the table), and where it ends.
#[derive(Default)]
struct Index {
    items: Vec<(usize, usize)>,
    begin: usize,
    end: usize,
}

fn read_index(t: Bytes, at: usize) -> Option<Index> {
    let mut ix = Index { begin: at, ..Index::default() };
    if !t.has(at, 2) {
        return None;
    }
    let count = t.be16(at) as usize;
    if count == 0 {
        ix.end = at + 2;
        return Some(ix);
    }
    if !t.has(at + 2, 1) {
        return None;
    }
    let size = t.u8(at + 2) as usize;
    if !(1..=4).contains(&size) || !t.has(at + 3, (count + 1) * size) {
        return None;
    }
    let base = at + 3 + (count + 1) * size - 1;
    let offset = |i: usize| (0..size).fold(0usize, |v, k| v << 8 | t.u8(at + 3 + i * size + k) as usize);
    for i in 0..count {
        let (a, b) = (base + offset(i), base + offset(i + 1));
        if b < a || !t.has(a, b - a) {
            return None;
        }
        ix.items.push((a, b));
    }
    ix.end = base + offset(count);
    t.has(ix.end, 0).then_some(ix)
}

fn write_index(out: &mut Vec<u8>, items: &[Vec<u8>]) {
    put16(out, items.len() as u32);
    if items.is_empty() {
        return;
    }
    let total = 1 + items.iter().map(Vec::len).sum::<usize>();
    let size: u32 = if total <= 0xFF {
        1
    } else if total <= 0xFFFF {
        2
    } else if total <= 0xFF_FFFF {
        3
    } else {
        4
    };
    put8(out, size);
    let offset = |out: &mut Vec<u8>, v: usize| {
        for k in (0..size).rev() {
            out.push((v >> (8 * k)) as u8);
        }
    };
    let mut at = 1;
    offset(out, at);
    for it in items {
        at += it.len();
        offset(out, at);
    }
    for it in items {
        out.extend_from_slice(it);
    }
}

/// One DICT entry: its operator (12 x is 1200 + x), its operands as written, and their
/// values where they are whole numbers.
#[derive(Clone, Default)]
struct Entry {
    op: u32,
    raw: Vec<u8>,
    ints: Vec<i32>,
}

fn read_dict(t: Bytes, from: usize, to: usize) -> Option<Vec<Entry>> {
    let mut out = Vec::new();
    let mut e = Entry::default();
    let mut i = from;
    while i < to {
        let b = t.u8(i);
        if b <= 21 {
            if b == 12 {
                if i + 1 >= to {
                    return None;
                }
                e.op = 1200 + t.u8(i + 1);
                i += 2;
            } else {
                e.op = b;
                i += 1;
            }
            out.push(std::mem::take(&mut e));
            continue;
        }
        let start = i;
        if b == 28 || b == 29 {
            let n = if b == 28 { 2 } else { 4 };
            if i + n >= to {
                return None;
            }
            e.ints.push(if b == 28 { t.be16(i + 1) as u16 as i16 as i32 } else { t.be32(i + 1) as i32 });
            i += 1 + n;
        } else if b == 30 {
            i += 1; // a real, nibble by nibble, to an 0xf nibble
            while i < to && (t.u8(i) & 0x0F) != 0x0F && (t.u8(i) & 0xF0) != 0xF0 {
                i += 1;
            }
            if i >= to {
                return None;
            }
            i += 1;
            e.ints.push(0);
        } else if (32..=246).contains(&b) {
            e.ints.push(b as i32 - 139);
            i += 1;
        } else if (247..=254).contains(&b) {
            if i + 1 >= to {
                return None;
            }
            let w = (b as i32 - if b <= 250 { 247 } else { 251 }) * 256 + t.u8(i + 1) as i32 + 108;
            e.ints.push(if b <= 250 { w } else { -w });
            i += 2;
        } else {
            return None;
        }
        e.raw.extend_from_slice(t.range(start, i));
    }
    e.raw.is_empty().then_some(out)
}

fn find_op(d: &[Entry], op: u32) -> Option<&Entry> {
    d.iter().find(|e| e.op == op)
}

/// A DICT written again with the operators in `values` given those whole numbers, each as
/// five bytes, so its size does not depend on them.
fn write_dict(d: &[Entry], values: &BTreeMap<u32, Vec<i32>>) -> Vec<u8> {
    let mut out = Vec::new();
    for e in d {
        match values.get(&e.op) {
            None => out.extend_from_slice(&e.raw),
            Some(vs) => {
                for &v in vs {
                    put8(&mut out, 29);
                    put32(&mut out, v as u32);
                }
            }
        }
        if e.op >= 1200 {
            put8(&mut out, 12);
            put8(&mut out, e.op - 1200);
        } else {
            put8(&mut out, e.op);
        }
    }
    out
}

/// How long a charset is: one SID a glyph after .notdef, in one of three forms.
fn charset_length(t: Bytes, at: usize, glyphs: usize) -> Option<usize> {
    if !t.has(at, 1) {
        return None;
    }
    let format = t.u8(at);
    if format == 0 {
        let len = 1 + 2 * glyphs.saturating_sub(1);
        return t.has(at, len).then_some(len);
    }
    if format != 1 && format != 2 {
        return None;
    }
    let n = if format == 1 { 3 } else { 4 };
    let mut i = at + 1;
    let mut covered = 1usize;
    while covered < glyphs {
        if !t.has(i, n) {
            return None;
        }
        covered += 1 + if format == 1 { t.u8(i + 2) as usize } else { t.be16(i + 2) as usize };
        i += n;
    }
    Some(i - at)
}

fn encoding_length(t: Bytes, at: usize) -> Option<usize> {
    if !t.has(at, 2) {
        return None;
    }
    let format = t.u8(at) & 0x7F;
    if format > 1 {
        return None;
    }
    let mut i = at + 2 + t.u8(at + 1) as usize * if format == 0 { 1 } else { 2 };
    if t.u8(at) & 0x80 != 0 {
        if !t.has(i, 1) {
            return None;
        }
        i += 1 + 3 * t.u8(i) as usize;
    }
    let len = i - at;
    t.has(at, len).then_some(len)
}

fn fdselect_length(t: Bytes, at: usize, glyphs: usize) -> Option<usize> {
    if !t.has(at, 1) {
        return None;
    }
    let len = match t.u8(at) {
        0 => 1 + glyphs,
        3 if t.has(at, 3) => 1 + 2 + 3 * t.be16(at + 1) as usize + 2,
        _ => return None,
    };
    t.has(at, len).then_some(len)
}

/// A Private DICT and its local subroutines (the whole INDEX, as it was), to be put down
/// again.
struct Private<'a> {
    dict: Vec<Entry>,
    subrs: &'a [u8],
}

fn read_private<'a>(t: Bytes<'a>, e: Option<&Entry>) -> Option<Private<'a>> {
    let e = e?;
    if e.ints.len() != 2 || e.ints[0] < 0 || e.ints[1] < 0 || !t.has(e.ints[1] as usize, e.ints[0] as usize) {
        return None;
    }
    let at = e.ints[1] as usize;
    let dict = read_dict(t, at, at + e.ints[0] as usize)?;
    let mut subrs: &[u8] = &[];
    if let Some(s) = find_op(&dict, 19) {
        if s.ints.len() != 1 || s.ints[0] < 0 {
            return None;
        }
        let ix = read_index(t, at + s.ints[0] as usize)?;
        subrs = t.range(ix.begin, ix.end);
    }
    Some(Private { dict, subrs })
}

/// The Private DICT at `out`'s end with its Subrs straight after it: (where the DICT
/// starts, how long it is).
fn write_private(out: &mut Vec<u8>, p: &Private) -> (i32, i32) {
    let mut v = BTreeMap::new();
    let has_subrs = !p.subrs.is_empty();
    if has_subrs {
        v.insert(19, vec![0]);
    }
    let mut d = write_dict(&p.dict, &v);
    if has_subrs {
        v.insert(19, vec![d.len() as i32]); // the Subrs follow the DICT
        d = write_dict(&p.dict, &v);
    }
    let at = out.len() as i32;
    let size = d.len() as i32;
    out.extend(d);
    out.extend_from_slice(p.subrs);
    (at, size)
}

fn write_cff(t: Bytes, glyphs: usize, keep: &[bool]) -> Option<Vec<u8>> {
    if !t.has(0, 4) {
        return None;
    }
    let header = t.u8(2) as usize;
    let names = read_index(t, header)?;
    let tops = read_index(t, names.end)?;
    if tops.items.len() != 1 {
        return None;
    }
    let strings = read_index(t, tops.end)?;
    let gsubrs = read_index(t, strings.end)?;
    let top = read_dict(t, tops.items[0].0, tops.items[0].1)?;
    if let Some(ty) = find_op(&top, 1206)
        && (ty.ints.len() != 1 || ty.ints[0] != 2)
    {
        return None;
    }

    // the outlines, every one not kept a bare endchar
    let cs = find_op(&top, 17)?;
    if cs.ints.len() != 1 {
        return None;
    }
    let chars = read_index(t, cs.ints[0] as usize)?;
    if chars.items.len() != glyphs {
        return None;
    }
    let outlines: Vec<Vec<u8>> = (0..glyphs).map(|g| if keep[g] { t.range(chars.items[g].0, chars.items[g].1).to_vec() } else { vec![14] }).collect();
    let mut new_chars = Vec::new();
    write_index(&mut new_chars, &outlines);

    // what the top DICT points at, put down again after it
    let one_offset = |op: u32| -> Option<Option<i32>> {
        match find_op(&top, op) {
            None => Some(None),
            Some(e) if e.ints.len() != 1 || e.ints[0] < 0 => None,
            Some(e) => Some(Some(e.ints[0])),
        }
    };
    let mut charset: &[u8] = &[];
    if let Some(at) = one_offset(15)?.filter(|&a| a > 2) {
        let len = charset_length(t, at as usize, glyphs)?;
        charset = t.range(at as usize, at as usize + len);
    }
    let mut encoding: &[u8] = &[];
    if let Some(at) = one_offset(16)?.filter(|&a| a > 1) {
        let len = encoding_length(t, at as usize)?;
        encoding = t.range(at as usize, at as usize + len);
    }
    let cid = find_op(&top, 1230).is_some();
    let mut fdselect: &[u8] = &[];
    let mut fds: Vec<Vec<Entry>> = Vec::new();
    let mut privates: Vec<Private> = Vec::new();
    if cid {
        let at = one_offset(1237)??;
        let len = fdselect_length(t, at as usize, glyphs)?;
        fdselect = t.range(at as usize, at as usize + len);
        let fa = one_offset(1236)??;
        let fdarray = read_index(t, fa as usize)?;
        for &(a, b) in &fdarray.items {
            let fd = read_dict(t, a, b)?;
            privates.push(read_private(t, find_op(&fd, 18))?);
            fds.push(fd);
        }
    } else {
        privates.push(read_private(t, find_op(&top, 18))?);
    }

    // The top DICT's size does not depend on the offsets it is given, so it is written once
    // to measure and once more with them.
    let mut v: BTreeMap<u32, Vec<i32>> = BTreeMap::new();
    for op in [15, 16, 17, 1236, 1237] {
        if let Some(x) = find_op(&top, op) {
            v.insert(op, vec![0; x.ints.len()]);
        }
    }
    if !cid {
        v.insert(18, vec![0, 0]);
    }
    if charset.is_empty() {
        v.remove(&15); // a predefined charset keeps its number
    }
    if encoding.is_empty() {
        v.remove(&16);
    }
    let top_size = write_dict(&top, &v).len();

    let mut head = t.range(0, header).to_vec();
    head.extend_from_slice(t.range(names.begin, names.end));
    let after_top = head.len() + 2 + 1 + 2 * 4 + top_size; // a one-item INDEX, offsets of 4
    let mut body: Vec<u8> = Vec::new(); // everything after the top DICT INDEX
    body.extend_from_slice(t.range(strings.begin, strings.end));
    body.extend_from_slice(t.range(gsubrs.begin, gsubrs.end));
    let place = |body: &mut Vec<u8>, b: &[u8]| {
        let at = (after_top + body.len()) as i32;
        body.extend_from_slice(b);
        at
    };
    if !charset.is_empty() {
        let at = place(&mut body, charset);
        v.insert(15, vec![at]);
    }
    if !encoding.is_empty() {
        let at = place(&mut body, encoding);
        v.insert(16, vec![at]);
    }
    if !fdselect.is_empty() {
        let at = place(&mut body, fdselect);
        v.insert(1237, vec![at]);
    }
    v.insert(17, vec![(after_top + body.len()) as i32]);
    body.extend(new_chars);

    // the Private DICTs (and their Subrs), then for a CID font the FDArray pointing at them
    let mut placed: Vec<(i32, i32)> = Vec::new();
    for p in &privates {
        let mut blob = Vec::new();
        let (at, size) = write_private(&mut blob, p);
        placed.push(((after_top + body.len()) as i32 + at, size));
        body.extend(blob);
    }
    if cid {
        let dicts: Vec<Vec<u8>> = fds.iter().zip(&placed).map(|(fd, &(at, size))| write_dict(fd, &BTreeMap::from([(18, vec![size, at])]))).collect();
        v.insert(1236, vec![(after_top + body.len()) as i32]);
        let mut fdarray = Vec::new();
        write_index(&mut fdarray, &dicts);
        body.extend(fdarray);
    } else {
        v.insert(18, vec![placed[0].1, placed[0].0]);
    }

    let top_dict = write_dict(&top, &v);
    if top_dict.len() != top_size {
        return None;
    }
    let mut out = head;
    put16(&mut out, 1);
    put8(&mut out, 4);
    put32(&mut out, 1);
    put32(&mut out, 1 + top_dict.len() as u32);
    out.extend(top_dict);
    if out.len() != after_top {
        return None;
    }
    out.extend(body);
    Some(out)
}

// ---------------------------------------------------------------------------------------
// The font file
// ---------------------------------------------------------------------------------------

fn checksum(v: &[u8]) -> u32 {
    v.chunks(4).fold(0u32, |sum, c| {
        let mut w = [0u8; 4];
        w[..c.len()].copy_from_slice(c);
        sum.wrapping_add(u32::from_be_bytes(w))
    })
}

fn write_font(version: u32, tables: &BTreeMap<[u8; 4], Vec<u8>>) -> Vec<u8> {
    let n = tables.len() as u32;
    let (pow2, log2) = pow2_floor(n);
    let mut out = Vec::new();
    put32(&mut out, version);
    put16(&mut out, n);
    put16(&mut out, pow2 * 16);
    put16(&mut out, log2);
    put16(&mut out, n * 16 - pow2 * 16);
    let dir_end = 12 + 16 * n as usize;
    let mut head_at = None;
    let mut data = Vec::new();
    for (tag, body) in tables {
        // (a BTreeMap: sorted by tag, as the directory must be)
        let at = dir_end + data.len();
        let mut body = body.clone();
        if tag == b"head" {
            set32(&mut body, 8, 0); // checkSumAdjustment, worked out below
            head_at = Some(at);
        }
        out.extend_from_slice(tag);
        put32(&mut out, checksum(&body));
        put32(&mut out, at as u32);
        put32(&mut out, body.len() as u32);
        data.extend(body);
        while data.len() % 4 != 0 {
            data.push(0);
        }
    }
    out.extend(data);
    if let Some(at) = head_at {
        let adj = 0xB1B0_AFBAu32.wrapping_sub(checksum(&out));
        set32(&mut out, at + 8, adj);
    }
    out
}

/// What a cut kept.
pub struct Cut {
    pub font: Vec<u8>,
    pub kept: usize,
    pub total: usize,
}

/// `data` cut to `chars` (each in its other case too); with `ligatures`, GSUB's closure and
/// the GSUB/GDEF tables are kept as well.
pub fn subset_font(data: &[u8], chars: &BTreeSet<u32>, ligatures: bool) -> Result<Cut, String> {
    let file = Bytes(data);
    if data.len() < 12 {
        return Err("not a font".into());
    }
    let version = file.be32(0);
    if version == 0x7474_6366 {
        return Err("a font collection (.ttc) cannot be cut down; name one of its fonts as its own file".into());
    }
    if version != 0x0001_0000 && version != 0x4F54_544F && version != 0x7472_7565 {
        return Err("not a TrueType or OpenType font".into());
    }
    let n = file.be16(4) as usize;
    if data.len() < 12 + 16 * n {
        return Err("a font whose table directory is cut short".into());
    }
    let mut tables_in: BTreeMap<[u8; 4], Bytes> = BTreeMap::new();
    for i in 0..n {
        let r = 12 + 16 * i;
        let (off, len) = (file.be32(r + 8) as usize, file.be32(r + 12) as usize);
        if off > data.len() || len > data.len() - off {
            return Err("a font table outside the file".into());
        }
        let tag: [u8; 4] = data[r..r + 4].try_into().unwrap_or([0; 4]);
        tables_in.insert(tag, Bytes(&data[off..off + len]));
    }
    let get = |tag: &[u8; 4]| tables_in.get(tag).copied().unwrap_or_default();
    if get(b"CFF2").is_some() {
        return Err("a variable CFF2 font cannot be cut down".into());
    }
    let (maxp, head) = (get(b"maxp"), get(b"head"));
    if !maxp.has(4, 2) || !head.has(50, 2) {
        return Err("a font without its head or maxp".into());
    }
    let glyphs = maxp.be16(4) as usize;
    let Some((sub, format)) = find_cmap(get(b"cmap")) else {
        return Err("a font with no Unicode cmap rdil can read (format 4 or 12)".into());
    };

    // the glyphs to keep: .notdef, and one for each character the font has...
    let mut keep = vec![false; glyphs];
    if glyphs > 0 {
        keep[0] = true;
    }
    // ...and each one's other case: a label shown in capitals draws "AÇÃO" from the "ação"
    // the source wrote (rdil-text's mapping is the runtime's own)
    let mut cased = chars.clone();
    for &cp in chars {
        cased.insert(rdil_text::ucase::to_upper(cp));
        cased.insert(rdil_text::ucase::to_lower(cp));
    }
    let mut map = Vec::new();
    for &cp in &cased {
        let g = glyph_of(sub, format, cp) as usize;
        if g > 0 && g < glyphs {
            keep[g] = true;
            map.push((cp, g as u32));
        }
    }
    // ...and, for a font drawn by ligature, what shaping can put in their place. Only when
    // asked: Font Awesome names every icon by a ligature of ASCII letters, which every cut
    // keeps, so the closure would keep all its icons.
    if ligatures {
        close_gsub(get(b"GSUB"), &mut keep);
    }

    let mut tables: BTreeMap<[u8; 4], Vec<u8>> = BTreeMap::new();
    // what rdil reads, the renderer and HarfBuzz included; the rest (hinting, DSIG, vertical
    // metrics...) is left behind, and GSUB and GDEF with it unless the cut keeps ligatures
    for tag in [b"head", b"hhea", b"hmtx", b"maxp", b"name", b"OS/2", b"kern", b"GPOS", b"GSUB", b"GDEF", b"meta"] {
        if !ligatures && (tag == b"GSUB" || tag == b"GDEF") {
            continue;
        }
        let b = get(tag);
        if b.is_some() {
            tables.insert(*tag, b.0.to_vec());
        }
    }
    tables.insert(*b"cmap", write_cmap(&map));
    let post = get(b"post");
    if post.has(0, 32) {
        // format 3: the metrics without a name for every glyph
        let mut p = post.range(0, 32).to_vec();
        set32(&mut p, 0, 0x0003_0000);
        tables.insert(*b"post", p);
    }

    let cff = get(b"CFF ");
    if cff.is_some() {
        let cut = write_cff(cff, glyphs, &keep).ok_or_else(|| "a CFF table rdil cannot read".to_string())?;
        tables.insert(*b"CFF ", cut);
    } else {
        let (glyf, loca) = (get(b"glyf"), get(b"loca"));
        let long_loca = head.be16(50) != 0;
        if !glyf.is_some() || !loca.is_some() {
            return Err("a font with neither CFF nor glyf outlines".into());
        }
        close_composites(glyf, loca, long_loca, &mut keep)?;
        let (new_glyf, new_loca, new_long) = write_glyf(glyf, loca, long_loca, &keep)?;
        tables.insert(*b"glyf", new_glyf);
        tables.insert(*b"loca", new_loca);
        if let Some(h) = tables.get_mut(b"head") {
            set16(h, 50, u32::from(new_long));
        }
    }
    if tables.contains_key(b"kern") {
        tables.insert(*b"kern", write_kern(get(b"kern"), &keep));
    }
    let kept = keep.iter().filter(|&&k| k).count();
    Ok(Cut { font: write_font(version, &tables), kept, total: glyphs })
}

/// The characters `sources` write, with what every cut keeps. Each warning is
/// "<file>: line N: ..." for a `fromCharCode()` of a value not written out.
pub fn chars_of(sources: &[std::path::PathBuf]) -> Result<(BTreeSet<u32>, Vec<String>), String> {
    let mut chars = BTreeSet::new();
    glyphs_always_kept(&mut chars);
    let mut warnings = Vec::new();
    for p in sources {
        let bytes = std::fs::read(p).map_err(|_| format!("cannot read {}", p.display()))?;
        let text = String::from_utf8_lossy(&bytes);
        for where_ in glyphs_written(&text, &mut chars) {
            warnings.push(format!(
                "{}: {where_}: warning: String.fromCharCode() of a value that is not written out; a GLYPHS font keeps only the characters the sources write, so write this one somewhere too",
                p.display()
            ));
        }
    }
    Ok((chars, warnings))
}

/// `font` cut to what `sources` write, written to `out` only when it changes (so what packs
/// it does not run again). The line to print on success.
pub fn cut_to_file(font: &std::path::Path, out: &std::path::Path, sources: &[std::path::PathBuf], ligatures: bool) -> Result<(String, Vec<String>), String> {
    let data = std::fs::read(font).map_err(|_| format!("cannot read {}", font.display()))?;
    let (chars, warnings) = chars_of(sources)?;
    let cut = subset_font(&data, &chars, ligatures).map_err(|e| format!("{}: {e}", font.display()))?;
    if std::fs::read(out).ok().as_deref() != Some(&cut.font[..]) {
        std::fs::write(out, &cut.font).map_err(|_| format!("cannot write {}", out.display()))?;
    }
    let line = format!("{}: {} of {} glyphs, {} KB -> {} KB", font.display(), cut.kept, cut.total, data.len() / 1024, cut.font.len() / 1024);
    Ok((line, warnings))
}

/// `rdilc --subset-font <font> <out> <list> [--ligatures]`: `<list>` names the sources, one a
/// line (dilc's command, for scripts).
pub fn main(args: &[String]) -> i32 {
    let [font, out, list, rest @ ..] = args else {
        eprintln!("usage: rdilc --subset-font <font> <out> <sources list> [--ligatures]");
        return 2;
    };
    let ligatures = rest.iter().any(|a| a == "--ligatures");
    let Ok(text) = std::fs::read_to_string(list) else {
        eprintln!("rdilc: --subset-font: cannot read {list}");
        return 1;
    };
    let sources: Vec<std::path::PathBuf> = text.lines().map(str::trim_end).filter(|l| !l.is_empty()).map(std::path::PathBuf::from).collect();
    match cut_to_file(std::path::Path::new(font), std::path::Path::new(out), &sources, ligatures) {
        Ok((line, warnings)) => {
            for w in warnings {
                eprintln!("{w}");
            }
            println!("rdilc: {line}");
            0
        }
        Err(e) => {
            eprintln!("rdilc: --subset-font: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn characters_written_every_way() {
        let mut s = BTreeSet::new();
        let unknown = glyphs_written("a \"\\uf007\" \"\\u{1F600}\" &#xf001; &#65; ç \\ud83d\\ude00\nString.fromCharCode(0xf002, 61443) fromCharCode(x)", &mut s);
        for cp in [0xf007, 0x1F600, 0xf001, 65, 0xE7, 0x1F600, 0xf002, 61443] {
            assert!(s.contains(&cp), "{cp:x}");
        }
        assert_eq!(unknown, vec!["line 2".to_string()]);
    }

    #[test]
    fn a_cmap_reads_back() {
        let map = vec![(0x41, 3), (0x42, 4), (0x44, 9), (0x1F600, 12)];
        let c = write_cmap(&map);
        let (sub, f) = find_cmap(Bytes(&c)).unwrap();
        assert_eq!(f, 12);
        for &(cp, g) in &map {
            assert_eq!(glyph_of(sub, f, cp), g);
        }
        assert_eq!(glyph_of(sub, f, 0x43), 0);
    }
}
