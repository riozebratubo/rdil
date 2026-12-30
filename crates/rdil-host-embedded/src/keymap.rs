//! What a keyboard types, for a board with no window system to ask (DIL's
//! dil/embedded/dil_keymap.h).
//!
//! A desktop asks its window system what a key means. A board that reads /dev/input gets
//! the key's number and nothing else, so the layout is here: eight national ones built in
//! (us, gb, de, fr, es, it, pt, br -- the tables are written by DIL's
//! tools/embedded/gen_keymap.py, the same ones its C++ reads), and any other from a file.
//!
//! Three levels a key -- plain, Shift, AltGr -- Caps Lock for letters, and dead keys: an
//! accent typed first and the letter after it come out as the one character; the accent
//! alone, by a space after it or by typing it twice.
//!
//! A layout file is lines of `<key> <plain> <shift> <altgr>`, where `<key>` is the key's
//! evdev number (16 is the Q of a US board) and each of the others one character,
//! `U+<hex>`, `dead:U+<hex>` for a dead key by its combining mark, or `-` for nothing. It
//! starts from the US layout: only the keys that differ need a line. A line that starts
//! with `#` is a comment.

use crate::keymap_tables::{COMPOSE, KEYMAPS, SLOT_CODE, SPACING};

/// A layout: what each of the 49 keys that type has at each level. 0: nothing; a combining
/// mark: a dead key.
#[derive(Clone, Debug, PartialEq)]
pub struct Keymap {
    pub name: String,
    pub plain: [u32; 49],
    pub shift: [u32; 49],
    pub altgr: [u32; 49],
}

/// Which of a layout's 49 places an evdev key is.
fn slot(code: u16) -> Option<usize> {
    SLOT_CODE.iter().position(|&c| c as u16 == code)
}

impl Keymap {
    /// A layout by name; None when there is none of that name.
    pub fn named(name: &str) -> Option<Keymap> {
        KEYMAPS.iter().find(|k| k.0 == name).map(|k| Keymap { name: k.0.to_string(), plain: k.1, shift: k.2, altgr: k.3 })
    }

    /// The layout for a locale as LANG has it ("pt_BR.UTF-8"); None when none fits.
    pub fn for_locale(lang: &str) -> Option<Keymap> {
        if lang.starts_with("pt_BR") {
            return Keymap::named("br");
        }
        if lang.starts_with("en_GB") || lang.starts_with("en_IE") {
            return Keymap::named("gb");
        }
        match lang.get(..2)? {
            "en" => Keymap::named("us"),
            two => Keymap::named(two),
        }
    }

    /// A layout from a file's text (the format is the module's note). The error names the line.
    pub fn parse(text: &str) -> Result<Keymap, String> {
        let mut map = Keymap::named("us").expect("the US layout is built in");
        map.name = "file".to_string();
        for (n, line) in text.lines().enumerate() {
            let toks: Vec<&str> = line.split_whitespace().collect();
            if toks.is_empty() || toks[0].starts_with('#') {
                continue;
            }
            let bad = || format!("line {}: <key> <plain> [<shift> [<altgr>]], a key that types", n + 1);
            let at = toks[0].parse::<u16>().ok().and_then(slot).ok_or_else(bad)?;
            if toks.len() < 2 || toks.len() > 4 {
                return Err(bad());
            }
            let mut v = [0u32; 3];
            for (i, t) in toks[1..].iter().enumerate() {
                v[i] = token(t).ok_or_else(bad)?;
            }
            map.plain[at] = v[0];
            map.shift[at] = v[1];
            map.altgr[at] = v[2];
        }
        Ok(map)
    }

    /// Whether the layout has an AltGr level at all: where it has none, the right Alt key
    /// is an Alt.
    pub fn has_altgr(&self) -> bool {
        self.altgr.iter().any(|&c| c != 0)
    }
}

/// One token of a layout file.
fn token(t: &str) -> Option<u32> {
    if t == "-" {
        return Some(0);
    }
    let t = t.strip_prefix("dead:").unwrap_or(t);
    if let Some(hex) = t.strip_prefix("U+").or_else(|| t.strip_prefix("u+")) {
        return u32::from_str_radix(hex, 16).ok().filter(|&v| v <= 0x10FFFF);
    }
    let mut chars = t.chars();
    let c = chars.next()?;
    chars.next().is_none().then_some(c as u32)
}

fn is_dead(c: u32) -> bool {
    (0x300..0x370).contains(&c)
}

fn spacing(dead: u32) -> u32 {
    SPACING.iter().find(|s| s.0 == dead).map_or(0, |s| s.1)
}

fn compose(dead: u32, base: u32) -> u32 {
    COMPOSE.iter().find(|c| c.0 == dead && c.1 == base).map_or(0, |c| c.2)
}

/// The capital of a small letter, for the Latin letters a keyboard has.
fn capital(c: u32) -> u32 {
    match c {
        0x61..=0x7A => c - 32,
        0xE0..=0xFE if c != 0xF7 => c - 32,
        _ => 0,
    }
}

fn push(out: &mut String, c: u32) {
    if let Some(ch) = char::from_u32(c) {
        out.push(ch);
    }
}

/// Keys into text, one board's worth of state: the dead key waiting for its letter, and
/// Caps Lock.
#[derive(Clone, Debug)]
pub struct KeyTyper {
    pub map: Keymap,
    pub dead: u32,
    pub caps: bool,
}

impl KeyTyper {
    pub fn new(map: Keymap) -> KeyTyper {
        KeyTyper { map, dead: 0, caps: false }
    }

    /// The character a key has at a level, with no dead key or Caps Lock applied: what
    /// names the key for a shortcut. 0 for a key that types nothing there.
    pub fn at(&self, code: u16, shift: bool, altgr: bool) -> u32 {
        if code == 57 {
            return ' ' as u32;
        }
        let Some(s) = slot(code) else { return 0 };
        if altgr {
            self.map.altgr[s]
        } else if shift {
            self.map.shift[s]
        } else {
            self.map.plain[s]
        }
    }

    /// A key going down (or repeating): what it types. Empty for nothing -- a key that
    /// types nothing, or a dead key now waiting.
    pub fn type_key(&mut self, code: u16, mut shift: bool, altgr: bool) -> String {
        let mut out = String::new();
        // Caps Lock swaps the two levels of a key whose Shift is its capital (a letter, in
        // every layout here), and of no other.
        if self.caps && !altgr {
            let (lo, up) = (self.at(code, false, false), self.at(code, true, false));
            if lo != 0 && up != 0 && lo != up && capital(lo) == up {
                shift = !shift;
            }
        }
        let c = self.at(code, shift, altgr);
        if c == 0 {
            return out;
        }
        if is_dead(c) {
            if self.dead != c {
                self.dead = c;
                return out;
            }
            self.dead = 0; // twice: the accent itself
            push(&mut out, spacing(c));
        } else if self.dead != 0 {
            let (joined, alone) = (compose(self.dead, c), spacing(self.dead));
            self.dead = 0;
            if joined != 0 {
                push(&mut out, joined);
            } else {
                if alone != 0 {
                    push(&mut out, alone);
                }
                if c != ' ' as u32 {
                    push(&mut out, c);
                }
            }
        } else {
            push(&mut out, c);
        }
        out
    }
}
