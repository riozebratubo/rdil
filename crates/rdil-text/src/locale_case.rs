//! toLocaleUpperCase / toLocaleLowerCase (DIL's `dil_locale_case`): the language rules
//! of SpecialCasing.txt on top of `unicode`'s full mappings.
//!
//! - tr, az: i <-> İ and ı <-> I; "I" + U+0307 lowers to "i" (the dot is the i's own)
//! - lt: lowering keeps the dot over i and j when another accent follows (I, J, Į + a mark
//!   above, and Ì Í Ĩ always); upper-casing drops U+0307 after a soft-dotted letter
//!
//! Its own module: a program that never asks for a language's case links none of it.

use crate::normalize::combining_class;
use crate::unicode::{lower, upper};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lang {
    Other,
    Turkic,
    Lithuanian,
}

fn lang_of(lang: &str) -> Lang {
    let l = if lang.is_empty() { crate::i18n::current_language() } else { lang.to_string() };
    let b = l.as_bytes();
    let is = |p: &[u8; 2]| {
        b.len() >= 2 && b[0].eq_ignore_ascii_case(&p[0]) && b[1].eq_ignore_ascii_case(&p[1]) && (b.len() == 2 || matches!(b[2], b'-' | b'_'))
    };
    if is(b"tr") || is(b"az") {
        Lang::Turkic
    } else if is(b"lt") {
        Lang::Lithuanian
    } else {
        Lang::Other
    }
}

fn cc(c: char) -> u8 {
    combining_class(c as u32)
}

/// Whether a combining mark of class 230 (above) follows before the next starter.
fn more_above(v: &[char], i: usize) -> bool {
    for &c in &v[i + 1..] {
        match cc(c) {
            0 => return false,
            230 => return true,
            _ => {}
        }
    }
    false
}

/// Soft-dotted: i, j and the letters whose dot an accent above replaces.
fn soft_dotted(c: char) -> bool {
    matches!(
        c as u32,
        0x69 | 0x6A | 0x12F | 0x249 | 0x268 | 0x29D | 0x2B2 | 0x3F3 | 0x456 | 0x458 | 0x1D62 | 0x1D96 | 0x1DA4 | 0x1DA8
            | 0x1E2D | 0x1ECB | 0x2071 | 0x2148 | 0x2149 | 0x2C7C
    )
}

/// Where the run of marks not above (class neither 0 nor 230) before `i` starts.
fn back_over_non_above_marks(v: &[char], i: usize) -> usize {
    let mut k = i;
    while k > 0 && cc(v[k - 1]) != 0 && cc(v[k - 1]) != 230 {
        k -= 1;
    }
    k
}

/// `s` lower-cased by `lang`'s rules ("" for the active language).
pub fn lower_locale(s: &str, lang: &str) -> String {
    let l = lang_of(lang);
    if l == Lang::Other {
        return lower(s);
    }
    let v: Vec<char> = s.chars().collect();
    // run: untouched text, lowered whole (the final sigma needs its context)
    let (mut out, mut run) = (String::new(), String::new());
    let flush = |out: &mut String, run: &mut String| {
        out.push_str(&lower(run));
        run.clear();
    };
    for (i, &c) in v.iter().enumerate() {
        if l == Lang::Turkic {
            if c == '\u{130}' {
                flush(&mut out, &mut run);
                out.push('i');
                continue;
            }
            if c == 'I' {
                // "I" + combining dot above: the dot was the i's; plain I is dotless.
                // Another mark above in between keeps the dot its own (After_I).
                let mut dot = false;
                for &m in &v[i + 1..] {
                    match cc(m) {
                        0 => break,
                        230 => {
                            dot = m == '\u{307}';
                            break;
                        }
                        _ => {}
                    }
                }
                flush(&mut out, &mut run);
                out.push(if dot { 'i' } else { '\u{131}' });
                continue;
            }
            if c == '\u{307}' && i > 0 {
                // dropped after an I whose dot it was
                let k = back_over_non_above_marks(&v, i);
                if k > 0 && v[k - 1] == 'I' {
                    flush(&mut out, &mut run);
                    continue;
                }
            }
        } else {
            let above = more_above(&v, i);
            let rep: Option<&str> = match c {
                'I' if above => Some("i\u{307}"),
                'J' if above => Some("j\u{307}"),
                '\u{12E}' if above => Some("\u{12F}\u{307}"),
                '\u{CC}' => Some("i\u{307}\u{300}"),
                '\u{CD}' => Some("i\u{307}\u{301}"),
                '\u{128}' => Some("i\u{307}\u{303}"),
                _ => None,
            };
            if let Some(r) = rep {
                flush(&mut out, &mut run);
                out.push_str(r);
                continue;
            }
        }
        run.push(c);
    }
    flush(&mut out, &mut run);
    out
}

/// `s` upper-cased by `lang`'s rules ("" for the active language).
pub fn upper_locale(s: &str, lang: &str) -> String {
    let l = lang_of(lang);
    if l == Lang::Other {
        return upper(s);
    }
    let v: Vec<char> = s.chars().collect();
    let (mut out, mut run) = (String::new(), String::new());
    for (i, &c) in v.iter().enumerate() {
        if l == Lang::Turkic && c == 'i' {
            out.push_str(&upper(&run));
            run.clear();
            out.push('\u{130}');
            continue;
        }
        if l == Lang::Lithuanian && c == '\u{307}' {
            // after a soft-dotted letter (with only other marks between), the dot goes
            let k = back_over_non_above_marks(&v, i);
            if k > 0 && soft_dotted(v[k - 1]) {
                continue;
            }
        }
        run.push(c);
    }
    out.push_str(&upper(&run));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turkish_i_round_trip() {
        assert_eq!(upper_locale("istanbul", "tr"), "İSTANBUL");
        assert_eq!(lower_locale("ISTANBUL", "tr"), "ıstanbul");
        assert_eq!(lower_locale("İstanbul", "tr"), "istanbul");
        assert_eq!(lower_locale("I\u{307}", "tr"), "i");
        assert_eq!(upper_locale("istanbul", "en"), "ISTANBUL");
        assert_eq!(lower_locale("ΣΑΣ", "tr"), "σας", "the final sigma still applies");
    }

    #[test]
    fn lithuanian_dot() {
        assert_eq!(lower_locale("I\u{300}", "lt"), "i\u{307}\u{300}");
        assert_eq!(lower_locale("\u{CC}", "lt"), "i\u{307}\u{300}");
        assert_eq!(upper_locale("i\u{307}\u{300}", "lt"), "I\u{300}");
        assert_eq!(lower_locale("I", "lt"), "i");
    }
}
