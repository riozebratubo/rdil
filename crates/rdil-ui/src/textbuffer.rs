//! What an editor edits (dil_textbuffer.cpp): the code points, the cursor and the
//! selection's other end, and the steps undo goes back through.
//!
//! DIL's `std::u32string` is a `Vec<u32>` here, which is what the font system's editing
//! calls take. Every position counts code points.

use rdil_text::unicode;
use std::cell::Cell;

/// A string as code points (DIL's utf32_of()).
pub fn utf32_of(s: &str) -> Vec<u32> {
    s.chars().map(u32::from).collect()
}

/// Code points back as a string. A surrogate or what is past Unicode is U+FFFD.
pub fn utf8_of(s: &[u32]) -> String {
    s.iter().map(|&c| char::from_u32(c).unwrap_or('\u{FFFD}')).collect()
}

fn word_char(c: u32) -> bool {
    if c < 0x80 {
        let b = c as u8;
        return b == b'_' || b.is_ascii_alphanumeric();
    }
    if c < 0xC0 || c == 0xD7 || c == 0xF7 {
        return false;
    }
    // Everything else from Latin-1 up is a letter or a mark of some script -- except the
    // blocks that are only punctuation and symbols: a smart quote, an em dash, an
    // ellipsis, an arrow, a CJK full stop or an emoji next to a word is not part of it for
    // Ctrl+Left, Ctrl+Backspace or a double click (words break at them too).
    // The undertie and character tie connect letters as an underscore does.
    if c == 0x203F || c == 0x2040 || c == 0x2054 {
        return true;
    }
    !matches!(c,
        0x2000..=0x206F      // general punctuation (spaces, dashes, quotes, bullets)
        | 0x20A0..=0x20CF    // currency
        | 0x2190..=0x23FF    // arrows, mathematical operators, technical
        | 0x2500..=0x27BF    // box, shapes, symbols, dingbats
        | 0x2900..=0x2BFF    // supplemental arrows, math, misc symbols
        | 0x2E00..=0x2E7F    // supplemental punctuation
        | 0x3000..=0x3004 | 0x3008..=0x3020 | 0x3030
        | 0x303D..=0x303F    // CJK symbols and punctuation (not 々 〆 〇)
        | 0xFE30..=0xFE6F    // CJK compatibility forms, small form variants
        | 0xFF01..=0xFF0F | 0xFF1A..=0xFF20 | 0xFF3B..=0xFF40
        | 0xFF5B..=0xFF65    // full- and halfwidth punctuation
        | 0x1F000..=0x1FAFF) // emoji and pictographs
}

/// The invisible characters that bind what is beside them: the zero width (non-)joiner,
/// the bidi marks and embeddings, the word joiner, a variation selector. Unicode's word
/// rules attach them to the character before them, and so do these.
fn joiner(c: u32) -> bool {
    matches!(c, 0x200C..=0x200F | 0x202A..=0x202E | 0x2060..=0x206F | 0xFE00..=0xFE0F)
}

/// Whether `t[i]` is part of a word: its own kind, or a joiner's the character before has.
/// A run of more than a few joiners is no text anyone wrote, and is not looked through.
fn wordy(t: &[u32], i: usize) -> bool {
    if !joiner(t[i]) {
        return word_char(t[i]);
    }
    const LOOK: usize = 8;
    if let Some(&c) = t[..i].iter().rev().take(LOOK).find(|&&c| !joiner(c)) {
        return word_char(c);
    }
    t[i + 1..].iter().take(LOOK).find(|&&c| !joiner(c)).is_some_and(|&c| word_char(c))
}

/// White space, as Unicode has it: what a step by words goes over without
/// stopping.
fn space_char(c: u32) -> bool {
    matches!(c, 0x20 | 0x09..=0x0D | 0x85 | 0xA0 | 0x1680 | 0x2000..=0x200A | 0x2028 | 0x2029 | 0x202F | 0x205F | 0x3000)
}

/// What a step by words tells apart: white space, a run of punctuation and
/// symbols, a word -- and a line break, which is a stop by itself.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Space,
    Mark,
    Word,
    Break,
}

fn kind(t: &[u32], i: usize) -> Kind {
    if t[i] == u32::from('\n') {
        Kind::Break
    } else if wordy(t, i) {
        Kind::Word
    } else if space_char(t[i]) {
        Kind::Space
    } else {
        Kind::Mark
    }
}

/// Undo remembers this many steps; the oldest go first.
const UNDO_STEPS: usize = 100;

#[derive(Clone, Copy, Debug, Default)]
struct Change {
    any: bool,
    whole: bool,
    head: usize,
    tail: usize,
    old_n: usize,
}

/// One edit, as what it changed rather than a copy of the whole text. `removed` was at
/// `at` and `inserted` took its place; the cursor and anchor are the ones from before.
#[derive(Clone, Debug)]
struct Step {
    at: usize,
    removed: Vec<u32>,
    inserted: Vec<u32>,
    cursor: usize,
    anchor: usize,
}

#[derive(Clone, Debug, Default)]
pub struct TextBuffer {
    text: Vec<u32>,
    cursor: usize,
    anchor: usize,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// the last step was typing, and may grow
    typing: bool,
    /// what changed since each of two readers last asked
    change: [Cell<Change>; 2],
}

impl TextBuffer {
    pub fn text(&self) -> &[u32] {
        &self.text
    }
    pub fn size(&self) -> i32 {
        self.text.len() as i32
    }
    pub fn cursor(&self) -> i32 {
        self.cursor as i32
    }
    pub fn anchor(&self) -> i32 {
        self.anchor as i32
    }
    pub fn sel_start(&self) -> i32 {
        self.cursor.min(self.anchor) as i32
    }
    pub fn sel_end(&self) -> i32 {
        self.cursor.max(self.anchor) as i32
    }
    pub fn has_selection(&self) -> bool {
        self.cursor != self.anchor
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    fn clamp(&self, p: i32) -> usize {
        (p.max(0) as usize).min(self.text.len())
    }

    /// What the text has kept since `who` (0 or 1, two readers) last asked: so many
    /// characters from its start and so many from its end are the ones that were there, of
    /// a text that was `old_n` long. None when it cannot say (reset()).
    pub fn take_change(&self, who: usize) -> Option<(usize, usize, usize)> {
        let c = self.change[who].take();
        if c.whole {
            return None;
        }
        let n = self.text.len();
        let (head, tail, old_n) = if c.any { (c.head, c.tail, c.old_n) } else { (n, 0, n) };
        (head + tail <= old_n && head + tail <= n).then_some((head, tail, old_n))
    }

    /// Before `text` is changed.
    fn note_change(&mut self, at: usize, removed: usize) {
        let n = self.text.len();
        let tail = n - (at + removed);
        for cell in &self.change {
            let mut c = cell.get();
            if !c.any {
                c = Change { any: true, whole: c.whole, head: at, tail, old_n: n };
            } else {
                // two edits: what both left alone
                c.head = c.head.min(at);
                c.tail = c.tail.min(tail);
            }
            cell.set(c);
        }
    }

    /// Everything replaced, as a binding does: the cursor at the end, nothing selected, and
    /// nothing to undo.
    pub fn reset(&mut self, t: Vec<u32>) {
        for c in &self.change {
            c.set(Change { any: true, whole: true, ..c.get() });
        }
        self.text = t;
        self.cursor = self.text.len();
        self.anchor = self.cursor;
        self.undo.clear();
        self.redo.clear();
        self.typing = false;
    }

    /// The cursor to `pos`. With `extend` the selection's other end stays where it is.
    pub fn move_to(&mut self, pos: i32, extend: bool) {
        self.cursor = self.clamp(pos);
        if !extend {
            self.anchor = self.cursor;
        }
        self.typing = false;
    }

    /// The selection from `from` to `to`: the cursor at `to`.
    pub fn select(&mut self, from: i32, to: i32) {
        self.anchor = self.clamp(from);
        self.cursor = self.clamp(to);
        self.typing = false;
    }

    /// `[from, to)` becomes `with`, the cursor after it and nothing selected; what was
    /// there is kept for undo. `typing` grows the previous step when that was typing too
    /// and ended where this starts, so undo takes back a word rather than a letter.
    pub fn replace(&mut self, from: i32, to: i32, with: &[u32], typing: bool) {
        let from = self.clamp(from);
        let to = self.clamp(to).max(from);
        let grow = typing && self.typing && from == to && from == self.cursor && !self.has_selection() && self.undo.last().is_some_and(|s| from == s.at + s.inserted.len());
        match self.undo.last_mut() {
            Some(last) if grow => last.inserted.extend_from_slice(with),
            _ => {
                self.undo.push(Step { at: from, removed: self.text[from..to].to_vec(), inserted: with.to_vec(), cursor: self.cursor, anchor: self.anchor });
                if self.undo.len() > UNDO_STEPS {
                    self.undo.remove(0);
                }
            }
        }
        self.redo.clear();
        self.note_change(from, to - from);
        self.text.splice(from..to, with.iter().copied());
        self.cursor = from + with.len();
        self.anchor = self.cursor;
        self.typing = typing;
    }

    pub fn undo(&mut self) -> bool {
        let Some(s) = self.undo.pop() else { return false };
        self.note_change(s.at, s.inserted.len());
        self.text.splice(s.at..s.at + s.inserted.len(), s.removed.iter().copied());
        self.cursor = s.cursor.min(self.text.len());
        self.anchor = s.anchor.min(self.text.len());
        self.redo.push(s);
        self.typing = false;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(s) = self.redo.pop() else { return false };
        self.note_change(s.at, s.removed.len());
        self.text.splice(s.at..s.at + s.removed.len(), s.inserted.iter().copied());
        self.cursor = s.at + s.inserted.len();
        self.anchor = self.cursor;
        self.undo.push(s);
        self.typing = false;
        true
    }

    // ---- words and graphemes ----

    /// Where Ctrl+Left goes from `pos`: back to the start of the word or the run
    /// of punctuation before it; spaces are gone over and a line break is a stop.
    pub fn word_before(&self, pos: i32) -> i32 {
        let t = &self.text;
        let mut p = self.clamp(pos);
        if p > 0 && kind(t, p - 1) == Kind::Break {
            return p as i32 - 1;
        }
        while p > 0 && kind(t, p - 1) == Kind::Space {
            p -= 1;
        }
        if p == 0 || kind(t, p - 1) == Kind::Break {
            return p as i32;
        }
        let k = kind(t, p - 1);
        while p > 0 && kind(t, p - 1) == k {
            p -= 1;
        }
        p as i32
    }

    /// Where Ctrl+Right goes: over the run the position is in, then over the spaces after
    /// it -- the start of what comes next.
    pub fn word_after(&self, pos: i32) -> i32 {
        let t = &self.text;
        let n = t.len();
        let mut p = self.clamp(pos);
        if p < n && kind(t, p) == Kind::Break {
            return p as i32 + 1;
        }
        if p < n && kind(t, p) != Kind::Space {
            let k = kind(t, p);
            while p < n && kind(t, p) == k {
                p += 1;
            }
        }
        while p < n && kind(t, p) == Kind::Space {
            p += 1;
        }
        p as i32
    }

    /// The end of the word at or after `pos`: where Option+Right goes on a Mac.
    pub fn word_end(&self, pos: i32) -> i32 {
        let t = &self.text;
        let mut p = self.clamp(pos);
        while p < t.len() && !wordy(t, p) {
            p += 1;
        }
        while p < t.len() && wordy(t, p) {
            p += 1;
        }
        p as i32
    }

    /// The word around a position: a run of letters, digits and underscores, or the one
    /// other character there.
    pub fn word_at(&self, pos: i32) -> (i32, i32) {
        let t = &self.text;
        let n = t.len();
        let pos = self.clamp(pos);
        let here = pos < n && wordy(t, pos);
        let before = pos > 0 && wordy(t, pos - 1);
        if !here && !before {
            return (pos as i32, (pos + 1).min(n) as i32);
        }
        let mut from = if here { pos } else { pos - 1 };
        let mut to = from;
        while from > 0 && wordy(t, from - 1) {
            from -= 1;
        }
        while to < n && wordy(t, to) {
            to += 1;
        }
        (from as i32, to as i32)
    }

    /// The paragraph around `p`, as chars, and where it starts: a line break is always a
    /// grapheme boundary, so a cluster is found without reading the whole text.
    fn around(&self, p: usize) -> (usize, Vec<char>) {
        let nl = u32::from('\n');
        let start = self.text[..p].iter().rposition(|&c| c == nl).map_or(0, |i| i + 1);
        let end = self.text[p..].iter().position(|&c| c == nl).map_or(self.text.len(), |i| p + i);
        (start, self.text[start..end].iter().map(|&c| char::from_u32(c).unwrap_or('\u{FFFD}')).collect())
    }

    /// Where Left goes: a whole grapheme cluster (UAX #29) back.
    pub fn grapheme_before(&self, pos: i32) -> i32 {
        let p = self.clamp(pos);
        if p == 0 {
            return 0;
        }
        if self.text[p - 1] == u32::from('\n') {
            return p as i32 - 1;
        }
        let (start, s) = self.around(p);
        (start + unicode::grapheme_start_before(&s, p - start)) as i32
    }

    /// Where Right goes, and how far Delete reaches.
    pub fn grapheme_after(&self, pos: i32) -> i32 {
        let p = self.clamp(pos);
        if p >= self.text.len() {
            return p as i32;
        }
        if self.text[p] == u32::from('\n') {
            return p as i32 + 1;
        }
        let (start, s) = self.around(p);
        (start + unicode::grapheme_end_chars(&s, p - start)) as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buf(s: &str) -> TextBuffer {
        let mut b = TextBuffer::default();
        b.reset(utf32_of(s));
        b
    }

    #[test]
    fn words_stop_at_punctuation_and_breaks() {
        let b = buf("one two...\nthree");
        assert_eq!(b.word_before(b.size()), 11);
        assert_eq!(b.word_before(11), 10);
        assert_eq!(b.word_before(10), 7);
        assert_eq!(b.word_before(7), 4);
        assert_eq!(b.word_after(0), 4);
        assert_eq!(b.word_after(4), 7);
        assert_eq!(b.word_after(7), 10);
        assert_eq!(b.word_after(10), 11);
        assert_eq!(b.word_end(3), 7);
        assert_eq!(b.word_at(5), (4, 7));
        assert_eq!(b.word_at(7), (4, 7));
        assert_eq!(b.word_at(8), (8, 9));
    }

    #[test]
    fn a_grapheme_is_one_step() {
        // a flag (two regional indicators), then e with a combining acute, then CR-free break
        let b = buf("\u{1F1E7}\u{1F1F7}e\u{301}\nx");
        assert_eq!(b.grapheme_after(0), 2);
        assert_eq!(b.grapheme_after(2), 4);
        assert_eq!(b.grapheme_after(4), 5);
        assert_eq!(b.grapheme_before(5), 4);
        assert_eq!(b.grapheme_before(4), 2);
        assert_eq!(b.grapheme_before(2), 0);
    }

    #[test]
    fn typing_is_undone_as_one_step() {
        let mut b = buf("");
        for c in "abc".chars() {
            let at = b.cursor();
            b.replace(at, at, &[u32::from(c)], true);
        }
        b.move_to(1, false);
        b.replace(1, 1, &utf32_of("X"), true);
        assert_eq!(utf8_of(b.text()), "aXbc");
        assert!(b.undo());
        assert_eq!((utf8_of(b.text()), b.cursor()), ("abc".to_string(), 1));
        assert!(b.undo());
        assert_eq!(utf8_of(b.text()), "");
        assert!(!b.undo());
        assert!(b.redo());
        assert_eq!((utf8_of(b.text()), b.cursor()), ("abc".to_string(), 3));
    }

    #[test]
    fn changes_are_what_every_edit_left_alone() {
        let mut b = buf("hello world");
        assert_eq!(b.take_change(0), None);
        assert_eq!(b.take_change(0), Some((11, 0, 11)));
        b.replace(1, 2, &utf32_of("EE"), false);
        b.replace(8, 9, &[], false);
        assert_eq!(b.take_change(0), Some((1, 3, 11)));
    }
}
