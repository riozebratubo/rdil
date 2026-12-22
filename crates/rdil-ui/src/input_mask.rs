//! `inputMask` (dil_input_mask.cpp), as a formatter of what is typed: the mask
//! characters (A a N n X x 9 0 D d # H h B b, > < ! for case, \ to escape, ";c" for the
//! blank), each character typed checked against the slot it lands in and the separators
//! put in as they are reached. Empty slots are not drawn, and the text
//! holds what was typed so far.

use crate::textbuffer::utf32_of;
use rdil_text::ucase;

/// A decimal digit of any of the scripts people type numbers in, as its value.
fn digit_value(c: u32) -> Option<u32> {
    const ZEROS: [u32; 21] = [0x30, 0x660, 0x6F0, 0x7C0, 0x966, 0x9E6, 0xA66, 0xAE6, 0xB66, 0xBE6, 0xC66, 0xCE6, 0xD66, 0xDE6, 0xE50, 0xED0, 0xF20, 0x1040, 0x17E0, 0x1810, 0xFF10];
    ZEROS.iter().find(|&&z| c >= z && c < z + 10).map(|&z| c - z)
}

/// A letter: Latin, Greek and Cyrillic by having a case, the other case-less letters of
/// Latin (ª º ß ĸ), and the letter blocks of the scripts with no case.
fn letter(c: u32) -> bool {
    if c < 0x80 {
        return (c as u8).is_ascii_alphabetic();
    }
    if c == 0xAA || c == 0xBA || c == 0xDF || c == 0x138 || c == 0x149 || ucase::is_letter(c) {
        return true;
    }
    matches!(c,
        0x0180..=0x02AF                                   // Latin Extended-B, IPA
        | 0x05D0..=0x05EA | 0x05EF..=0x05F2               // Hebrew
        | 0x0620..=0x064A | 0x066E..=0x066F | 0x0671..=0x06D3 | 0x06D5
        | 0x06EE..=0x06EF | 0x06FA..=0x06FC | 0x06FF      // Arabic
        | 0x0904..=0x0939 | 0x093D | 0x0950 | 0x0958..=0x0961
        | 0x0971..=0x0980                                 // Devanagari
        | 0x0985..=0x09B9 | 0x0A05..=0x0A39 | 0x0A85..=0x0AB9 | 0x0B05..=0x0B39
        | 0x0B85..=0x0BB9 | 0x0C05..=0x0C39 | 0x0C85..=0x0CB9 | 0x0D05..=0x0D3A
        | 0x0E01..=0x0E30 | 0x0E32..=0x0E33 | 0x0E40..=0x0E46   // Thai
        | 0x0E81..=0x0EB0                                 // Lao
        | 0x10A0..=0x10FF                                 // Georgian
        | 0x1100..=0x11FF                                 // Hangul Jamo
        | 0x1E00..=0x1FFF                                 // Latin Extended Additional, Greek Extended
        | 0x3041..=0x3096 | 0x309D..=0x309F               // Hiragana
        | 0x30A1..=0x30FA | 0x30FC..=0x30FF               // Katakana
        | 0x3105..=0x312F                                 // Bopomofo
        | 0x3131..=0x318E                                 // Hangul Compatibility Jamo
        | 0x3400..=0x4DBF | 0x4E00..=0x9FFF               // CJK
        | 0xAC00..=0xD7A3                                 // Hangul syllables
        | 0xF900..=0xFAFF                                 // CJK compatibility
        | 0xFF21..=0xFF3A | 0xFF41..=0xFF5A | 0xFF66..=0xFF9D   // fullwidth, halfwidth kana
        | 0x20000..=0x2FA1F)                              // CJK extensions
}

#[derive(Clone, Copy, Debug, Default)]
struct Slot {
    /// a separator, when cls is 0
    literal: u32,
    /// the mask character: '9', 'A', ...
    cls: u8,
    required: bool,
    /// 1 upper, -1 lower
    casing: i8,
}

impl Slot {
    fn cased(&self, c: u32) -> u32 {
        match self.casing {
            1.. => ucase::to_upper(c),
            0 => c,
            _ => ucase::to_lower(c),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct InputMask {
    slots: Vec<Slot>,
    blank: u32,
    source: String,
}

impl InputMask {
    /// False, and no mask, for an empty string.
    pub fn set(&mut self, mask: &str) -> bool {
        self.slots.clear();
        self.blank = u32::from(' ');
        self.source = mask.to_string();
        let mut m = utf32_of(mask);
        // The first ';' ends the mask -- a backslash does not
        // escape it -- and the character after it, if any, is the blank.
        if let Some(delimiter) = m.iter().position(|&c| c == u32::from(';')) {
            if delimiter == 0 {
                return false; // source stays: the same mask written again is no change
            }
            if let Some(&blank) = m.get(delimiter + 1) {
                self.blank = blank;
            }
            m.truncate(delimiter);
        }
        let mut casing = 0i8;
        let mut i = 0;
        while i < m.len() {
            let c = m[i];
            i += 1;
            let ch = u8::try_from(c).unwrap_or(0);
            let mut s = Slot::default();
            match ch {
                b'>' | b'<' | b'!' => {
                    casing = if ch == b'>' { 1 } else if ch == b'<' { -1 } else { 0 };
                    continue;
                }
                // reserved: no slot and no separator, unless escaped
                b'[' | b']' | b'{' | b'}' => continue,
                b'\\' => {
                    if i < m.len() {
                        s.literal = m[i];
                        i += 1;
                        self.slots.push(s);
                    }
                    continue;
                }
                b'A' | b'N' | b'X' | b'9' | b'D' | b'H' | b'B' => {
                    s.cls = ch;
                    s.required = true;
                }
                b'a' | b'n' | b'x' | b'0' | b'd' | b'h' | b'b' | b'#' => s.cls = ch,
                _ => s.literal = c,
            }
            s.casing = casing;
            self.slots.push(s);
        }
        self.active()
    }

    pub fn active(&self) -> bool {
        !self.slots.is_empty()
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    /// Letters and digits of any script; X anything printable but
    /// the blank.
    fn fits(&self, cls: u8, c: u32) -> bool {
        match cls {
            b'A' | b'a' => letter(c),
            b'N' | b'n' => letter(c) || digit_value(c).is_some(),
            b'X' | b'x' => c >= 0x20 && c != 0x7F && !(0x80..0xA0).contains(&c) && c != self.blank,
            b'9' | b'0' => digit_value(c).is_some(),
            b'D' | b'd' => digit_value(c).is_some_and(|d| d > 0),
            b'#' => digit_value(c).is_some() || c == u32::from('+') || c == u32::from('-'),
            b'H' | b'h' => char::from_u32(c).is_some_and(|c| c.is_ascii_hexdigit()),
            b'B' | b'b' => c == u32::from('0') || c == u32::from('1'),
            _ => false,
        }
    }

    fn is_separator(&self, c: u32) -> bool {
        c == self.blank || self.slots.iter().any(|s| s.cls == 0 && s.literal == c)
    }

    /// Formats and says which slots were filled; `lenient` drops misfits. Answers the text
    /// and where `raw_cursor` landed in it.
    fn run(&self, raw: &[u32], raw_cursor: i32, lenient: bool, mut filled: Option<&mut Vec<bool>>) -> Option<(Vec<u32>, i32)> {
        let slots = &self.slots;
        let places = slots.len();
        let mut next = 0; // the first place not yet passed
        let mut out: Vec<u32> = Vec::new();
        let mut out_cursor = 0;
        if let Some(f) = filled.as_deref_mut() {
            f.clear();
            f.resize(places, false);
        }
        let separator_at = |i: usize| slots[i].cls == 0;
        for (n, &c) in raw.iter().enumerate() {
            while next < places && separator_at(next) && slots[next].literal != c {
                out.push(slots[next].literal);
                next += 1;
            }
            let fits_here = next < places
                && if separator_at(next) { slots[next].literal == c } else { self.fits(slots[next].cls, c) };
            // The place `c` goes to, if any: here, at its separator further on, or
            // the first later place that takes it.
            let target = if fits_here {
                Some(next)
            } else {
                let separator = self.is_separator(c);
                if separator && next > 0 && separator_at(next - 1) && slots[next - 1].literal == c {
                    None // typed again just after it
                } else {
                    let found = (next..places)
                        .find(|&i| separator && separator_at(i) && slots[i].literal == c)
                        .or_else(|| (next..places).find(|&i| !separator_at(i) && self.fits(slots[i].cls, c)));
                    if found.is_none() && !(lenient || separator || c == self.blank) {
                        return None;
                    }
                    found
                }
            };
            if let Some(at) = target {
                // Places passed over stay empty; their separators are written.
                out.extend((next..at).filter(|&i| separator_at(i)).map(|i| slots[i].literal));
                if separator_at(at) {
                    out.push(slots[at].literal);
                } else {
                    out.push(slots[at].cased(c));
                    if let Some(f) = filled.as_deref_mut() {
                        f[at] = true;
                    }
                }
                next = at + 1;
            }
            if (n as i32) < raw_cursor {
                out_cursor = out.len() as i32;
            }
        }
        Some((out, out_cursor))
    }

    /// `raw` -- anything typed, with or without its separators -- formatted. None when a
    /// character fits no slot, or there are more than the mask holds.
    pub fn format(&self, raw: &[u32], raw_cursor: i32) -> Option<(Vec<u32>, i32)> {
        self.run(raw, raw_cursor, false, None)
    }

    /// The same, dropping what does not fit: what a text set from outside becomes.
    pub fn format_lenient(&self, raw: &[u32]) -> Vec<u32> {
        self.run(raw, raw.len() as i32, true, None).map_or_else(Vec::new, |r| r.0)
    }

    /// Every required slot filled.
    pub fn complete(&self, text: &[u32]) -> bool {
        let mut filled = Vec::new();
        if self.run(text, text.len() as i32, false, Some(&mut filled)).is_none() {
            return false;
        }
        self.slots.iter().zip(&filled).all(|(s, &f)| !(s.cls != 0 && s.required && !f))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::textbuffer::utf8_of;

    fn mask(m: &str) -> InputMask {
        let mut x = InputMask::default();
        x.set(m);
        x
    }

    fn fmt(m: &InputMask, s: &str) -> Option<String> {
        let s = utf32_of(s);
        m.format(&s, s.len() as i32).map(|r| utf8_of(&r.0))
    }

    #[test]
    fn separators_are_put_in() {
        let m = mask("9999-99-99");
        assert_eq!(fmt(&m, "19910203").as_deref(), Some("1991-02-03"));
        assert_eq!(fmt(&m, "199a"), None);
        assert!(m.complete(&utf32_of("1991-02-03")));
        assert!(!m.complete(&utf32_of("1991-02")));
    }

    #[test]
    fn a_typed_separator_moves_one_group() {
        let m = mask("000.000.000.000;_");
        assert_eq!(fmt(&m, "192.168.1.1").as_deref(), Some("192.168.1.1"));
        assert_eq!(fmt(&m, "1..2").as_deref(), Some("1.2"));
    }

    #[test]
    fn case_escapes_and_no_mask() {
        assert_eq!(fmt(&mask(">AA<aa!\\9a"), "abCDx").as_deref(), Some("ABcd9x"));
        assert!(!mask("").active());
        assert!(!mask(";x").active());
        assert_eq!(utf8_of(&mask("99").format_lenient(&utf32_of("a1b2c3"))), "12");
        assert_eq!(fmt(&mask("Aaaaa"), "João").as_deref(), Some("João"));
    }
}
