//! The everyday string operations Rust's own `str` does not already say the same way
//! (DIL's `dil::text`, dil_text.h), for an app's code.
//!
//! ```text
//! use rdil_text::everyday::*;
//! trimmed("\u{A0} a b \t")              // "a b": the no-break space is whitespace here
//! simplified("  a \n b ")               // "a b"
//! split("a,,b", ',', true)              // ["a", "b"]; with false, ["a", "", "b"]
//! equals_ci("École", "ÉCOLE")           // DIL's case table, the same on every platform
//! to_int_strict("42")                   // Some(42); "42x", "" and " 42" are None
//! to_int(" 42 ")  to_double("1.5")      // lenient: whitespace round it ignored
//! number(0.1 + 0.2)  fixed(1.23456, 2)  // "0.3" (C's %.6g), "1.23"
//! to_hex(bytes)  from_hex("0a1f")  html_escaped(s)
//! wide(path)  utf8(&units)              // UTF-8 <-> UTF-16, for a Win32 call
//! ```
//!
//! Most of what DIL's header holds is a method of `str` in Rust and is not repeated:
//! `starts_with`, `ends_with`, `contains`, `replace`, `lines`, `join`, `to_owned`. What is
//! here is what differs: "whitespace" as [`is_space`] has it (ASCII's, the no-break space
//! and Unicode's other spaces, where `str::trim` follows Unicode's White_Space and
//! `trim_ascii` only ASCII's); case through DIL's own table ([`ucase`](crate::ucase):
//! Latin, Greek, Cyrillic), so an app compares names the same way its DIL build does;
//! numbers read and written as C's `strtol`, `%.6g` and `%.Nf` do, which is what data
//! written by a C++ program holds.
//!
//! Nothing here allocates beyond the text it returns, and each function stands on its
//! own: an app links the ones it calls.

use crate::ucase;

//-----------------------------------------------------------------------------
// Whitespace and letters
//-----------------------------------------------------------------------------

/// ASCII space and controls, NEL, the no-break space and Unicode's other spaces.
pub fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t'..='\r' | '\u{85}' | '\u{A0}' | '\u{1680}' | '\u{2000}'..='\u{200A}' | '\u{2028}' | '\u{2029}' | '\u{202F}' | '\u{205F}' | '\u{3000}')
}

/// A letter of a script with case, or of the caseless ones text is commonly in (Hebrew,
/// Arabic, kana, CJK, Hangul).
pub fn is_letter(c: char) -> bool {
    let u = c as u32;
    ucase::is_letter(u)
        || (0x05D0..=0x05EA).contains(&u)
        || (0x0620..=0x064A).contains(&u)
        || (0x3041..=0x30FF).contains(&u)
        || (0x3400..=0x9FFF).contains(&u)
        || (0xAC00..=0xD7A3).contains(&u)
        || u == 0xAA
        || u == 0xBA
}

/// How many code points `s` holds.
pub fn length_cp(s: &str) -> usize {
    s.chars().count()
}

/// Whitespace off both ends: a piece of `s`.
pub fn trimmed(s: &str) -> &str {
    s.trim_matches(is_space)
}

/// Trimmed, and every run of whitespace inside made one space.
pub fn simplified(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for word in s.split(is_space).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

//-----------------------------------------------------------------------------
// Case
//-----------------------------------------------------------------------------

/// DIL's simple case mapping (Latin, Greek, Cyrillic): a script outside them is left as
/// it is, and nothing depends on the locale.
pub fn lower(s: &str) -> String {
    ucase::lower(s)
}

pub fn upper(s: &str) -> String {
    ucase::upper(s)
}

/// The same text but for the case of its letters.
pub fn equals_ci(a: &str, b: &str) -> bool {
    // (byte for byte while both are ASCII, which is nearly always all of it)
    if a.is_ascii() && b.is_ascii() {
        return a.eq_ignore_ascii_case(b);
    }
    lower(a) == lower(b)
}

pub fn starts_with_ci(s: &str, prefix: &str) -> bool {
    s.len() >= prefix.len() && s.is_char_boundary(prefix.len()) && equals_ci(&s[..prefix.len()], prefix)
}

//-----------------------------------------------------------------------------
// Pieces
//-----------------------------------------------------------------------------

/// The pieces between each `sep`, each its own `String`; with `skip_empty`, the empty
/// ones left out ("a,,b" is then ["a", "b"], and "" is nothing).
pub fn split(s: &str, sep: char, skip_empty: bool) -> Vec<String> {
    s.split(sep).filter(|p| !(skip_empty && p.is_empty())).map(str::to_owned).collect()
}

//-----------------------------------------------------------------------------
// Numbers
//-----------------------------------------------------------------------------

/// The whole of `s` as a number: an optional sign and digits, nothing round them. None
/// for anything else, or a number an i64 cannot hold.
pub fn to_int_strict(s: &str) -> Option<i64> {
    let digits = s.strip_prefix(['+', '-']).unwrap_or(s);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn trimmed_ascii(s: &str) -> &str {
    s.trim_matches(|c: char| c == ' ' || ('\t'..='\r').contains(&c))
}

/// The lenient ones: whitespace round the number is ignored.
pub fn to_long(s: &str) -> Option<i64> {
    to_int_strict(trimmed_ascii(s))
}

/// As [`to_long`], in an i32's range.
pub fn to_int(s: &str) -> Option<i32> {
    to_long(s).and_then(|v| i32::try_from(v).ok())
}

/// No sign but '+': a negative number is none.
pub fn to_ulong(s: &str) -> Option<u64> {
    let s = trimmed_ascii(s);
    let digits = s.strip_prefix('+').unwrap_or(s);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

pub fn to_uint(s: &str) -> Option<u32> {
    to_ulong(s).and_then(|v| u32::try_from(v).ok())
}

/// A decimal number and nothing else, finite: no "inf", no "nan".
pub fn to_double(s: &str) -> Option<f64> {
    let s = trimmed_ascii(s);
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'+' | b'-' | b'e' | b'E')) {
        return None;
    }
    s.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// A double as C's `%.6g` writes it ("0.5", "1e+10").
pub fn number(v: f64) -> String {
    format_g(v, 6)
}

/// C's `%.<precision>g`.
pub fn format_g(v: f64, precision: usize) -> String {
    if !v.is_finite() {
        return if v.is_nan() {
            "nan".into()
        } else if v > 0.0 {
            "inf".into()
        } else {
            "-inf".into()
        };
    }
    if v == 0.0 {
        return if v.is_sign_negative() { "-0".into() } else { "0".into() };
    }
    let p = precision.max(1);
    let e = format!("{v:.*e}", p - 1);
    let (mant, exp) = e.split_once('e').unwrap_or((&e, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let strip = |s: &str| if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_owned() } else { s.to_owned() };
    if exp < -4 || exp >= p as i32 {
        format!("{}e{}{:02}", strip(mant), if exp < 0 { '-' } else { '+' }, exp.abs())
    } else {
        strip(&format!("{v:.*}", (p as i32 - 1 - exp).max(0) as usize))
    }
}

/// The shortest `%g` that reads back as the same double.
pub fn shortest(v: f64) -> String {
    (1..=17).map(|p| format_g(v, p)).find(|s| s.parse::<f64>().ok() == Some(v)).unwrap_or_else(|| format_g(v, 17))
}

/// With exactly `decimals` digits after the point (C's `%.Nf`).
pub fn fixed(v: f64, decimals: usize) -> String {
    format!("{v:.decimals$}")
}

//-----------------------------------------------------------------------------
// Bytes and escapes
//-----------------------------------------------------------------------------

/// Each byte as two hexadecimal digits, in lower case.
pub fn to_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(DIGITS[usize::from(b >> 4)] as char);
        out.push(DIGITS[usize::from(b & 15)] as char);
    }
    out
}

/// And back, either case: None for an odd length or a character that is no digit.
pub fn from_hex(hex: &str) -> Option<Vec<u8>> {
    let h = hex.as_bytes();
    if h.len() % 2 != 0 {
        return None;
    }
    let digit = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    (0..h.len() / 2).map(|i| Some(digit(h[2 * i])? << 4 | digit(h[2 * i + 1])?)).collect()
}

/// `<`, `>`, `&` and `"` as HTML's entities.
pub fn html_escaped(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out
}

//-----------------------------------------------------------------------------
// UTF-16
//-----------------------------------------------------------------------------

/// `s` as UTF-16, with no terminator: what a Win32 call written with a W takes, once a 0
/// is pushed for the ones that want one ([`wide_z`]).
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// The same with the 0 a C string ends in.
pub fn wide_z(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// UTF-16 as text, up to the first 0 if there is one; a lone surrogate is U+FFFD.
pub fn utf8(units: &[u16]) -> String {
    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitespace_and_letters() {
        assert_eq!(trimmed("\u{A0} a b \t\r\n"), "a b");
        assert_eq!(trimmed(" \t "), "");
        assert_eq!(trimmed("\u{A0}caf\u{E9}\u{2003}"), "caf\u{E9}");
        assert_eq!(simplified("  a \n\n b  c "), "a b c");
        assert_eq!(simplified(""), "");
        assert!(is_space(' ') && is_space('\u{A0}') && is_space('\u{3000}') && !is_space('a'));
        assert!(is_letter('a') && is_letter('\u{E9}') && is_letter('\u{4E2D}') && !is_letter('1') && !is_letter(' '));
        assert_eq!(length_cp("a\u{E9}\u{20AC}\u{1F600}"), 4);
    }

    #[test]
    fn case() {
        assert_eq!(lower("\u{C9}COLE"), "\u{E9}cole");
        assert_eq!(upper("stra\u{DF}e"), "STRASSE");
        assert!(equals_ci("Hello", "hELLO") && equals_ci("", ""));
        assert!(!equals_ci("Hello", "Hello!") && !equals_ci("Hello", "Hellp"));
        assert!(equals_ci("A\u{E7}\u{E3}o", "A\u{C7}\u{C3}O"));
        assert!(starts_with_ci("Content-Type: x", "content-type") && starts_with_ci("Hello", "he"));
        assert!(!starts_with_ci("Con", "content"));
        assert!(!starts_with_ci("\u{E9}x", "\u{C9}xy"));
    }

    #[test]
    fn pieces() {
        assert_eq!(split("a,,b", ',', true), vec!["a", "b"]);
        assert_eq!(split("a,,b", ',', false), vec!["a", "", "b"]);
        assert_eq!(split("", ',', false), vec![""]);
        assert!(split("", ',', true).is_empty());
    }

    #[test]
    fn numbers_read() {
        assert_eq!((to_int_strict("+12"), to_int_strict(" 12"), to_int_strict("1x"), to_int_strict("")), (Some(12), None, None, None));
        assert_eq!((to_int_strict("-9223372036854775808"), to_int_strict("9223372036854775808")), (Some(i64::MIN), None));
        assert_eq!((to_long(" -7 "), to_ulong("-1"), to_uint("4294967296"), to_uint("4294967295")), (Some(-7), None, None, Some(u32::MAX)));
        assert_eq!((to_int(" 42\n"), to_int("forty"), to_int("99999999999")), (Some(42), None, None));
        assert_eq!((to_double(" 2.5 "), to_double("-2e3"), to_double("1e400"), to_double("")), (Some(2.5), Some(-2000.0), None, None));
        for bad in ["1.5x", "inf", "nan", "0x10", "1,5"] {
            assert_eq!(to_double(bad), None, "{bad}");
        }
    }

    #[test]
    fn numbers_written() {
        assert_eq!((number(0.1 + 0.2), number(1234567.0), number(0.0001), number(250.0)), ("0.3".into(), "1.23457e+06".into(), "0.0001".into(), "250".into()));
        assert_eq!((number(0.5), number(1e10), number(0.0)), ("0.5".into(), "1e+10".into(), "0".into()));
        assert_eq!((fixed(2.345, 1), fixed(1.23456, 2), fixed(2.0, 0)), ("2.3".into(), "1.23".into(), "2".into()));
        assert_eq!((shortest(0.1), shortest(1.0 / 3.0).parse::<f64>().ok()), ("0.1".into(), Some(1.0 / 3.0)));
    }

    #[test]
    fn bytes_and_escapes() {
        assert_eq!(to_hex(&[0x00, 0x0a, 0xff]), "000aff");
        assert_eq!(to_hex(&[]), "");
        assert_eq!(from_hex("000AfF"), Some(vec![0x00, 0x0a, 0xff]));
        assert_eq!((from_hex("abc"), from_hex("zz"), from_hex("")), (None, None, Some(Vec::new())));
        assert_eq!(html_escaped("<a href=\"x\">R&D</a>"), "&lt;a href=&quot;x&quot;&gt;R&amp;D&lt;/a&gt;");
    }

    #[test]
    fn utf16_and_back() {
        let s = "a\u{E9}\u{20AC}\u{1F600}";
        let w = wide(s);
        assert_eq!(w, vec![0x61, 0xE9, 0x20AC, 0xD83D, 0xDE00]); // the emoji is a surrogate pair
        assert_eq!(utf8(&w), s);
        assert_eq!(wide_z("ab"), vec![0x61, 0x62, 0]);
        assert_eq!(utf8(&[0x61, 0x62, 0, 0x63]), "ab"); // up to the terminator
        assert_eq!(utf8(&[0xD83D]), "\u{FFFD}");
        assert!(wide("").is_empty() && utf8(&[]).is_empty());
    }
}
