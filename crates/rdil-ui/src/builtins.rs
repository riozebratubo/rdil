//! DIL's builtin library (dil_builtins.cpp): what a .dil's `"abc".slice(1)`, `Dil.rgba()`,
//! `n.toFixed(2)` and the like call in the generated code.
//!
//! Indexes are in characters (code points), as DIL's are. A DIL string is any bytes and a
//! Rust one is UTF-8, so the two functions that can make bytes that are not text --
//! [`url_decode`] and [`base64_decode`] -- replace those with U+FFFD (D32).

use crate::values::Color;
use rdil_text::unicode;

// ---- helpers ----

/// The byte offset of code point `n`, or the string's size when it is past the end.
/// Negative n is treated as 0.
fn offset_of(s: &str, n: i32) -> usize {
    if n <= 0 {
        return 0;
    }
    // Eight bytes of ASCII are eight code points: a word at a time while the text is plain
    // and the one asked for is that far off. charAt(i) and its kin walk from the start
    // each call, so a handler going through a long string by index pays this walk once a
    // character (review 2026-12-11 A13).
    let (b, n) = (s.as_bytes(), n as usize);
    let mut i = 0;
    while i + 8 <= b.len() && n - i >= 8 {
        let w = u64::from_ne_bytes([b[i], b[i + 1], b[i + 2], b[i + 3], b[i + 4], b[i + 5], b[i + 6], b[i + 7]]);
        if w & 0x8080_8080_8080_8080 != 0 {
            break;
        }
        i += 8;
    }
    // (so far a byte a code point: `i` of each)
    s[i..].char_indices().nth(n - i).map_or(s.len(), |(k, _)| i + k)
}

/// A slice index: negative counts back from the end, and the result is clamped to
/// 0..length.
fn clamp_index(mut i: i32, length: i32) -> i32 {
    if i < 0 {
        i += length;
    }
    if i < 0 {
        return 0;
    }
    if i > length { length } else { i }
}

/// JavaScript's white space and line terminators.
fn space(c: char) -> bool {
    let c = c as u32;
    if c < 0x80 {
        return c == 0x20 || (0x09..=0x0D).contains(&c);
    }
    c == 0xA0 || c == 0x1680 || (0x2000..=0x200A).contains(&c) || c == 0x2028 || c == 0x2029 || c == 0x202F || c == 0x205F || c == 0x3000 || c == 0xFEFF
}

/// The byte offset past leading white space.
fn skip_space(s: &str) -> usize {
    s.char_indices().find(|&(_, c)| !space(c)).map_or(s.len(), |(i, _)| i)
}

/// The byte offset where trailing white space starts, looking from `from` on.
fn trailing_space(s: &str, from: usize) -> usize {
    let mut end = from;
    for (i, c) in s[from..].char_indices() {
        if !space(c) {
            end = from + i + c.len_utf8();
        }
    }
    end
}

/// A byte offset as a code-point index.
fn cp_index_of(s: &str, byte: usize) -> i32 {
    s.as_bytes().iter().take(byte).filter(|&&b| b & 0xC0 != 0x80).count() as i32
}

fn hex_digit(c: u8) -> i32 {
    match c {
        b'0'..=b'9' => (c - b'0') as i32,
        b'a'..=b'f' => (c - b'a') as i32 + 10,
        b'A'..=b'F' => (c - b'A') as i32 + 10,
        _ => -1,
    }
}

fn clamp01(v: f32) -> f32 {
    // NaN to 0
    if !(v > 0.0) {
        0.0
    } else if v > 1.0 {
        1.0
    } else {
        v
    }
}

fn byte_of(v: f32) -> u8 {
    // +0.5 rounds to nearest; the input is already clamped to 0..1
    (clamp01(v) * 255.0 + 0.5) as u8
}

/// One channel of a hue rotation, the usual HSL formula.
fn hue_channel(p: f32, q: f32, mut t: f32) -> f32 {
    if t < 0.0 {
        t += 1.0;
    }
    if t > 1.0 {
        t -= 1.0;
    }
    if t < 1.0 / 6.0 {
        return p + (q - p) * 6.0 * t;
    }
    if t < 0.5 {
        return q;
    }
    if t < 2.0 / 3.0 {
        return p + (q - p) * (2.0 / 3.0 - t) * 6.0;
    }
    p
}

/// Where `what` is in `s` at or after byte `from`, as C++'s `find`.
fn find_from(s: &str, what: &str, from: usize) -> Option<usize> {
    if from > s.len() {
        return None;
    }
    let (h, n) = (s.as_bytes(), what.as_bytes());
    if n.is_empty() {
        return Some(from);
    }
    if n.len() > h.len() {
        return None;
    }
    (from..=h.len() - n.len()).find(|&p| h[p..].starts_with(n))
}

/// The last place `what` starts in `s` at or before byte `limit`, as C++'s `rfind`.
fn rfind_to(s: &str, what: &str, limit: usize) -> Option<usize> {
    let (h, n) = (s.as_bytes(), what.as_bytes());
    if n.len() > h.len() {
        return None;
    }
    let last = limit.min(h.len() - n.len());
    (0..=last).rev().find(|&p| h[p..].starts_with(n))
}

// ---- strings ----

pub fn str_length(s: &str) -> i32 {
    s.chars().count() as i32
}

/// `model: 24` on a list-of-strings model: the number model.
pub fn count_strings(n: i32) -> Vec<String> {
    (0..n.max(0)).map(|i| i.to_string()).collect()
}

pub fn str_slice(s: &str, from: i32) -> String {
    str_slice_to(s, from, str_length(s))
}

pub fn str_slice_to(s: &str, from: i32, to: i32) -> String {
    let length = str_length(s);
    let (a, b) = (clamp_index(from, length), clamp_index(to, length));
    if a >= b {
        return String::new();
    }
    s[offset_of(s, a)..offset_of(s, b)].to_string()
}

pub fn str_character_count(s: &str) -> i32 {
    unicode::grapheme_count(s) as i32
}

/// The whole of Unicode's full case mapping: "Straße" is "STRASSE", and a capital sigma
/// ending a word lower-cases to the final form.
pub fn str_upper(s: &str) -> String {
    unicode::upper(s)
}

pub fn str_lower(s: &str) -> String {
    unicode::lower(s)
}

pub fn str_trim(s: &str) -> String {
    let a = skip_space(s);
    s[a..trailing_space(s, a)].to_string()
}

pub fn str_trim_start(s: &str) -> String {
    s[skip_space(s)..].to_string()
}

pub fn str_trim_end(s: &str) -> String {
    s[..trailing_space(s, 0)].to_string()
}

pub fn str_starts_with(s: &str, what: &str) -> bool {
    s.as_bytes().starts_with(what.as_bytes())
}

pub fn str_ends_with(s: &str, what: &str) -> bool {
    s.as_bytes().ends_with(what.as_bytes())
}

pub fn str_includes(s: &str, what: &str) -> bool {
    find_from(s, what, 0).is_some()
}

pub fn str_substring(s: &str, from: i32) -> String {
    str_substring_to(s, from, 0x7FFF_FFFF)
}

pub fn str_substring_to(s: &str, from: i32, to: i32) -> String {
    let (mut from, mut to) = (from.max(0), to.max(0));
    if from > to {
        std::mem::swap(&mut from, &mut to);
    }
    s[offset_of(s, from)..offset_of(s, to)].to_string()
}

pub fn str_char_at(s: &str, i: i32) -> String {
    if i < 0 {
        return String::new();
    }
    s[offset_of(s, i)..offset_of(s, i.saturating_add(1))].to_string()
}

pub fn str_at(s: &str, i: i32) -> String {
    str_char_at(s, if i < 0 { i + str_length(s) } else { i })
}

pub fn str_code_point_at(s: &str, i: i32) -> i32 {
    if i < 0 {
        return -1;
    }
    s.chars().nth(i as usize).map_or(-1, |c| c as i32)
}

pub fn str_from_code_points(cps: &[i32]) -> String {
    cps.iter().map(|&c| u32::try_from(c).ok().and_then(char::from_u32).unwrap_or('\u{FFFD}')).collect()
}

pub fn str_index_of(s: &str, what: &str, from: i32) -> i32 {
    let start = offset_of(s, from.max(0));
    find_from(s, what, start).map_or(-1, |at| cp_index_of(s, at))
}

/// `from`: 0x7FFFFFFF for "from the end".
pub fn str_last_index_of(s: &str, what: &str, from: i32) -> i32 {
    let limit = offset_of(s, from.max(0));
    rfind_to(s, what, limit).map_or(-1, |at| cp_index_of(s, at))
}

/// `limit`: -1 for no limit.
pub fn str_split(s: &str, sep: &str, limit: i32) -> Vec<String> {
    let mut out = Vec::new();
    if limit == 0 {
        return out;
    }
    let most = if limit < 0 { usize::MAX } else { limit as usize };
    if sep.is_empty() {
        for c in s.chars() {
            if out.len() >= most {
                break;
            }
            out.push(c.to_string());
        }
        return out;
    }
    let mut a = 0usize;
    while out.len() < most {
        match find_from(s, sep, a) {
            None => {
                out.push(s[a..].to_string());
                break;
            }
            Some(at) => {
                out.push(s[a..at].to_string());
                a = at + sep.len();
            }
        }
    }
    out
}

pub fn str_join(parts: &[String], sep: &str) -> String {
    parts.join(sep)
}

/// `$$`, `$&`, `` $` `` and `$'` in a replacement, for a match at [at, at + len) of s.
fn substitute(out: &mut String, with: &str, s: &str, at: usize, len: usize) {
    let mut it = with.chars().peekable();
    while let Some(c) = it.next() {
        if c == '$' {
            let done = match it.peek() {
                Some('$') => {
                    out.push('$');
                    true
                }
                Some('&') => {
                    out.push_str(&s[at..at + len]);
                    true
                }
                Some('`') => {
                    out.push_str(&s[..at]);
                    true
                }
                Some('\'') => {
                    out.push_str(&s[at + len..]);
                    true
                }
                _ => false,
            };
            if done {
                it.next();
                continue;
            }
        }
        out.push(c);
    }
}

fn padding(s: &str, length: i32, fill: &str) -> String {
    let have = str_length(s);
    if length <= have || fill.is_empty() {
        return String::new();
    }
    let mut need = length - have;
    let fl = str_length(fill);
    if fl <= 0 {
        return String::new();
    }
    // No more padding than repeat() makes, 16 MB of it: s.padStart(2147483647) grew a 2 GB
    // string (JavaScript throws a RangeError there).
    let cap = 16usize << 20;
    if need as usize / fl as usize > cap / fill.len() {
        need = (cap / fill.len()) as i32 * fl;
    }
    let mut out = String::new();
    let mut k = 0;
    while k + fl <= need {
        out.push_str(fill);
        k += fl;
    }
    out.push_str(&str_slice_to(fill, 0, need % fl));
    out
}

/// The whole string as a number, white space around it aside; None when it is not one. The
/// point is `decimal` (the active language's) or '.', which every language reads too.
fn parse_float(s: &str, decimal: char) -> Option<f64> {
    let a = skip_space(s);
    let b = trailing_space(s, a);
    if a >= b {
        return None;
    }
    // ASCII from here on, rewritten with a '.'
    let h = &s.as_bytes()[a..b];
    let mut t = String::new();
    let mut i = 0usize;
    if h[i] == b'+' || h[i] == b'-' {
        t.push(h[i] as char);
        i += 1;
    }
    let (mut digits, mut point) = (0, false);
    while i < h.len() {
        let c = h[i];
        if c.is_ascii_digit() {
            t.push(c as char);
            digits += 1;
        } else if (c as char == decimal || c == b'.') && !point {
            t.push('.');
            point = true;
        } else {
            break;
        }
        i += 1;
    }
    if digits == 0 {
        return None;
    }
    if i < h.len() && (h[i] == b'e' || h[i] == b'E') {
        t.push('e');
        i += 1;
        if i < h.len() && (h[i] == b'+' || h[i] == b'-') {
            t.push(h[i] as char);
            i += 1;
        }
        let mut exp_digits = 0;
        while i < h.len() && h[i].is_ascii_digit() {
            t.push(h[i] as char);
            i += 1;
            exp_digits += 1;
        }
        if exp_digits == 0 {
            return None;
        }
    }
    if i != h.len() {
        return None;
    }
    Some(strtod(&t))
}

/// C's strtod of a number already checked to be one: `+1.`, `.5`, `1e400` (an infinity).
fn strtod(t: &str) -> f64 {
    rdil_sys::parse_f64(t).unwrap_or(0.0)
}

fn parse_int(s: &str) -> Option<i32> {
    let a = skip_space(s);
    let b = trailing_space(s, a);
    let h = &s.as_bytes()[a..b.max(a)];
    let mut i = 0usize;
    let mut neg = false;
    if i < h.len() && (h[i] == b'+' || h[i] == b'-') {
        neg = h[i] == b'-';
        i += 1;
    }
    if i >= h.len() {
        return None;
    }
    let mut v: i64 = 0;
    while i < h.len() {
        if !h[i].is_ascii_digit() {
            return None;
        }
        v = v * 10 + (h[i] - b'0') as i64;
        if v > 2_147_483_648 {
            return None;
        }
        i += 1;
    }
    if neg {
        v = -v;
    }
    if v > 2_147_483_647 {
        return None;
    }
    Some(v as i32)
}

pub fn str_replace(s: &str, what: &str, with: &str) -> String {
    let Some(at) = find_from(s, what, 0) else { return s.to_string() };
    let mut out = s[..at].to_string();
    substitute(&mut out, with, s, at, what.len());
    out.push_str(&s[at + what.len()..]);
    out
}

pub fn str_replace_all(s: &str, what: &str, with: &str) -> String {
    let mut out = String::new();
    if what.is_empty() {
        // before every code point and at the end, as JavaScript does
        let mut i = 0usize;
        loop {
            substitute(&mut out, with, s, i, 0);
            let Some(c) = s[i..].chars().next() else { break };
            out.push(c);
            i += c.len_utf8();
        }
        return out;
    }
    let mut a = 0usize;
    while let Some(at) = find_from(s, what, a) {
        out.push_str(&s[a..at]);
        substitute(&mut out, with, s, at, what.len());
        a = at + what.len();
    }
    out.push_str(&s[a..]);
    out
}

pub fn str_pad_start(s: &str, length: i32, fill: &str) -> String {
    padding(s, length, fill) + s
}

pub fn str_pad_end(s: &str, length: i32, fill: &str) -> String {
    s.to_string() + &padding(s, length, fill)
}

pub fn str_repeat(s: &str, n: i32) -> String {
    if n <= 0 || s.is_empty() {
        return String::new();
    }
    let cap = 16usize << 20;
    let n = (n as usize).min(cap / s.len());
    s.repeat(n)
}

/// A colour from text, where a string was given for one: what `color_from_string` reads
/// in the alpha-first order, and transparent black for anything else (dil_builtins.cpp).
pub fn color_from_text(s: &str) -> crate::Color {
    crate::canvas::color_from_string(s, crate::canvas::HexOrder::ArgbFirst).unwrap_or(crate::Color::rgba(0, 0, 0, 0))
}

/// JavaScript's truth of a number: NaN and zero are false.
pub fn truthy(x: f64) -> bool {
    x != 0.0 && !x.is_nan()
}

pub fn str_to_float(s: &str, decimal: char) -> f64 {
    parse_float(s, decimal).unwrap_or(0.0)
}

pub fn str_is_float(s: &str, decimal: char) -> bool {
    parse_float(s, decimal).is_some()
}

/// A string as a number where one was wanted: NaN for what is not one, 0 for nothing but
/// white space.
pub fn str_to_number(s: &str, decimal: char) -> f64 {
    if let Some(v) = parse_float(s, decimal) {
        return v;
    }
    if s.bytes().any(|ch| !matches!(ch, b' ' | b'\t' | b'\n' | b'\r' | 0x0C | 0x0B)) { f64::NAN } else { 0.0 }
}

pub fn str_to_int(s: &str) -> i32 {
    parse_int(s).unwrap_or(0)
}

pub fn str_is_int(s: &str) -> bool {
    parse_int(s).is_some()
}

/// JavaScript's parseInt: the digits it starts with, in `radix` (0: 10, or 16 after 0x).
pub fn js_parse_int(s: &str, radix: i32) -> i32 {
    let h = s.as_bytes();
    let mut i = skip_space(s);
    let mut neg = false;
    if i < h.len() && (h[i] == b'+' || h[i] == b'-') {
        neg = h[i] == b'-';
        i += 1;
    }
    if radix != 0 && !(2..=36).contains(&radix) {
        return 0;
    }
    let hex_ok = radix == 0 || radix == 16;
    let mut radix = if radix == 0 { 10 } else { radix };
    if hex_ok && i + 1 < h.len() && h[i] == b'0' && (h[i + 1] == b'x' || h[i + 1] == b'X') {
        i += 2;
        radix = 16;
    }
    let mut v: i64 = 0;
    let mut any = false;
    while i < h.len() {
        let c = h[i];
        let d = match c {
            b'0'..=b'9' => (c - b'0') as i32,
            b'a'..=b'z' => (c - b'a') as i32 + 10,
            b'A'..=b'Z' => (c - b'A') as i32 + 10,
            _ => 99,
        };
        if d >= radix {
            break;
        }
        any = true;
        if v <= 2_147_483_648 {
            // past an int's reach it only saturates
            v = v * radix as i64 + d as i64;
        }
        i += 1;
    }
    if !any {
        return 0;
    }
    if neg {
        v = -v;
    }
    v.clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

/// JavaScript's parseFloat: the number it starts with, NaN when it starts with none.
pub fn js_parse_float(s: &str) -> f64 {
    let h = s.as_bytes();
    let mut i = skip_space(s);
    let mut t = String::new(); // the number's own text
    if i < h.len() && (h[i] == b'+' || h[i] == b'-') {
        t.push(h[i] as char);
        i += 1;
    }
    if h[i.min(h.len())..].starts_with(b"Infinity") {
        return if t == "-" { f64::NEG_INFINITY } else { f64::INFINITY };
    }
    let mut digits = 0;
    while i < h.len() && h[i].is_ascii_digit() {
        t.push(h[i] as char);
        i += 1;
        digits += 1;
    }
    if i < h.len() && h[i] == b'.' {
        t.push('.');
        i += 1;
        while i < h.len() && h[i].is_ascii_digit() {
            t.push(h[i] as char);
            i += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return f64::NAN;
    }
    // An exponent only when a digit follows it: "1e" is 1, "1e5x" is 100000.
    if i + 1 < h.len() && (h[i] == b'e' || h[i] == b'E') {
        let mut j = i + 1;
        if j < h.len() && (h[j] == b'+' || h[j] == b'-') {
            j += 1;
        }
        if j < h.len() && h[j].is_ascii_digit() {
            t.push_str(&s[i..j]);
            while j < h.len() && h[j].is_ascii_digit() {
                t.push(h[j] as char);
                j += 1;
            }
        }
    }
    strtod(&t)
}

/// JavaScript's Number(): the whole string as a number, in any of its spellings.
pub fn js_number(s: &str) -> f64 {
    let t = s.trim_matches(space);
    let h = t.as_bytes();
    if h.is_empty() {
        return 0.0;
    }
    // 0x1f, 0b101, 0o17: no sign, digits of that base only
    if h.len() > 2 && h[0] == b'0' && b"xXbBoO".contains(&h[1]) {
        let base = match h[1] {
            b'x' | b'X' => 16,
            b'b' | b'B' => 2,
            _ => 8,
        };
        let mut v = 0.0f64;
        for &c in &h[2..] {
            let d = hex_digit(c);
            if d < 0 || d >= base {
                return f64::NAN;
            }
            v = v * base as f64 + d as f64;
        }
        return v;
    }
    let mut i = 0usize;
    if h[0] == b'+' || h[0] == b'-' {
        i += 1;
    }
    if &h[i..] == b"Infinity" {
        return if h[0] == b'-' { f64::NEG_INFINITY } else { f64::INFINITY };
    }
    // Digits with at most one point, at least one digit, then an exponent with digits of
    // its own.
    let mut digits = 0;
    while i < h.len() && h[i].is_ascii_digit() {
        i += 1;
        digits += 1;
    }
    if i < h.len() && h[i] == b'.' {
        i += 1;
        while i < h.len() && h[i].is_ascii_digit() {
            i += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return f64::NAN;
    }
    if i < h.len() && (h[i] == b'e' || h[i] == b'E') {
        i += 1;
        if i < h.len() && (h[i] == b'+' || h[i] == b'-') {
            i += 1;
        }
        let mut exp = 0;
        while i < h.len() && h[i].is_ascii_digit() {
            i += 1;
            exp += 1;
        }
        if exp == 0 {
            return f64::NAN;
        }
    }
    if i != h.len() {
        return f64::NAN;
    }
    strtod(t)
}

pub fn int_to_string(v: i32, radix: i32) -> String {
    let radix = if (2..=36).contains(&radix) { radix as u64 } else { 10 };
    let mut u = (v as i64).unsigned_abs();
    let mut buf = Vec::new();
    loop {
        let d = (u % radix) as u8;
        buf.push(if d < 10 { b'0' + d } else { b'a' + d - 10 });
        u /= radix;
        if u == 0 {
            break;
        }
    }
    let mut out = String::new();
    if v < 0 {
        out.push('-');
    }
    out.extend(buf.iter().rev().map(|&b| b as char));
    out
}

pub fn str_equals_ignore_case(a: &str, b: &str) -> bool {
    str_compare_ignore_case(a, b) == 0
}

pub fn str_compare_ignore_case(a: &str, b: &str) -> i32 {
    let (mut x, mut y) = (a.chars(), b.chars());
    loop {
        match (x.next(), y.next()) {
            (Some(p), Some(q)) => {
                let (p, q) = (unicode::fold_char(p) as u32, unicode::fold_char(q) as u32);
                if p != q {
                    return if p < q { -1 } else { 1 };
                }
            }
            (Some(_), None) => return 1,
            (None, Some(_)) => return -1,
            (None, None) => return 0,
        }
    }
}

/// encodeURIComponent.
pub fn url_encode(s: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(s.len());
    for &c in s.as_bytes() {
        if c.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&c) {
            out.push(c as char);
        } else {
            out.push('%');
            out.push(HEX[(c >> 4) as usize] as char);
            out.push(HEX[(c & 15) as usize] as char);
        }
    }
    out
}

/// decodeURIComponent. Bytes that are not UTF-8 come out as U+FFFD (D32).
pub fn url_decode(s: &str) -> String {
    let h = s.as_bytes();
    let mut out = Vec::with_capacity(h.len());
    let mut i = 0usize;
    while i < h.len() {
        if h[i] == b'%' && i + 2 < h.len() && hex_digit(h[i + 1]) >= 0 && hex_digit(h[i + 2]) >= 0 {
            out.push((hex_digit(h[i + 1]) * 16 + hex_digit(h[i + 2])) as u8);
            i += 3;
        } else {
            out.push(h[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// btoa, of the string's UTF-8.
pub fn base64_encode(s: &str) -> String {
    const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let h = s.as_bytes();
    let mut out = String::with_capacity(h.len().div_ceil(3) * 4);
    let mut i = 0usize;
    while i + 2 < h.len() {
        let v = (h[i] as u32) << 16 | (h[i + 1] as u32) << 8 | h[i + 2] as u32;
        for sh in [18, 12, 6, 0] {
            out.push(B64[((v >> sh) & 63) as usize] as char);
        }
        i += 3;
    }
    if i < h.len() {
        let mut v = (h[i] as u32) << 16;
        if i + 1 < h.len() {
            v |= (h[i + 1] as u32) << 8;
        }
        out.push(B64[(v >> 18) as usize] as char);
        out.push(B64[((v >> 12) & 63) as usize] as char);
        out.push(if i + 1 < h.len() { B64[((v >> 6) & 63) as usize] as char } else { '=' });
        out.push('=');
    }
    out
}

/// atob: the empty string for what is not base64. Bytes that are not UTF-8 come out as
/// U+FFFD (D32).
pub fn base64_decode(s: &str) -> String {
    let value = |c: u8| -> i32 {
        match c {
            b'A'..=b'Z' => (c - b'A') as i32,
            b'a'..=b'z' => (c - b'a') as i32 + 26,
            b'0'..=b'9' => (c - b'0') as i32 + 52,
            b'+' => 62,
            b'/' => 63,
            _ => -1,
        }
    };
    let mut out = Vec::new();
    let (mut acc, mut bits, mut pads, mut used) = (0u32, 0i32, 0usize, 0usize);
    for &c in s.as_bytes() {
        if matches!(c, b' ' | b'\n' | b'\r' | b'\t') {
            continue;
        }
        if c == b'=' {
            pads += 1;
            continue;
        }
        let v = value(c);
        if v < 0 || pads != 0 {
            return String::new();
        }
        acc = (acc << 6) | v as u32;
        bits += 6;
        used += 1;
        if bits >= 8 {
            bits -= 8;
            out.push(((acc >> bits) & 0xFF) as u8);
        }
    }
    if used % 4 == 1 || pads > 2 || (pads != 0 && (used + pads) % 4 != 0) {
        return String::new();
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The placeholder at s[i] (a '%'), as arg() reads one: an optional 'L',
/// then one or two digits. (its number, how many bytes it takes, whether it had the 'L')
fn arg_escape(s: &[u8], i: usize) -> Option<(i32, usize, bool)> {
    let mut j = i + 1;
    let localized = j < s.len() && s[j] == b'L';
    if localized {
        j += 1;
    }
    if j >= s.len() || !s[j].is_ascii_digit() {
        return None;
    }
    let mut n = (s[j] - b'0') as i32;
    j += 1;
    if j < s.len() && s[j].is_ascii_digit() {
        n = n * 10 + (s[j] - b'0') as i32;
        j += 1;
    }
    Some((n, j - i, localized))
}

pub fn str_arg(s: &str, v: &str) -> String {
    str_arg_localized(s, v, v)
}

/// The lowest-numbered placeholder, so repeated .arg() calls fill %1, then %2, whatever
/// order they appear in the string. A placeholder has one or two digits and may
/// be %L1, which takes the number written the language's way.
pub fn str_arg_localized(s: &str, v: &str, localized: &str) -> String {
    let h = s.as_bytes();
    let lowest = (0..h.len()).filter(|&i| h[i] == b'%').filter_map(|i| arg_escape(h, i)).map(|e| e.0).min();
    let Some(lowest) = lowest else { return s.to_string() };
    let mut out = String::with_capacity(s.len() + v.len());
    let mut i = 0usize;
    let mut from = 0usize;
    while i < h.len() {
        match if h[i] == b'%' { arg_escape(h, i) } else { None } {
            Some((n, len, loc)) if n == lowest => {
                out.push_str(&s[from..i]);
                out.push_str(if loc { localized } else { v });
                i += len;
                from = i;
            }
            _ => i += 1,
        }
    }
    out.push_str(&s[from..]);
    out
}

pub fn str_arg_int(s: &str, v: i32) -> String {
    str_arg_localized(s, &v.to_string(), &rdil_text::i18n::format_number(v as f64, 0))
}

/// `.arg()` of a number, as arg() of a real writes it.
pub fn str_arg_num(s: &str, v: f64) -> String {
    if (-2147483648.0..=2147483647.0).contains(&v) && v == (v as i32) as f64 {
        return str_arg_int(s, v as i32);
    }
    let plain = format_g6(v);
    let mut localized = plain.clone();
    if plain.bytes().all(|b| b"-0123456789.".contains(&b)) {
        let decimals = plain.find('.').map_or(0, |dot| (plain.len() - dot - 1) as i32);
        localized = rdil_text::i18n::format_number(v, decimals);
    }
    str_arg_localized(s, &plain, &localized)
}

/// printf's `%g` of `v`, which was already nudged off a tie.
fn printf_g6(v: f64) -> String {
    // six significant digits; the exponent decides the style
    let e = format!("{v:.5e}");
    let (mant, exp) = e.split_once('e').unwrap_or((&e, "0"));
    let x: i32 = exp.parse().unwrap_or(0);
    let strip = |t: &str| -> String {
        if t.contains('.') { t.trim_end_matches('0').trim_end_matches('.').to_string() } else { t.to_string() }
    };
    if !(-4..6).contains(&x) {
        return format!("{}e{}{:02}", strip(mant), if x < 0 { '-' } else { '+' }, x.abs());
    }
    strip(&format!("{v:.*}", (5 - x).max(0) as usize))
}

/// arg()'s default for a real: printf's %g with six
/// significant digits ("0.3", "1234.57", "1.23457e+08"), a half taken up rather than to the
/// even digit, NaN and the infinities spelled out, and no "-0".
pub fn format_g6(v: f64) -> String {
    if v.is_nan() {
        return "nan".to_string();
    }
    if v.is_infinite() {
        return if v < 0.0 { "-inf" } else { "inf" }.to_string();
    }
    if v == 0.0 {
        return "0".to_string();
    }
    // Exactly halfway at six digits: the seventh is a 5 and nothing follows it. 17 digits
    // find the candidates cheaply; the full expansion says whether it really ends there.
    let e17 = format!("{:.16e}", v.abs());
    let m = e17.as_bytes(); // d.dddddddddddddddde..
    let mut tie = m.get(7) == Some(&b'5') && m[8..=17].iter().all(|&b| b == b'0');
    let mut v = v;
    if tie {
        let all = format!("{:.780e}", v.abs());
        let digits = all.split_once('e').map_or(all.as_str(), |x| x.0);
        tie = digits.as_bytes()[8..].iter().all(|&b| b == b'0');
        if tie {
            // the next number away from zero
            v = f64::from_bits(v.to_bits() + 1);
        }
    }
    printf_g6(v)
}

/// JavaScript's toFixed: 0 to 100 digits, a tie taken up (2.5 is "3"), NaN, the infinities
/// and anything from 1e21 up written as the number itself is.
pub fn to_fixed(v: f64, digits: i32) -> String {
    let digits = digits.clamp(0, 100) as usize;
    if v.is_nan() || v >= 1e21 || v <= -1e21 {
        let mut s = String::new();
        crate::generated::append(&mut s, &v);
        return s;
    }
    // The value's exact decimal digits, as far as 160 after the point, rounded here.
    let mut s: Vec<u8> = format!("{:.160}", v.abs()).into_bytes();
    let dot = s.iter().position(|&b| b == b'.').unwrap_or(s.len());
    let mut up = s.get(dot + 1 + digits).is_some_and(|&b| b >= b'5');
    s.truncate(if digits > 0 { dot + 1 + digits } else { dot });
    for b in s.iter_mut().rev() {
        if !up {
            break;
        }
        if *b == b'.' {
            continue;
        }
        if *b != b'9' {
            *b += 1;
            up = false;
        } else {
            *b = b'0';
        }
    }
    if up {
        s.insert(0, b'1');
    }
    let s = String::from_utf8(s).unwrap_or_default();
    if v < 0.0 { format!("-{s}") } else { s }
}

/// The active language's decimal point, which toFloat() and isFloat() read beside '.'.
pub fn decimal_separator() -> char {
    rdil_text::i18n::decimal_separator()
}

/// A number written the active language's way, with `decimals` after the point.
pub fn format_number(value: f64, decimals: i32) -> String {
    rdil_text::i18n::format_number(value, decimals)
}

/// toLocaleString(locale, format, precision).
pub fn format_number_as(value: f64, locale: &str, format: &str, precision: i32) -> String {
    rdil_text::i18n::format_number_as(value, locale, format, precision)
}

// ---- numbers ----

pub fn sign_i(v: i32) -> i32 {
    (v > 0) as i32 - (v < 0) as i32
}

/// NaN and -0 stay.
pub fn sign_f(v: f64) -> f64 {
    if v > 0.0 {
        1.0
    } else if v < 0.0 {
        -1.0
    } else {
        v
    }
}

/// Math.random(): xorshift, seeded from the clock the first time.
pub fn random01() -> f64 {
    thread_local! {
        static S: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    }
    S.with(|st| {
        let mut s = st.get();
        if s == 0 {
            let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_secs());
            s = t.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (st as *const _ as usize as u64) ^ 1;
        }
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        st.set(s);
        (s >> 11) as f64 * (1.0 / 9_007_199_254_740_992.0)
    })
}

// ---- colours ----

pub fn rgba(r: f32, g: f32, b: f32, a: f32) -> Color {
    Color::rgba(byte_of(r), byte_of(g), byte_of(b), byte_of(a))
}

pub fn hsla(h: f32, s: f32, l: f32, a: f32) -> Color {
    // wrapped into 0..1 by floor
    let mut h = h - h.floor();
    if !(0.0..1.0).contains(&h) {
        h = 0.0;
    }
    let (s, l) = (clamp01(s), clamp01(l));
    if s <= 0.0 {
        return Color::rgba(byte_of(l), byte_of(l), byte_of(l), byte_of(a));
    }
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    Color::rgba(byte_of(hue_channel(p, q, h + 1.0 / 3.0)), byte_of(hue_channel(p, q, h)), byte_of(hue_channel(p, q, h - 1.0 / 3.0)), byte_of(a))
}

pub fn hsva(h: f32, s: f32, v: f32, a: f32) -> Color {
    let (s, v) = (s.clamp(0.0, 1.0), v.clamp(0.0, 1.0));
    let l = v * (1.0 - s * 0.5);
    let m = if l < 1.0 - l { l } else { 1.0 - l };
    let sl = if m > 0.0 { (v - l) / m } else { 0.0 };
    hsla(h, sl, l, a)
}

// lighter() and darker() work on the colour's HSV value: times the factor, or divided by
// it. What that would push the value past full comes off the saturation instead, so a
// bright colour made lighter turns paler, where scaling R, G and B would clip the
// strongest channel and shift the hue.

fn with_value_scaled(c: Color, scale: f32) -> Color {
    let (r, g, b) = ((c.v & 0xFF) as i32, ((c.v >> 8) & 0xFF) as i32, ((c.v >> 16) & 0xFF) as i32);
    let (top, low) = (r.max(g).max(b), r.min(g).min(b));
    if top == 0 {
        return c;
    }
    let mut v = top as f32 / 255.0 * scale;
    let mut s = (top - low) as f32 / top as f32;
    if v > 1.0 {
        s = (s - (v - 1.0)).max(0.0);
        v = 1.0;
    }
    let channel = |x: i32| {
        // how far below the value this channel is, as a share of the chroma
        let below = if top > low { (top - x) as f32 / (top - low) as f32 } else { 0.0 };
        (v * (1.0 - s * below) * 255.0 + 0.5) as u8
    };
    Color::rgba(channel(r), channel(g), channel(b), (c.v >> 24) as u8)
}

/// A factor of 0 or less leaves the colour as it is.
pub fn darker(c: Color, factor: f32) -> Color {
    if factor > 0.0 { with_value_scaled(c, 1.0 / factor) } else { c }
}

pub fn lighter(c: Color, factor: f32) -> Color {
    if factor > 0.0 { with_value_scaled(c, factor) } else { c }
}

/// `over` composed onto `base`, as tint(): the alpha too, so a translucent tint over
/// a transparent base is as opaque as the tint.
pub fn tint(base: Color, over: Color) -> Color {
    let a = ((over.v >> 24) & 0xFF) as f32 / 255.0;
    if a >= 1.0 {
        return over;
    }
    let mix = |shift: u32| {
        let o = ((over.v >> shift) & 0xFF) as f32 / 255.0;
        let b = ((base.v >> shift) & 0xFF) as f32 / 255.0;
        byte_of(o * a + b * (1.0 - a))
    };
    let base_a = ((base.v >> 24) & 0xFF) as f32 / 255.0;
    Color::rgba(mix(0), mix(8), mix(16), byte_of(a + base_a * (1.0 - a)))
}

// ---- OKLCH and contrast: Dil.oklch(), Dil.oklchL/C/H(), Dil.luminance(), Dil.contrasting() ----
//
// In f64 throughout, as DIL's are in doubles, so the two agree to the byte. The matrices
// are Bjorn Ottosson's OKLab (2021 revision).

fn srgb_decode(v: f64) -> f64 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn srgb_encode(v: f64) -> f64 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.0031308 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

fn linear_of(c: Color) -> [f64; 3] {
    [srgb_decode((c.v & 0xFF) as f64 / 255.0), srgb_decode(((c.v >> 8) & 0xFF) as f64 / 255.0), srgb_decode(((c.v >> 16) & 0xFF) as f64 / 255.0)]
}

fn color_of(v: [f64; 3], a: u8) -> Color {
    let byte = |x: f64| (srgb_encode(x) * 255.0 + 0.5) as u8;
    Color::rgba(byte(v[0]), byte(v[1]), byte(v[2]), a)
}

fn oklab_to_linear(lightness: f64, a: f64, b: f64) -> [f64; 3] {
    let l_ = lightness + 0.3963377774 * a + 0.2158037573 * b;
    let m_ = lightness - 0.1055613458 * a - 0.0638541728 * b;
    let s_ = lightness - 0.0894841775 * a - 1.2914855480 * b;
    let (l, m, s) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
    [4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s, -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s, -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s]
}

fn oklab_of(c: Color) -> (f64, f64, f64) {
    let v = linear_of(c);
    let l_ = (0.4122214708 * v[0] + 0.5363325363 * v[1] + 0.0514459929 * v[2]).cbrt();
    let m_ = (0.2119034982 * v[0] + 0.6806995451 * v[1] + 0.1073969566 * v[2]).cbrt();
    let s_ = (0.0883024619 * v[0] + 0.2817188376 * v[1] + 0.6299787005 * v[2]).cbrt();
    (0.2104542553 * l_ + 0.7936177850 * m_ - 0.0040720468 * s_, 1.9779984951 * l_ - 2.4285922050 * m_ + 0.4505937099 * s_, 0.0259040371 * l_ + 0.7827717662 * m_ - 0.8086757660 * s_)
}

fn in_gamut(v: [f64; 3]) -> bool {
    v.iter().all(|x| (-0.0005..=1.0005).contains(x))
}

const DEGREES: f64 = 0.017453292519943295;

/// A colour from its OKLCH lightness (0..1), chroma and hue in degrees. A lightness past
/// 0..1 is held to it, and a chroma the screen cannot show at that lightness and hue is
/// pulled in until it can: the hue is kept, as a browser keeps it.
pub fn oklch(lightness: f32, chroma: f32, hue: f32, alpha: f32) -> Color {
    let l = if lightness < 0.0 { 0.0 } else if lightness > 1.0 { 1.0 } else { lightness as f64 };
    let c = if chroma > 0.0 { chroma as f64 } else { 0.0 };
    let (ca, sa) = ((hue as f64 * DEGREES).cos(), (hue as f64 * DEGREES).sin());
    let mut v = oklab_to_linear(l, c * ca, c * sa);
    if !in_gamut(v) {
        let (mut lo, mut hi) = (0.0, c);
        for _ in 0..24 {
            let mid = (lo + hi) * 0.5;
            if in_gamut(oklab_to_linear(l, mid * ca, mid * sa)) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        v = oklab_to_linear(l, lo * ca, lo * sa);
    }
    color_of(v, byte_of(alpha))
}

pub fn oklch_l(c: Color) -> f64 {
    oklab_of(c).0
}

pub fn oklch_c(c: Color) -> f64 {
    let (_, a, b) = oklab_of(c);
    (a * a + b * b).sqrt()
}

/// In degrees, 0 up to 360; a grey has no hue, and answers 0.
pub fn oklch_h(c: Color) -> f64 {
    let (_, a, b) = oklab_of(c);
    if a * a + b * b < 1e-10 {
        return 0.0;
    }
    let h = b.atan2(a) / DEGREES;
    if h < 0.0 { h + 360.0 } else { h }
}

/// WCAG's relative luminance, 0 black to 1 white.
pub fn luminance(c: Color) -> f64 {
    let v = linear_of(c);
    0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2]
}

/// A colour to write on `c` with: white over a colour darker than where black and white
/// tie (a luminance of 0.1791), black over a lighter one, and only as much of it as
/// `ratio` asks -- `c` blended towards it in linear light. Where the ratio cannot be had,
/// all of it: the most contrast that colour allows. Opaque.
pub fn contrasting(c: Color, ratio: f32) -> Color {
    let v = linear_of(c);
    let y = 0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2];
    let k = if ratio > 1.0 { ratio as f64 } else { 1.0 };
    let to = if y < 0.1791 { 1.0 } else { 0.0 };
    let t = if to > 0.0 { (k * (y + 0.05) - 0.05 - y) / (1.0 - y).max(0.0001) } else { 1.0 - ((y + 0.05) / k - 0.05) / y.max(0.0001) };
    let t = t.clamp(0.0, 1.0);
    color_of([t * to + (1.0 - t) * v[0], t * to + (1.0 - t) * v[1], t * to + (1.0 - t) * v[2]], 255)
}

// ---- the material2 style's (dil_material.cpp) ----

/// material2's palette: 19 colours (Red .. BlueGrey) of 14 shades (50 .. A700).
const MATERIAL_PALETTE: [[u32; 14]; 19] = [
    [0xFFFFEBEE, 0xFFFFCDD2, 0xFFEF9A9A, 0xFFE57373, 0xFFEF5350, 0xFFF44336, 0xFFE53935, 0xFFD32F2F, 0xFFC62828, 0xFFB71C1C, 0xFFFF8A80, 0xFFFF5252, 0xFFFF1744, 0xFFD50000],
    [0xFFFCE4EC, 0xFFF8BBD0, 0xFFF48FB1, 0xFFF06292, 0xFFEC407A, 0xFFE91E63, 0xFFD81B60, 0xFFC2185B, 0xFFAD1457, 0xFF880E4F, 0xFFFF80AB, 0xFFFF4081, 0xFFF50057, 0xFFC51162],
    [0xFFF3E5F5, 0xFFE1BEE7, 0xFFCE93D8, 0xFFBA68C8, 0xFFAB47BC, 0xFF9C27B0, 0xFF8E24AA, 0xFF7B1FA2, 0xFF6A1B9A, 0xFF4A148C, 0xFFEA80FC, 0xFFE040FB, 0xFFD500F9, 0xFFAA00FF],
    [0xFFEDE7F6, 0xFFD1C4E9, 0xFFB39DDB, 0xFF9575CD, 0xFF7E57C2, 0xFF673AB7, 0xFF5E35B1, 0xFF512DA8, 0xFF4527A0, 0xFF311B92, 0xFFB388FF, 0xFF7C4DFF, 0xFF651FFF, 0xFF6200EA],
    [0xFFE8EAF6, 0xFFC5CAE9, 0xFF9FA8DA, 0xFF7986CB, 0xFF5C6BC0, 0xFF3F51B5, 0xFF3949AB, 0xFF303F9F, 0xFF283593, 0xFF1A237E, 0xFF8C9EFF, 0xFF536DFE, 0xFF3D5AFE, 0xFF304FFE],
    [0xFFE3F2FD, 0xFFBBDEFB, 0xFF90CAF9, 0xFF64B5F6, 0xFF42A5F5, 0xFF2196F3, 0xFF1E88E5, 0xFF1976D2, 0xFF1565C0, 0xFF0D47A1, 0xFF82B1FF, 0xFF448AFF, 0xFF2979FF, 0xFF2962FF],
    [0xFFE1F5FE, 0xFFB3E5FC, 0xFF81D4FA, 0xFF4FC3F7, 0xFF29B6F6, 0xFF03A9F4, 0xFF039BE5, 0xFF0288D1, 0xFF0277BD, 0xFF01579B, 0xFF80D8FF, 0xFF40C4FF, 0xFF00B0FF, 0xFF0091EA],
    [0xFFE0F7FA, 0xFFB2EBF2, 0xFF80DEEA, 0xFF4DD0E1, 0xFF26C6DA, 0xFF00BCD4, 0xFF00ACC1, 0xFF0097A7, 0xFF00838F, 0xFF006064, 0xFF84FFFF, 0xFF18FFFF, 0xFF00E5FF, 0xFF00B8D4],
    [0xFFE0F2F1, 0xFFB2DFDB, 0xFF80CBC4, 0xFF4DB6AC, 0xFF26A69A, 0xFF009688, 0xFF00897B, 0xFF00796B, 0xFF00695C, 0xFF004D40, 0xFFA7FFEB, 0xFF64FFDA, 0xFF1DE9B6, 0xFF00BFA5],
    [0xFFE8F5E9, 0xFFC8E6C9, 0xFFA5D6A7, 0xFF81C784, 0xFF66BB6A, 0xFF4CAF50, 0xFF43A047, 0xFF388E3C, 0xFF2E7D32, 0xFF1B5E20, 0xFFB9F6CA, 0xFF69F0AE, 0xFF00E676, 0xFF00C853],
    [0xFFF1F8E9, 0xFFDCEDC8, 0xFFC5E1A5, 0xFFAED581, 0xFF9CCC65, 0xFF8BC34A, 0xFF7CB342, 0xFF689F38, 0xFF558B2F, 0xFF33691E, 0xFFCCFF90, 0xFFB2FF59, 0xFF76FF03, 0xFF64DD17],
    [0xFFF9FBE7, 0xFFF0F4C3, 0xFFE6EE9C, 0xFFDCE775, 0xFFD4E157, 0xFFCDDC39, 0xFFC0CA33, 0xFFAFB42B, 0xFF9E9D24, 0xFF827717, 0xFFF4FF81, 0xFFEEFF41, 0xFFC6FF00, 0xFFAEEA00],
    [0xFFFFFDE7, 0xFFFFF9C4, 0xFFFFF59D, 0xFFFFF176, 0xFFFFEE58, 0xFFFFEB3B, 0xFFFDD835, 0xFFFBC02D, 0xFFF9A825, 0xFFF57F17, 0xFFFFFF8D, 0xFFFFFF00, 0xFFFFEA00, 0xFFFFD600],
    [0xFFFFF8E1, 0xFFFFECB3, 0xFFFFE082, 0xFFFFD54F, 0xFFFFCA28, 0xFFFFC107, 0xFFFFB300, 0xFFFFA000, 0xFFFF8F00, 0xFFFF6F00, 0xFFFFE57F, 0xFFFFD740, 0xFFFFC400, 0xFFFFAB00],
    [0xFFFFF3E0, 0xFFFFE0B2, 0xFFFFCC80, 0xFFFFB74D, 0xFFFFA726, 0xFFFF9800, 0xFFFB8C00, 0xFFF57C00, 0xFFEF6C00, 0xFFE65100, 0xFFFFD180, 0xFFFFAB40, 0xFFFF9100, 0xFFFF6D00],
    [0xFFFBE9E7, 0xFFFFCCBC, 0xFFFFAB91, 0xFFFF8A65, 0xFFFF7043, 0xFFFF5722, 0xFFF4511E, 0xFFE64A19, 0xFFD84315, 0xFFBF360C, 0xFFFF9E80, 0xFFFF6E40, 0xFFFF3D00, 0xFFDD2C00],
    [0xFFEFEBE9, 0xFFD7CCC8, 0xFFBCAAA4, 0xFFA1887F, 0xFF8D6E63, 0xFF795548, 0xFF6D4C41, 0xFF5D4037, 0xFF4E342E, 0xFF3E2723, 0xFF000000, 0xFF000000, 0xFF000000, 0xFF000000],
    [0xFFFAFAFA, 0xFFF5F5F5, 0xFFEEEEEE, 0xFFE0E0E0, 0xFFBDBDBD, 0xFF9E9E9E, 0xFF757575, 0xFF616161, 0xFF424242, 0xFF212121, 0xFF000000, 0xFF000000, 0xFF000000, 0xFF000000],
    [0xFFECEFF1, 0xFFCFD8DC, 0xFFB0BEC5, 0xFF90A4AE, 0xFF78909C, 0xFF607D8B, 0xFF546E7A, 0xFF455A64, 0xFF37474F, 0xFF263238, 0xFF000000, 0xFF000000, 0xFF000000, 0xFF000000],
];

fn from_argb(argb: u32) -> Color {
    Color::rgba((argb >> 16) as u8, (argb >> 8) as u8, argb as u8, (argb >> 24) as u8)
}

/// `amount` added to the colour's HSL lightness.
fn shift_lightness(c: Color, amount: f32) -> Color {
    let v = c.u32();
    let (r, g, b, a) = ((v & 0xFF) as f32 / 255.0, ((v >> 8) & 0xFF) as f32 / 255.0, ((v >> 16) & 0xFF) as f32 / 255.0, ((v >> 24) & 0xFF) as f32 / 255.0);
    let mx = if r > g { if r > b { r } else { b } } else if g > b { g } else { b };
    let mn = if r < g { if r < b { r } else { b } } else if g < b { g } else { b };
    let (mut h, mut s) = (0.0f32, 0.0f32);
    let mut l = (mx + mn) * 0.5;
    let d = mx - mn;
    if d > 0.0 {
        s = if l > 0.5 { d / (2.0 - mx - mn) } else { d / (mx + mn) };
        h = if mx == r {
            (g - b) / d + if g < b { 6.0 } else { 0.0 }
        } else if mx == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        };
        h /= 6.0;
    }
    l = (l + amount).clamp(0.0, 1.0);
    hsla(h, s, l, a)
}

/// `Material.color(Material.Red, Material.Shade500)`: the palette's colour; none outside it.
pub fn material_color(colour: i32, shade: i32) -> Color {
    if !(0..19).contains(&colour) || !(0..14).contains(&shade) {
        return Color::new(0);
    }
    from_argb(MATERIAL_PALETTE[colour as usize][shade as usize])
}

/// A shade of any colour, taken as the theme's own shade (500 light, 200 dark). Shades are
/// 0 = 50 ... 9 = 900, 10 = A100 ... 13 = A700. Each moves the HSL lightness by as much as
/// that shade typically differs from 500 across the published palette
///
pub fn material_shade(c: Color, shade: i32, dark: bool) -> Color {
    const FROM_500: [f32; 14] = [
        0.439, 0.349, 0.251, 0.151, 0.075, 0.000, -0.031, -0.078, -0.118, -0.180, 0.235, 0.112, -0.022, -0.049,
    ];
    let Some(&to) = usize::try_from(shade).ok().and_then(|i| FROM_500.get(i)) else { return c };
    shift_lightness(c, to - FROM_500[if dark { 2 } else { 5 }])
}

/// Material 2's umbra, penumbra and ambient box shadow (y offset, blur, spread)
/// of a surface raised 0 to 24 dp.
#[rustfmt::skip]
const MATERIAL_SHADOWS: [[(i8, i8, i8); 3]; 25] = [
    [(0, 0, 0), (0, 0, 0), (0, 0, 0)], // 0 dp
    [(2, 1, -1), (1, 1, 0), (1, 3, 0)], // 1 dp
    [(3, 1, -2), (2, 2, 0), (1, 5, 0)], // 2 dp
    [(3, 3, -2), (3, 4, 0), (1, 8, 0)], // 3 dp
    [(2, 4, -1), (4, 5, 0), (1, 10, 0)], // 4 dp
    [(3, 5, -1), (5, 8, 0), (1, 14, 0)], // 5 dp
    [(3, 5, -1), (6, 10, 0), (1, 18, 0)], // 6 dp
    [(4, 5, -2), (7, 10, 1), (2, 16, 1)], // 7 dp
    [(5, 5, -3), (8, 10, 1), (3, 14, 2)], // 8 dp
    [(5, 6, -3), (9, 12, 1), (3, 16, 2)], // 9 dp
    [(6, 6, -3), (10, 14, 1), (4, 18, 3)], // 10 dp
    [(6, 7, -4), (11, 15, 1), (4, 20, 3)], // 11 dp
    [(7, 8, -4), (12, 17, 2), (5, 22, 4)], // 12 dp
    [(7, 8, -4), (13, 19, 2), (5, 24, 4)], // 13 dp
    [(7, 9, -4), (14, 21, 2), (5, 26, 4)], // 14 dp
    [(8, 9, -5), (15, 22, 2), (6, 28, 5)], // 15 dp
    [(8, 10, -5), (16, 24, 2), (6, 30, 5)], // 16 dp
    [(8, 11, -5), (17, 26, 2), (6, 32, 5)], // 17 dp
    [(9, 11, -5), (18, 28, 2), (7, 34, 6)], // 18 dp
    [(9, 12, -6), (19, 29, 2), (7, 36, 6)], // 19 dp
    [(10, 13, -6), (20, 31, 3), (8, 38, 7)], // 20 dp
    [(10, 13, -6), (21, 33, 3), (8, 40, 7)], // 21 dp
    [(10, 14, -6), (22, 35, 3), (8, 42, 7)], // 22 dp
    [(11, 14, -7), (23, 36, 3), (9, 44, 8)], // 23 dp
    [(11, 15, -7), (24, 38, 3), (9, 46, 8)], // 24 dp
];

/// One number of a surface's elevation shadow (Material 2), in dp: `what` is 0
/// the y offset, 1 the blur and 2 the spread; `layer` is 0 the umbra, 1 the
/// penumbra and 2 the ambient shadow.
pub fn material_shadow(what: i32, elevation: i32, layer: i32) -> f32 {
    if !(0..=2).contains(&layer) {
        return 0.0;
    }
    let (offset, blur, spread) = MATERIAL_SHADOWS[elevation.clamp(0, 24) as usize][layer as usize];
    f32::from(match what {
        0 => offset,
        1 => blur,
        _ => spread,
    })
}

pub fn alpha(c: Color, a: f32) -> Color {
    Color::rgba((c.v & 0xFF) as u8, ((c.v >> 8) & 0xFF) as u8, ((c.v >> 16) & 0xFF) as u8, byte_of(a))
}

/// One channel, 0..1: 0 red, 1 green, 2 blue, 3 alpha.
pub fn color_channel(c: Color, which: i32) -> f32 {
    ((c.v >> (8 * which.clamp(0, 3))) & 0xFF) as f32 * (1.0 / 255.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The values are tools/neu/neu_tokens.py's, which does the same sums on its own (the
    /// text colours from the surface as eight bits hold it, as contrasting() is given it).
    #[test]
    fn oklch_and_contrast_as_a_browser_works_them_out() {
        let hex = |c: Color| format!("#{:02x}{:02x}{:02x}", c.v & 0xFF, (c.v >> 8) & 0xFF, (c.v >> 16) & 0xFF);
        let (light, dark) = (oklch(0.92, 0.005, 250.0, 1.0), oklch(0.25, 0.02, 250.0, 1.0));
        assert_eq!(hex(light), "#e2e5e8");
        assert_eq!(hex(dark), "#1a222b");
        // a lightness past 1 is white, and a chroma sRGB cannot show is pulled in
        assert_eq!(hex(oklch(1.02, 0.0, 250.0, 1.0)), "#ffffff");
        assert_eq!(hex(oklch(0.55, 0.17, 250.0, 1.0)), "#0074c8");
        assert_eq!((oklch(0.5, 0.1, 30.0, 0.5).v >> 24) & 0xFF, 128);
        // read back, to what eight bits keep
        assert!((oklch_l(light) - 0.92).abs() < 0.002);
        assert!((oklch_c(dark) - 0.02).abs() < 0.002);
        assert!((oklch_h(dark) - 250.0).abs() < 3.0);
        assert_eq!(oklch_h(Color::rgba(128, 128, 128, 255)), 0.0);
        assert!((luminance(Color::rgba(255, 255, 255, 255)) - 1.0).abs() < 1e-9);
        assert_eq!(luminance(Color::rgba(0, 0, 0, 255)), 0.0);
        // text at 7.2 to 1 and at 4.6 to 1, towards black on light and white on dark
        assert_eq!(hex(contrasting(light, 7.2)), "#47484a");
        assert_eq!(hex(contrasting(light, 4.6)), "#646567");
        assert_eq!(hex(contrasting(dark, 7.2)), "#adaeae");
        assert_eq!(hex(contrasting(dark, 4.6)), "#88898b");
        // out of reach: all the way
        assert_eq!(hex(contrasting(Color::rgba(128, 128, 128, 255), 21.0)), "#000000");
    }

    #[test]
    fn slices_count_characters() {
        assert_eq!(str_slice_to("héllo", 1, -1), "éll");
        assert_eq!(str_at("héllo", -1), "o");
        assert_eq!(str_index_of("aébé", "é", 2), 3);
        assert_eq!(str_last_index_of("aébé", "é", 0x7FFF_FFFF), 3);
        assert_eq!(str_split("a,b,,c", ",", -1), ["a", "b", "", "c"]);
        assert_eq!(str_pad_start("7", 3, "0"), "007");
        assert_eq!(str_replace_all("abc", "", "-"), "-a-b-c-");
        assert_eq!(str_replace("a.b", ".", "[$&$$]"), "a[.$]b");
    }

    #[test]
    fn numbers_as_javascript_writes_them() {
        assert_eq!(to_fixed(2.5, 0), "3");
        assert_eq!(to_fixed(0.125, 2), "0.13");
        assert_eq!(to_fixed(-1.005, 2), "-1.00");
        assert_eq!(format_g6(0.3), "0.3");
        assert_eq!(format_g6(1234.567), "1234.57");
        assert_eq!(format_g6(123456789.0), "1.23457e+08");
        assert_eq!(format_g6(0.00001234), "1.234e-05");
        assert_eq!(js_parse_int("0x1fz", 0), 31);
        assert!(js_number("1e").is_nan());
        assert_eq!(js_number("  0b101 "), 5.0);
        assert_eq!(str_arg("%2 of %1", "a"), "%2 of a");
    }

    #[test]
    fn colours_are_made() {
        assert_eq!(rgba(1.0, 0.0, 0.0, 1.0).v, 0xFF00_00FF);
        assert_eq!(alpha(Color::new(0xFF11_2233), 0.0).v, 0x0011_2233);
        assert_eq!(base64_decode(&base64_encode("héllo")), "héllo");
        assert_eq!(url_decode("%C3%A9%FF"), "é\u{FFFD}");
    }
}
