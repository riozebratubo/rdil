//! rdil's search engine (DIL's dil/search, dil_search.h): how well a typed needle matches a
//! name.
//!
//! The engine under a "type to find" box: a list of names (files, apps, commands, settings)
//! and what the user has typed so far, scored so the best match comes first. Pay for use: a
//! crate of its own, linked only by an app that names it.
//!
//! ```
//! use rdil_search::{Folded, Options, score};
//!
//! let opt = Options::files();
//! let mut hits = Vec::new(); // the letters matched, to highlight
//! let s = score(&Folded::new(b"notes.txt"), b"not", true, &opt, Some(&mut hits));
//! assert!(s > 0 && hits == [0, 1, 2]);
//! ```
//!
//! What it looks for, best first:
//!
//!   1. the needle held as written -- the whole name, then its start, then a word's start,
//!      then anywhere; earlier and in a shorter name is better;
//!   2. the needle's words each held somewhere, in any order ("studio visual"), when
//!      [`Options::words_any_order`];
//!   3. the needle's letters in order (`partial`: "vsc" in "Visual Studio Code"), letters
//!      side by side and at word starts counting most.
//!
//! A needle with * or ? is a pattern over the whole name when [`Options::wildcards`].
//! [`score`] is 0 for no match and higher for better; only scores of the same Options are
//! compared. [`find`] answers the cheaper question -- does it match at all, and where.
//!
//! The engine does not fold text. Case, accents and width are the caller's: every system has
//! its own idea of them, and an app usually has its names folded already. A name is handed
//! over as a [`Name`] (a struct of the app's own, or [`Folded`]), and the needle as a slice
//! of units folded the same way.
//!
//! Every rule and every weight is in [`Options`], so apps whose lists want different things
//! -- file names with extensions and patterns, a launcher's app names with words in any
//! order -- share the code and keep their order. Two sets are given: [`Options::files`] and
//! [`Options::launcher`].
//!
//! The scores are DIL's to the number: `tools/search-parity` compares the two engines.

use std::cell::Cell;

/// What a text is made of: bytes, UTF-16 units, code points. The name and the needle use the
/// same one, so any works that the app's folding gives.
pub trait Unit: Copy + Eq {
    /// Its number, for the letter mask and to know `*`, `?` and a space.
    fn code(self) -> u32;
}

impl Unit for u8 {
    #[inline]
    fn code(self) -> u32 {
        self.into()
    }
}
impl Unit for u16 {
    #[inline]
    fn code(self) -> u32 {
        self.into()
    }
}
impl Unit for u32 {
    #[inline]
    fn code(self) -> u32 {
        self
    }
}
impl Unit for char {
    #[inline]
    fn code(self) -> u32 {
        self.into()
    }
}

/// A name to search in. `at` and `word_start` are called in the inner loops: keep them
/// cheap and `#[inline]`.
pub trait Name {
    type Unit: Unit;
    /// How many units.
    fn size(&self) -> usize;
    /// Unit `i`, folded as the needle is.
    fn at(&self, i: usize) -> Self::Unit;
    /// A word starts at unit `i`.
    fn word_start(&self, i: usize) -> bool;
    /// Where the extension's dot is, `size()` for none (asked only with [`Options::stem`]).
    fn stem(&self) -> usize {
        self.size()
    }
    /// [`letter_mask`] of the folded name (asked only with [`Options::letter_mask`]). All
    /// ones refuses nothing.
    fn letters(&self) -> u64 {
        !0
    }
}

/// Which rules a search follows, and what each thing found is worth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    //-- which rules -------------------------------------------------------------------------
    /// `*` (any run of units, none too) and `?` (one unit) in the needle make it a pattern
    /// over the whole name, as "*.mp3": a full match or none.
    pub wildcards: bool,
    /// A needle with spaces whose words are each held somewhere in the name, in any order,
    /// matches (under the needle held as one piece, over its letters merely in order).
    pub words_any_order: bool,
    /// A needle of one unit counts only at the name's start or a word's: held anywhere, "a"
    /// matches nearly every name.
    pub one_letter_at_word: bool,
    /// Names end in an extension: the needle being the whole name but its extension counts
    /// as the whole name, and ending at the dot as ending at a word's end. [`Name::stem`]
    /// says where the dot is.
    pub stem: bool,
    /// [`Name::letters`] is given: a needle with a letter the name has not got is refused
    /// before the letters-in-order pass.
    pub letter_mask: bool,
    /// What an empty needle scores.
    pub empty_score: i32,

    //-- held as written ---------------------------------------------------------------------
    /// The needle is in the name, as written
    pub held: i32,
    /// ...at its start
    pub at_start: i32,
    /// ...and is all of it (on top of `at_start`)
    pub whole: i32,
    /// ...or at a word's start
    pub at_word: i32,
    /// ...and ends where a word (or the name) does
    pub ends_word: i32,
    /// Less for each unit before it,
    pub place_cost: i32,
    /// up to this many units.
    pub place_most: i32,
    /// Less one for each unit of the name beside it, up to this many.
    pub rest_most: i32,

    /// A pattern scores this, less the name's length (up to `pattern_len_most`), so the
    /// shorter name comes first.
    pub pattern: i32,
    pub pattern_len_most: i32,

    /// Words in any order: `words_base`, and up to `words_span` more by its weakest word's
    /// own score -- (weakest - `words_floor`) / `words_step`. Keep the range under what
    /// held-as-written can score, and the step over 0.
    pub words_base: i32,
    pub words_floor: i32,
    pub words_step: i32,
    pub words_span: i32,

    //-- letters in order --------------------------------------------------------------------
    /// Each letter found
    pub letter: i32,
    /// ...at a word's start
    pub letter_at_word: i32,
    /// ...right after the one before it
    pub letter_beside: i32,
    /// ...being the name's first unit
    pub letter_first: i32,
    /// Less for each unit skipped between two letters.
    pub gap_cost: i32,
    /// Less for each unit before the first letter,
    pub lead_cost: i32,
    /// up to this many.
    pub lead_most: i32,
    /// A needle of up to this many units must begin at a word's start ("np" scattered
    /// through "Snipping Tool" no more). 0: none must.
    pub strict_len: i32,
    /// The score is then the letters' sum + `order_add`, less 1 / `order_rest_div` of a
    /// point for each unit of the name beside the needle, up to `order_rest_most` units
    /// (0: none) -- and, with `order_bounded`, kept within `order_least` ..= `order_most`,
    /// so that it stays positive and under every held-as-written score however long the
    /// needle.
    pub order_add: i32,
    pub order_rest_most: i32,
    pub order_rest_div: i32,
    pub order_bounded: bool,
    pub order_least: i32,
    pub order_most: i32,
    /// Over a name longer than this the first way the letters are found is taken, not the
    /// best one (the best costs needle x name). 0: always the best.
    pub first_way_past: i32,
}

impl Options {
    /// No rule on, and the weights both sets start from.
    pub const fn new() -> Options {
        Options {
            wildcards: false,
            words_any_order: false,
            one_letter_at_word: false,
            stem: false,
            letter_mask: false,
            empty_score: 0,
            held: 10000,
            at_start: 1500,
            whole: 3000,
            at_word: 900,
            ends_word: 200,
            place_cost: 3,
            place_most: 200,
            rest_most: 300,
            pattern: 1000,
            pattern_len_most: 500,
            words_base: 9000,
            words_floor: 9100,
            words_step: 50,
            words_span: 99,
            letter: 10,
            letter_at_word: 15,
            letter_beside: 20,
            letter_first: 10,
            gap_cost: 1,
            lead_cost: 1,
            lead_most: 30,
            strict_len: 0,
            order_add: 0,
            order_rest_most: 100,
            order_rest_div: 4,
            order_bounded: false,
            order_least: 1,
            order_most: 8999,
            first_way_past: 512,
        }
    }

    /// File names: extensions, patterns, the best of every placing.
    pub const fn files() -> Options {
        Options { wildcards: true, stem: true, ..Options::new() }
    }

    /// A launcher's names (apps, commands): words in any order, a lone letter only at a
    /// word's start, short needles begun at one, and letters-in-order always under a needle
    /// held as written.
    pub const fn launcher() -> Options {
        Options {
            words_any_order: true,
            one_letter_at_word: true,
            letter_mask: true,
            empty_score: 1,
            at_start: 2000,
            whole: 2000,
            at_word: 1000,
            ends_word: 0,
            letter_first: 0,
            gap_cost: 2,
            lead_most: 20,
            strict_len: 2,
            order_add: 200,
            order_rest_most: 0,
            order_bounded: true,
            first_way_past: 0,
            ..Options::new()
        }
    }
}

impl Default for Options {
    fn default() -> Options {
        Options::new()
    }
}

/// The units a text has, roughly: a bit for each (several share one past a-z and 0-9). A
/// needle whose mask has a bit the name's lacks cannot be in it, even letter by letter. Of
/// folded text (lower case, for the a-z bits to be of use).
pub fn letter_mask<U: Unit>(text: &[U]) -> u64 {
    const A: u32 = 'a' as u32;
    const Z: u32 = 'z' as u32;
    const ZERO: u32 = '0' as u32;
    const NINE: u32 = '9' as u32;
    text.iter().fold(0, |m, u| {
        let bit = match u.code() {
            c @ A..=Z => c - A,
            c @ ZERO..=NINE => 26 + (c - ZERO),
            c => 36 + c % 28,
        };
        m | 1 << bit
    })
}

/// A name folded ahead of time, as an app that searches the same list at every key keeps it:
/// its units, where its words start, and its letters.
#[derive(Clone, Copy, Debug)]
pub struct Folded<'a, U> {
    pub text: &'a [U],
    /// a flag a unit; None: no word start known but the first
    pub starts: Option<&'a [bool]>,
    /// [`letter_mask`] of the text; all ones: not worked out, nothing refused by it
    pub mask: u64,
}

impl<'a, U: Unit> Folded<'a, U> {
    /// A text alone: no word start known but the first, no mask.
    pub fn new(text: &'a [U]) -> Self {
        Folded { text, starts: None, mask: !0 }
    }
}

impl<U: Unit> Name for Folded<'_, U> {
    type Unit = U;
    #[inline]
    fn size(&self) -> usize {
        self.text.len()
    }
    #[inline]
    fn at(&self, i: usize) -> U {
        self.text[i]
    }
    #[inline]
    fn word_start(&self, i: usize) -> bool {
        match self.starts {
            Some(s) => s.get(i).copied().unwrap_or(false),
            None => i == 0,
        }
    }
    #[inline]
    fn letters(&self) -> u64 {
        self.mask
    }
}

const NONE: i32 = i32::MIN / 4;
const STAR: u32 = '*' as u32;
const ANY: u32 = '?' as u32;
const SPACE: u32 = ' ' as u32;
/// "no letter before this one", in the way back
const NOWHERE: u32 = u32::MAX;

/// A count of units, as the weights are counted.
#[inline]
fn int(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

fn has_wild<U: Unit>(needle: &[U]) -> bool {
    needle.iter().any(|u| matches!(u.code(), STAR | ANY))
}

/// A pattern over the whole name. Classic one-star backtracking: on a miss after a star, the
/// star takes one more unit and the hits from there are dropped. The units written are the
/// hits; a name that does not match adds none.
fn glob<N: Name>(name: &N, needle: &[N::Unit], mut hits: Option<&mut Vec<usize>>) -> bool {
    let len = name.size();
    let had = hits.as_ref().map_or(0, |h| h.len());
    let (mut i, mut j) = (0, 0);
    // past the last star: the needle's place after it, the name's, and the hits by then
    let mut star: Option<(usize, usize, usize)> = None;
    while i < len {
        let want = needle.get(j).copied();
        match want {
            Some(u) if u.code() == STAR => {
                j += 1;
                star = Some((j, i, hits.as_ref().map_or(0, |h| h.len())));
            }
            Some(u) if u.code() == ANY || name.at(i) == u => {
                if u.code() != ANY
                    && let Some(h) = hits.as_deref_mut()
                {
                    h.push(i);
                }
                i += 1;
                j += 1;
            }
            _ => {
                let Some((after, mark, kept)) = star.as_mut() else {
                    if let Some(h) = hits {
                        h.truncate(had);
                    }
                    return false;
                };
                *mark += 1;
                i = *mark;
                j = *after;
                if let Some(h) = hits.as_deref_mut() {
                    h.truncate(*kept);
                }
            }
        }
    }
    let whole = needle[j..].iter().all(|u| u.code() == STAR);
    if !whole && let Some(h) = hits {
        h.truncate(had);
    }
    whole
}

/// The first way the needle's letters are found in order; false when they are not all there
/// (`hits` is then left with what was found so far).
fn first_way<N: Name>(name: &N, needle: &[N::Unit], mut hits: Option<&mut Vec<usize>>) -> bool {
    let mut left = needle.iter();
    let mut next = left.next();
    for i in 0..name.size() {
        let Some(&u) = next else { break };
        if name.at(i) == u {
            if let Some(h) = hits.as_deref_mut() {
                h.push(i);
            }
            next = left.next();
        }
    }
    next.is_none()
}

/// The name holds the needle at `s` (which leaves room for it).
#[inline]
fn holds_at<N: Name>(name: &N, needle: &[N::Unit], s: usize) -> bool {
    needle.iter().enumerate().all(|(k, &u)| name.at(s + k) == u)
}

/// Where a needle of `n` units can begin.
#[inline]
fn places(len: usize, n: usize) -> std::ops::Range<usize> {
    0..(len + 1).saturating_sub(n)
}

/// The needle held as written: the best score of every place it is held at (0: nowhere), and
/// that place.
fn held<N: Name>(name: &N, needle: &[N::Unit], o: &Options) -> (i32, usize) {
    let (len, n) = (name.size(), needle.len());
    let stem = if o.stem { name.stem() } else { len };
    let one = o.one_letter_at_word && n == 1;
    let mut best = (0, 0);
    for s in places(len, n) {
        if !holds_at(name, needle, s) {
            continue;
        }
        let ws = s > 0 && (o.at_word != 0 || one) && name.word_start(s);
        if one && s != 0 && !ws {
            continue;
        }
        let end = s + n;
        let mut sc = o.held;
        if s == 0 {
            sc += o.at_start;
            if n == len || n == stem {
                sc += o.whole;
            }
        } else if ws {
            sc += o.at_word;
        }
        if o.ends_word != 0 && (end == len || end == stem || name.word_start(end)) {
            sc += o.ends_word;
        }
        sc -= int(s).min(o.place_most) * o.place_cost;
        sc -= int(len - n).min(o.rest_most);
        if sc > best.0 {
            best = (sc, s);
        }
    }
    best
}

/// Several words, each held as written somewhere, in any order: scored by its weakest word.
/// None when one is not there, or there is none.
fn words<N: Name>(name: &N, needle: &[N::Unit], o: &Options) -> Option<i32> {
    let mut weakest = i32::MAX;
    let mut any = false;
    for word in needle.split(|u| u.code() == SPACE).filter(|w| !w.is_empty()) {
        let (w, _) = held(name, word, o);
        // A word of one letter counts only at the start of one of the name's words: over
        // o.held is the name's start or a word's.
        if w <= 0 || (word.len() == 1 && w <= o.held) {
            return None;
        }
        weakest = weakest.min(w);
        any = true;
    }
    any.then(|| o.words_base + ((weakest - o.words_floor) / o.words_step).min(o.words_span).max(0))
}

/// The tables of [`best_way`], kept between names.
#[derive(Default)]
struct Tables {
    rows: Vec<i32>,
    from: Vec<u32>,
}

thread_local! {
    // Kept per thread between names: a list of 100,000 is scored at every key. Taken out
    // while in use, so that a Name which searches in turn finds an empty one, not a
    // borrowed one.
    static TABLES: Cell<Tables> = const { Cell::new(Tables { rows: Vec::new(), from: Vec::new() }) };
}

/// The best way to pick the needle's letters in order: side by side and at word starts count
/// most, each unit skipped a little against -- the best placing, not the leftmost. A dynamic
/// program: row k holds, for each unit i of the name, the best score with the needle's
/// letter k at i (NONE: it cannot be there). Two rows are enough for the score; the whole
/// table, and the way back through it, only when the letters are wanted. NONE when they are
/// not all there. The needle is not empty, nor longer than the name.
fn best_way<N: Name>(name: &N, needle: &[N::Unit], o: &Options, hits: Option<&mut Vec<usize>>) -> i32 {
    let (len, n) = (name.size(), needle.len());
    let strict = int(n) <= o.strict_len;
    let all = hits.is_some();
    let mut t = TABLES.take();
    t.rows.clear();
    let depth = if all { n } else { 2 };
    t.rows.resize(depth * len, NONE);
    t.from.clear();
    if all {
        t.from.resize(n * len, NOWHERE);
    }
    for (k, &u) in needle.iter().enumerate() {
        // Its row, and the one before it (of the first letter, never looked at).
        let (prev, cur): (&[i32], &mut [i32]) = if all {
            let (done, rest) = t.rows.split_at_mut(k * len);
            (&done[k.saturating_sub(1) * len..], &mut rest[..len])
        } else {
            let (even, odd) = t.rows.split_at_mut(len);
            if k % 2 == 0 { (odd, even) } else { (even, odd) }
        };
        let mut from = if all { Some(&mut t.from[k * len..][..len]) } else { None };
        // The best of prev[j] + gap_cost * j for j <= i - 2: a step from j to i over a gap
        // scores prev[j] - gap_cost * (i - j - 1).
        let (mut run, mut run_at) = (NONE, NOWHERE);
        for (i, cell) in cur.iter_mut().enumerate() {
            if k > 0 && i >= 2 {
                let j = i - 2;
                let v = prev[j];
                if v > NONE && v + o.gap_cost * j as i32 > run {
                    run = v + o.gap_cost * j as i32;
                    run_at = j as u32;
                }
            }
            *cell = NONE;
            if name.at(i) != u {
                continue;
            }
            let ws = name.word_start(i);
            let mut here = o.letter;
            if ws {
                here += o.letter_at_word;
            }
            if i == 0 {
                here += o.letter_first;
            }
            let (mut v, mut at) = (NONE, NOWHERE);
            if k == 0 {
                if !strict || ws {
                    v = here - o.lead_cost * int(i).min(o.lead_most);
                }
            } else if i >= 1 {
                if prev[i - 1] > NONE {
                    v = prev[i - 1] + here + o.letter_beside;
                    at = (i - 1) as u32;
                }
                if run > NONE {
                    let over = run - o.gap_cost * (i - 1) as i32 + here;
                    if over > v {
                        v = over;
                        at = run_at;
                    }
                }
            }
            *cell = v;
            if let Some(f) = from.as_deref_mut() {
                f[i] = at;
            }
        }
    }
    let last = (n - 1) % depth * len;
    let (mut top, mut end) = (NONE, 0);
    for (i, &v) in t.rows[last..][..len].iter().enumerate() {
        if v > top {
            top = v;
            end = i;
        }
    }
    if top > NONE
        && let Some(h) = hits
    {
        h.resize(n, 0);
        for k in (0..n).rev() {
            h[k] = end;
            end = t.from[k * len + end] as usize; // (the first letter's is NOWHERE, and not used)
        }
    }
    TABLES.set(t);
    top
}

/// How well `name` matches `needle` (folded as the name's units are): 0 for no match, higher
/// for better. `partial`: the needle's letters in order count too. `hits`, when given, is
/// emptied and gets the index of each unit of the name the best match is made of (none for
/// words in any order).
pub fn score<N: Name>(name: &N, needle: &[N::Unit], partial: bool, o: &Options, mut hits: Option<&mut Vec<usize>>) -> i32 {
    if let Some(h) = hits.as_deref_mut() {
        h.clear();
    }
    if needle.is_empty() {
        return o.empty_score;
    }
    let (len, n) = (name.size(), needle.len());
    if o.wildcards && has_wild(needle) {
        return if glob(name, needle, hits) { o.pattern - int(len).min(o.pattern_len_most) } else { 0 };
    }
    let (best, at) = held(name, needle, o);
    if best > 0 {
        if let Some(h) = hits {
            h.extend(at..at + n);
        }
        return best;
    }
    if o.words_any_order
        && needle.iter().any(|u| u.code() == SPACE)
        && let Some(sc) = words(name, needle, o)
    {
        return sc;
    }
    if !partial || n > len {
        return 0;
    }
    if o.letter_mask && letter_mask(needle) & !name.letters() != 0 {
        return 0; // a letter the name has not got
    }
    // Its letters in order. Over a long name, the first way found.
    if o.first_way_past > 0 && int(len) > o.first_way_past {
        let mut own = Vec::new();
        let way = hits.unwrap_or(&mut own);
        if !first_way(name, needle, Some(way)) {
            way.clear();
            return 0;
        }
        let mut sc = 0;
        for (q, &i) in way.iter().enumerate() {
            sc += o.letter;
            if name.word_start(i) {
                sc += o.letter_at_word;
            }
            if q > 0 && i == way[q - 1] + 1 {
                sc += o.letter_beside;
            }
        }
        return sc;
    }
    let top = best_way(name, needle, o, hits);
    if top <= NONE {
        return 0;
    }
    let mut sc = top + o.order_add;
    if o.order_rest_most > 0 {
        sc -= int(len - n).min(o.order_rest_most) / o.order_rest_div;
    }
    if o.order_bounded {
        sc = sc.min(o.order_most).max(o.order_least);
    }
    sc
}

/// Whether `name` matches `needle` at all, cheaply: 2 when it holds it as written (at `*at`,
/// its first place) or, with [`Options::wildcards`], as a pattern; 1 when `partial` and it
/// holds its letters in order; 0 otherwise. An empty needle is 2. `hits`, when given (empty),
/// gets the index of each unit matched, the first way they are found.
pub fn find<N: Name>(name: &N, needle: &[N::Unit], partial: bool, o: &Options, at: Option<&mut usize>, mut hits: Option<&mut Vec<usize>>) -> i32 {
    if needle.is_empty() {
        return 2;
    }
    if o.wildcards && has_wild(needle) {
        if glob(name, needle, hits.as_deref_mut()) {
            if let Some(at) = at {
                *at = hits.and_then(|h| h.first().copied()).unwrap_or(0);
            }
            return 2;
        }
        if let Some(h) = hits {
            h.clear();
        }
        return 0;
    }
    if let Some(s) = places(name.size(), needle.len()).find(|&s| holds_at(name, needle, s)) {
        if let Some(at) = at {
            *at = s;
        }
        if let Some(h) = hits {
            h.extend(s..s + needle.len());
        }
        return 2;
    }
    if !partial {
        return 0;
    }
    if first_way(name, needle, hits.as_deref_mut()) {
        return 1;
    }
    if let Some(h) = hits {
        h.clear();
    }
    0
}
