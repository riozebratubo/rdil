//! A label's mnemonic (dil_mnemonic.h), read from
//! "&File": the first `&` that is not part of a `&&` marks the
//! character after it ("&Delete": D, "Save && &Quit": Q), and `&&` is a plain `&` that
//! marks nothing. What IconLabel underlines while Alt is held and what a Dialog presses on
//! Alt+D (or D).

/// The byte offset in `text` of the marking `&`, and the length of the UTF-8 character
/// after it; None when the label has no mnemonic. `&&` pairs are passed over.
pub fn find(text: &str) -> Option<(usize, usize)> {
    let b = text.as_bytes();
    let mut at = 0;
    while at + 1 < b.len() {
        if b[at] == b'&' {
            if b[at + 1] == b'&' {
                at += 2; // a plain `&`
                continue;
            }
            let c = b[at + 1];
            let n = if c < 0x80 {
                1
            } else if c >> 5 == 6 {
                2
            } else if c >> 4 == 14 {
                3
            } else {
                4
            };
            return Some((at, n));
        }
        at += 1;
    }
    None
}

/// The label as it is drawn: each `&&` one `&`, and the marking `&` gone -- only the
/// first ("A&B&C" is "AB&C"; "Save && &Quit" is "Save & Quit").
pub fn shown(text: &str) -> String {
    let mark = find(text).map(|m| m.0);
    let b = text.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut at = 0;
    while at < b.len() {
        if Some(at) == mark {
            at += 1; // the marking `&`: the character after it stays
            continue;
        }
        if b[at] == b'&' && at + 1 < b.len() && b[at + 1] == b'&' {
            at += 1; // `&&`: one `&`
        }
        out.push(b[at]);
        at += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// What is drawn before the marked character (as `shown`: the underline's x).
pub fn before(text: &str) -> String {
    find(text).map_or(String::new(), |(at, _)| shown(&text[..at]))
}

/// The marked character itself, "" for none.
pub fn letter(text: &str) -> &str {
    match find(text) {
        Some((at, n)) => text.get(at + 1..at + 1 + n).unwrap_or(""),
        None => "",
    }
}

/// Whether the label is drawn right to left: its first letter is Hebrew, Arabic or another
/// script written that way. The text before the mark is then to the right of the marked
/// character, and the underline is measured from that end (review 2026-12-22).
pub fn rtl(text: &str) -> bool {
    for ch in text.chars() {
        match ch as u32 {
            // The Arabic blocks' digits and marks say no direction of their own.
            0x0660..=0x0669 | 0x06F0..=0x06F9 | 0x064B..=0x065F | 0x0591..=0x05BD | 0x060C => {}
            0x0590..=0x08FF
            | 0x200F
            | 0xFB1D..=0xFDFF
            | 0xFE70..=0xFEFE
            | 0x10800..=0x10FFF
            | 0x1E800..=0x1EFFF => return true,
            // A letter of any other script; signs and punctuation (Latin-1's, the general
            // blocks', the pictures) are passed over.
            0x41..=0x5A
            | 0x61..=0x7A
            | 0xC0..=0x1FFF
            | 0x200E
            | 0x3005..=0xFB1C
            | 0x20000..=0xDFFFF => return false,
            _ => {}
        }
    }
    false
}

/// The key code (an ASCII letter's upper case, a digit) a press must have to be the
/// mnemonic; 0 for none or a character past ASCII.
pub fn key(text: &str) -> i32 {
    match letter(text).as_bytes() {
        [c] if c.is_ascii_alphanumeric() => c.to_ascii_uppercase() as i32,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_lone_ampersand_marks() {
        assert_eq!(find("&Delete"), Some((0, 1)));
        assert_eq!(letter("&Delete"), "D");
        assert_eq!(key("&delete"), 'D' as i32);
        assert_eq!(shown("&Delete"), "Delete");
        assert_eq!(before("&Delete"), "");
    }

    #[test]
    fn a_pair_is_a_plain_ampersand() {
        assert_eq!(shown("Save && &Quit"), "Save & Quit");
        assert_eq!(letter("Save && &Quit"), "Q");
        assert_eq!(before("Save && &Quit"), "Save & ");
        assert_eq!(find("Save && Quit"), None);
        assert_eq!(shown("Save && Quit"), "Save & Quit");
    }

    #[test]
    fn only_the_first_mark_goes() {
        assert_eq!(shown("A&B&C"), "AB&C");
        assert_eq!(key("A&B&C"), 'B' as i32);
    }

    #[test]
    fn past_ascii_has_no_key() {
        assert_eq!(letter("&\u{e9}t\u{e9}"), "\u{e9}");
        assert_eq!(key("&\u{e9}t\u{e9}"), 0);
        assert_eq!(key("&7 days"), '7' as i32);
        assert_eq!(key("none"), 0);
        assert_eq!(find("trailing &"), None);
    }

    #[test]
    fn the_first_letter_says_the_direction() {
        assert!(rtl("\u{5e9}\u{5de}\u{5d9}\u{5e8}\u{5d4} (&S)"));
        assert!(rtl("1. \u{62d}\u{641}\u{638} (&S)"));
        assert!(!rtl("&Save"));
        assert!(!rtl("&Save \u{62d}\u{641}\u{638}"));
        assert!(!rtl("&1"));
        assert!(!rtl(""));
    }
}
