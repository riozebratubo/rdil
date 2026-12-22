//! DIL's small case mapping (dil/runtime/dil_case.h, `ucase`): one to one, and only the
//! scripts DIL's screens were measured with -- Latin with its supplements, Greek, Cyrillic.
//! What small capitals and hyphenation go by, so that a line breaks and a glyph is as wide
//! as in DIL; [`crate::unicode`] has Unicode's full mapping for everything else.

/// The lower-case form of a code point, or itself.
pub fn to_lower(c: u32) -> u32 {
    let odd = c & 1 != 0;
    if c < 0x80 {
        return if (0x41..=0x5A).contains(&c) { c + 32 } else { c };
    }
    if c < 0x100 {
        return if (0xC0..=0xDE).contains(&c) && c != 0xD7 { c + 32 } else { c };
    }
    if c < 0x180 {
        if c == 0x130 {
            return 0x69;
        }
        if c == 0x178 {
            return 0xFF;
        }
        if c == 0x131 || c == 0x138 || c == 0x149 || c == 0x17F {
            return c;
        }
        if c <= 0x137 || (0x14A..=0x177).contains(&c) {
            return if odd { c } else { c + 1 }; // even is the capital
        }
        return if odd { c + 1 } else { c }; // 0139-0148, 0179-017E: odd is
    }
    if (0x218..=0x21B).contains(&c) {
        return if odd { c } else { c + 1 };
    }
    if (0x1E00..=0x1EFF).contains(&c) {
        if c == 0x1E9E {
            return 0xDF;
        }
        if c <= 0x1E95 || c >= 0x1EA0 {
            return if odd { c } else { c + 1 };
        }
        return c;
    }
    if (0x386..=0x3AB).contains(&c) {
        if c == 0x386 {
            return 0x3AC;
        }
        if (0x388..=0x38A).contains(&c) {
            return c + 37;
        }
        if c == 0x38C {
            return 0x3CC;
        }
        if c == 0x38E || c == 0x38F {
            return c + 63;
        }
        if c >= 0x391 && c != 0x3A2 {
            return c + 32;
        }
        return c;
    }
    if (0x400..=0x52F).contains(&c) {
        if c <= 0x40F {
            return c + 80;
        }
        if c <= 0x42F {
            return c + 32;
        }
        if (0x460..=0x481).contains(&c) || (0x48A..=0x4BF).contains(&c) || c >= 0x4D0 {
            return if odd { c } else { c + 1 };
        }
        if c == 0x4C0 {
            return 0x4CF;
        }
        if (0x4C1..=0x4CE).contains(&c) {
            return if odd { c + 1 } else { c };
        }
        return c;
    }
    c
}

/// The upper-case form of a code point, or itself.
pub fn to_upper(c: u32) -> u32 {
    let odd = c & 1 != 0;
    if c < 0x80 {
        return if (0x61..=0x7A).contains(&c) { c - 32 } else { c };
    }
    if c < 0x100 {
        if c == 0xB5 {
            return 0x39C;
        }
        if c == 0xFF {
            return 0x178;
        }
        return if (0xE0..=0xFE).contains(&c) && c != 0xF7 { c - 32 } else { c };
    }
    if c < 0x180 {
        if c == 0x131 {
            return 0x49;
        }
        if c == 0x17F {
            return 0x53;
        }
        if c == 0x130 || c == 0x138 || c == 0x149 || c == 0x178 {
            return c;
        }
        if c <= 0x137 || (0x14A..=0x177).contains(&c) {
            return if odd { c - 1 } else { c };
        }
        return if odd { c } else { c - 1 }; // 0139-0148, 0179-017E
    }
    if (0x218..=0x21B).contains(&c) {
        return if odd { c - 1 } else { c };
    }
    if (0x1E00..=0x1EFF).contains(&c) {
        if c <= 0x1E95 || c >= 0x1EA0 {
            return if odd { c - 1 } else { c };
        }
        return c;
    }
    if (0x3AC..=0x3CE).contains(&c) {
        return match c {
            0x3AC => 0x386,
            0x3AD..=0x3AF => c - 37,
            0x3C2 => 0x3A3, // final sigma
            0x3B1..=0x3CB => c - 32,
            0x3CC => 0x38C,
            0x3CD | 0x3CE => c - 63,
            _ => c,
        };
    }
    if (0x430..=0x52F).contains(&c) {
        if c <= 0x44F {
            return c - 32;
        }
        if c <= 0x45F {
            return c - 80;
        }
        if (0x460..=0x481).contains(&c) || (0x48A..=0x4BF).contains(&c) || c >= 0x4D0 {
            return if odd { c - 1 } else { c };
        }
        if c == 0x4CF {
            return 0x4C0;
        }
        if (0x4C1..=0x4CE).contains(&c) {
            return if odd { c } else { c - 1 };
        }
        return c;
    }
    c
}

fn put(out: &mut String, c: u32) {
    out.push(char::from_u32(c).unwrap_or('\u{FFFD}'));
}

/// A code point that has a case, which is what makes it part of a word here.
pub fn is_letter(c: u32) -> bool {
    if c < 0x80 {
        return (c as u8 as char).is_ascii_alphabetic();
    }
    c == 0xDF || to_upper(c) != c || to_lower(c) != c
}

/// `s` in capitals: the one mapping that is not one to one is the sharp s, "SS".
pub fn upper(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if ch == '\u{DF}' {
            out.push_str("SS");
        } else {
            put(&mut out, to_upper(ch as u32));
        }
    }
    out
}

pub fn lower(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        put(&mut out, to_lower(ch as u32));
    }
    out
}

/// The first letter of each word in capitals, the rest as written: a word starts after
/// anything that is not a letter, a digit or an apostrophe.
pub fn capitalize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_word = false;
    for ch in s.chars() {
        let c = ch as u32;
        if !in_word && is_letter(c) {
            if c == 0xDF {
                out.push_str("Ss");
            } else {
                put(&mut out, to_upper(c));
            }
        } else {
            out.push(ch);
        }
        in_word = is_letter(c) || ch.is_ascii_digit() || ch == '\'';
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings() {
        assert_eq!(upper("straße é я"), "STRASSE É Я");
        assert_eq!(lower("ÀB Я"), "àb я");
        assert_eq!(capitalize("the quick's 2nd ßtep — élan"), "The Quick's 2nd Sstep — Élan");
    }
}
