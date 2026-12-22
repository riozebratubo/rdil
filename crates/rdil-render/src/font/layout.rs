//! Laying text out (dil_font.cpp's lay_out and what it is made of): paragraphs split on
//! newlines, each broken into lines by the wrap rule, then the last visible line elided
//! when it has to be. Everything is byte offsets into the caller's text.
//!
//! A paragraph that needs the complex path (bidi, shaping, emoji: `cx`, opt-in) is handed
//! to it whole. Hyphenation is the `hyphenation` feature (DIL_TEXT_HYPHEN).

use super::{FaceId, Fonts, cx, embolden_by, utf8_next, with};
use rdil_text::hyphen::Patterns;
use rdil_text::ucase;

/// How a line that does not fit is broken.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Wrap {
    /// one line, however long
    #[default]
    None,
    /// between words, and mid-word only when one word cannot fit
    Word,
    /// between any two characters
    Anywhere,
    /// Text.Wrap: words first, anywhere when a word is too long
    WordOrAny,
}

/// Where the ellipsis goes when the text does not fit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Elide {
    #[default]
    None,
    Left,
    Right,
    Middle,
    MiddleStart,
    MiddleEnd,
}

/// The share of the room left of the ellipsis that goes to the text before it.
pub fn elide_head_share(e: Elide) -> f32 {
    match e {
        Elide::MiddleStart => 0.25,
        Elide::MiddleEnd => 0.75,
        _ => 0.5,
    }
}

pub const UNDERLINE: u8 = 1;
pub const STRIKE_OUT: u8 = 2;

/// A run of the text with one look. `face` none and `px` 0 mean "the style's".
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Span {
    pub from: usize,
    pub to: usize,
    pub face: FaceId,
    pub px: f32,
    pub col: u32,
    pub has_col: bool,
    /// fake_bold / fake_italic below apply
    pub has_style: bool,
    pub fake_bold: i32,
    pub fake_italic: bool,
    /// UNDERLINE | STRIKE_OUT
    pub deco: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    pub face: FaceId,
    pub px: f32,
    pub fake_bold: i32,
    pub fake_italic: bool,
    /// what one line advances by; 0 is the face's line height
    pub line_height: f32,
    /// complex text: 0 the first strong character decides, 1 left to right, 2 right to left
    pub dir: u8,
    pub rtl_default: bool,
    /// BCP 47 tag the shaper is told; empty: the active language
    pub lang: String,
    pub hyphenate: bool,
    /// empty: `lang`
    pub hyph_lang: String,
    /// distance-field glyphs, once enable_sdf() was called
    pub sdf: bool,
    /// drawn from exactly the x given rather than the whole pixel at or before it
    pub exact_x: bool,
    /// a tab moves to the next stop, 80 dp apart; off, it is a blank as wide as a space
    pub tab_stops: bool,
    pub letter_spacing: f32,
    pub word_spacing: f32,
    pub small_caps: bool,
    /// what each space is widened by besides any justification
    pub space_extra: f32,
}

impl Default for Style {
    fn default() -> Style {
        Style {
            face: FaceId::NONE,
            px: 0.0,
            fake_bold: 0,
            fake_italic: false,
            line_height: 0.0,
            dir: 0,
            rtl_default: false,
            lang: String::new(),
            hyphenate: false,
            hyph_lang: String::new(),
            sdf: false,
            exact_x: false,
            tab_stops: true,
            letter_spacing: 0.0,
            word_spacing: 0.0,
            small_caps: false,
            space_extra: 0.0,
        }
    }
}

impl Style {
    pub fn new(face: FaceId, px: f32) -> Style {
        Style { face, px, ..Style::default() }
    }
}

/// One laid-out line. `from`..`to` is what is drawn; a middle elide draws `from2`..`to2`
/// after the ellipsis as well.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Line {
    pub from: usize,
    pub to: usize,
    pub from2: usize,
    pub to2: usize,
    pub width: f32,
    /// 0 none, 1 before the first run, 2 between the runs, 3 after
    pub ellipsis: u8,
    /// a complex line: its glyphs and clusters in the layout
    pub g_from: u32,
    pub g_to: u32,
    pub c_from: u32,
    pub c_to: u32,
    pub rtl: bool,
    pub cx: bool,
    /// the line ends in a hyphen the text does not have
    pub hyphen: bool,
    /// its box: `top` from the layout's top, `base` its baseline from its own top, `h`
    pub top: f32,
    pub base: f32,
    pub h: f32,
}

impl Line {
    /// Whether it is one of complex text: never, and the optimizer knows it, without the
    /// feature.
    #[inline(always)]
    pub fn complex(&self) -> bool {
        cx::BIDI && self.cx
    }
}

/// One glyph of a complex line, where it is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlacedGlyph {
    pub face: FaceId,
    pub gid: u32,
    pub x: f32,
    pub y: f32,
    pub px: f32,
    pub asc: f32,
    pub below: f32,
    pub byte: u32,
    pub bold: u8,
    pub slant: bool,
    pub blank: bool,
}

/// One cluster as it sits on a complex line, in drawing order.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cluster {
    pub byte_from: u32,
    pub byte_to: u32,
    pub x0: f32,
    pub x1: f32,
    pub rtl: bool,
    pub level: u8,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub lines: Vec<Line>,
    pub w: f32,
    pub h: f32,
    pub glyphs: Vec<PlacedGlyph>,
    pub clusters: Vec<Cluster>,
    /// something was left out: Text.truncated
    pub truncated: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Measured {
    pub w: f32,
    pub h: f32,
    pub lines: i32,
}

pub(crate) const ELLIPSIS: u32 = 0x2026;
/// DIL_TEXT_HYPHEN: words broken with a hyphen, the soft hyphen honoured.
pub(crate) const HYPHEN: bool = cfg!(feature = "hyphenation");
/// Font.SmallCaps: a lowercase letter is its capital at this much of the size.
const SMALL_CAPS: f32 = 0.7;

/// The spans a call is working with, and whether they are in order and none over another
/// (rich text's are): the span over a byte is then found by halving. DIL's OrderedSpans.
#[derive(Clone, Copy)]
pub(crate) struct Spans<'a> {
    pub s: &'a [Span],
    ordered: bool,
}

impl<'a> Spans<'a> {
    pub fn new(s: &'a [Span]) -> Spans<'a> {
        let mut ordered = s.len() > 8;
        let mut i = 0;
        while ordered && i < s.len() {
            ordered = s[i].from <= s[i].to && (i == 0 || s[i - 1].to <= s[i].from);
            i += 1;
        }
        Spans { s, ordered }
    }

    /// The first span over `byte` (or -1), and `next`: the first span that ends after
    /// `byte` (n when none does), or -1 when the spans are in no order that says.
    pub fn at(&self, byte: usize) -> (i32, i32) {
        let n = self.s.len();
        if self.ordered {
            let (mut lo, mut hi) = (0, n);
            while lo < hi {
                let mid = lo + (hi - lo) / 2;
                if self.s[mid].to > byte {
                    hi = mid;
                } else {
                    lo = mid + 1;
                }
            }
            return (if lo < n && self.s[lo].from <= byte { lo as i32 } else { -1 }, lo as i32);
        }
        (self.s.iter().position(|s| byte >= s.from && byte < s.to).map_or(-1, |i| i as i32), -1)
    }

    pub fn deco_at(&self, byte: usize) -> u8 {
        let (i, _) = self.at(byte);
        if i >= 0 { self.s[i as usize].deco } else { 0 }
    }

    pub fn colour_at(&self, byte: usize, base: u32) -> u32 {
        let (i, _) = self.at(byte);
        if i >= 0 && self.s[i as usize].has_col { self.s[i as usize].col } else { base }
    }
}

/// What a byte of the text is drawn with: the style, and the span over it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Resolved {
    pub face: FaceId,
    pub px: f32,
    /// 0 none, 1 medium, 2 bold
    pub bold: i32,
    pub slant: bool,
    pub sdf: bool,
    pub tab_stops: bool,
    pub letter: f32,
    pub word: f32,
    pub small_caps: bool,
}

impl Default for Resolved {
    fn default() -> Resolved {
        Resolved { face: FaceId::NONE, px: 0.0, bold: 0, slant: false, sdf: false, tab_stops: true, letter: 0.0, word: 0.0, small_caps: false }
    }
}

pub(crate) fn resolve(st: &Style, spans: &Spans, at: usize) -> Resolved {
    let mut r = Resolved { face: st.face, px: st.px, bold: st.fake_bold, slant: st.fake_italic, sdf: st.sdf, tab_stops: st.tab_stops, letter: st.letter_spacing, word: st.word_spacing, small_caps: st.small_caps };
    let (i, _) = spans.at(at);
    if i >= 0 {
        let sp = &spans.s[i as usize];
        if sp.face.is_some() {
            r.face = sp.face;
        }
        if sp.px > 0.0 {
            r.px = sp.px;
        }
        if sp.has_style {
            r.bold = sp.fake_bold;
            r.slant = sp.fake_italic;
        }
    }
    r
}

/// `r` and `cp` as small capitals draw them: a lowercase letter becomes its capital, in a
/// style that much smaller.
pub(crate) fn small_cap(r: &mut Resolved, cp: &mut u32) -> bool {
    if !r.small_caps || *cp < 0x61 {
        return false;
    }
    let up = ucase::to_upper(*cp);
    if up == *cp {
        return false;
    }
    *cp = up;
    r.px *= SMALL_CAPS;
    true
}

fn is_blank(c: u32) -> bool {
    c == 0x20 || c == 9 || c == 0x3000
}
/// A hard line break inside a paragraph (UAX #14's BK and NL, but '\n').
fn is_hard_break(c: u32) -> bool {
    c == 0x2028 || c == 0x2029 || c == 0x0B || c == 0x0C || c == 0x85
}

/// A walk along a line, which kerns each code point to the one before it.
#[derive(Clone, Copy, Default)]
pub(crate) struct Pen {
    face: FaceId,
    px: f32,
    pub prev: u32,
    /// how far go() has moved since the walk began, for tabs
    pub x: f32,
}

const BRK_NONE: u8 = 0;
const BRK_MANDATORY: u8 = 2;

impl Fonts {
    /// What one code point takes in this style: its advance, the smear of a thickened
    /// glyph, the letter spacing, and on a space the word spacing.
    pub(crate) fn glyph_advance(&mut self, r_: &Resolved, mut cp: u32) -> f32 {
        if HYPHEN && cp == 0xAD {
            return 0.0; // a soft hyphen takes room only where a line breaks at it
        }
        let spacing = r_.letter + if cp == 0x20 || cp == 0xA0 { r_.word } else { 0.0 };
        if cp == 9 {
            cp = 0x20;
        }
        let mut r = *r_;
        small_cap(&mut r, &mut cp);
        self.advance(r.face, cp, r.px) + if r.bold != 0 { embolden_by(r.px, r.bold) } else { 0.0 } + spacing
    }

    /// Where a tab moves to: the next stop past `x`, 80 dp apart from the line's start.
    fn tab_advance(&self, x: f32) -> f32 {
        let stop = 80.0 * self.frame_scale;
        ((x / stop).floor() + 1.0) * stop - x
    }

    /// What `b` moves by after `a`: their kerning, when one face and size draw both.
    pub(crate) fn pair_kern(&mut self, fa: FaceId, pa: f32, a: u32, fb: FaceId, pb: f32, b: u32) -> f32 {
        if !self.kerning || fa != fb || pa != pb || self.face(fa).is_none_or(|f| f.kern_src == 0) {
            return 0.0;
        }
        if let Some(k) = self.ascii_kern_known(fa, a, b) {
            return if k != 0 { k as f32 * self.scale_for(fa, pa) } else { 0.0 };
        }
        self.kern(fa, a, b, pa)
    }

    /// What `cp` moves the pen by, its kerning to the one before included: `(advance, kern)`.
    pub(crate) fn pen_go(&mut self, pen: &mut Pen, rc: &Resolved, cp: u32) -> (f32, f32) {
        // kerned as it is drawn: a small capital to the one before it
        let (mut rk, mut ck) = (*rc, cp);
        small_cap(&mut rk, &mut ck);
        let k = self.pair_kern(pen.face, pen.px, pen.prev, rk.face, rk.px, ck);
        pen.face = rk.face;
        pen.px = rk.px;
        pen.prev = ck;
        let a = if cp == 9 && rc.tab_stops { k + self.tab_advance(pen.x + k) + rc.letter } else { k + self.glyph_advance(rc, cp) };
        pen.x += a;
        (a, k)
    }

    /// The advance of the code point at `s`, and how many bytes it took.
    fn step(&mut self, st: &Style, spans: &Spans, t: &[u8], s: usize, end: usize, pen: &mut Pen) -> (f32, usize) {
        let (cp, bytes) = utf8_next(t, s, end);
        if cp == 0x0A || cp == 0x0D {
            pen.prev = cp;
            return (0.0, bytes);
        }
        let r = resolve(st, spans, s);
        (self.pen_go(pen, &r, cp).0, bytes)
    }

    pub(crate) fn measure_range(&mut self, st: &Style, spans: &Spans, t: &[u8], mut s: usize, e: usize) -> f32 {
        let mut w = 0.0;
        let mut pen = Pen::default();
        while s < e {
            let (cw, bytes) = self.step(st, spans, t, s, e, &mut pen);
            w += cw;
            s += bytes;
        }
        w
    }

    /// wrap_word() has chosen where the line ends, `eol`. If the word that goes over the
    /// edge -- the one eol is inside, or the next after the blanks -- has a place to break
    /// it, with a hyphen, that leaves more of the line used, this moves eol there and says
    /// so. A soft hyphen in the word is the only break point it has; otherwise the
    /// language's patterns say.
    #[allow(clippy::too_many_arguments)]
    fn try_hyphenate(&mut self, st: &Style, spans: &Spans, t: &[u8], p: usize, eol: usize, end: usize, wrap_w: f32, pat: Option<&Patterns>) -> (usize, bool) {
        let blank = |c: u8| c == b' ' || c == b'\t';
        // Text.WordWrap lets a word wider than the line run past it: then the line is that
        // word, and it is the one to break if it can be
        let over = eol > p && self.measure_range(st, spans, t, p, eol) > wrap_w;
        if eol >= end && !over {
            return (eol, false);
        }
        // the word
        let (mut ws, mut we);
        if over {
            we = eol;
            while we > p && blank(t[we - 1]) {
                we -= 1;
            }
            ws = we;
            while ws > p && !blank(t[ws - 1]) {
                ws -= 1;
            }
        } else {
            ws = eol;
            if eol > p && !blank(t[eol - 1]) && !blank(t[eol]) {
                while ws > p && !blank(t[ws - 1]) {
                    ws -= 1;
                }
            } else {
                while ws < end && blank(t[ws]) {
                    ws += 1;
                }
            }
            we = ws;
            while we < end && !blank(t[we]) {
                we += 1;
            }
        }
        if ws >= we {
            return (eol, false);
        }
        let (mut cps, mut at) = (Vec::new(), Vec::new());
        let mut has_soft = false;
        let mut s = ws;
        while s < we {
            let (cp, used) = utf8_next(t, s, we);
            cps.push(cp);
            at.push(s);
            has_soft |= cp == 0xAD;
            s += used;
        }
        at.push(we);

        // candidate break points, as the byte offset a line would end at
        let mut cand = Vec::new();
        if has_soft {
            for i in 0..cps.len() {
                if cps[i] == 0xAD && i > 0 && i + 1 < cps.len() {
                    cand.push(at[i + 1]);
                }
            }
        } else if let Some(pat) = pat {
            // the letters only: what is round them (a bracket, a comma) is not hyphenated
            let letter = |c: u32| c >= 0x80 || (0x41..=0x5A).contains(&c) || (0x61..=0x7A).contains(&c);
            let (mut a, mut b) = (0, cps.len());
            while a < b && !letter(cps[a]) {
                a += 1;
            }
            while b > a && !letter(cps[b - 1]) {
                b -= 1;
            }
            if b - a >= 4 {
                let allowed = rdil_text::hyphen::hyphenate(pat, &cps[a..b]);
                for i in 1..b - a {
                    if allowed[i] {
                        cand.push(at[a + i]);
                    }
                }
            }
        }
        // the longest piece that fits with its hyphen
        for &c in cand.iter().rev() {
            if c <= p {
                continue;
            }
            let r = resolve(st, spans, c - 1);
            let hw = self.glyph_advance(&r, 0x2D);
            if self.measure_range(st, spans, t, p, c) + hw <= wrap_w {
                return (c, true);
            }
        }
        (eol, false)
    }

    /// Where the line that starts at `s` ends: the last place before the edge a line may
    /// break (`brk` over the paragraph from `para`), its blanks left off. Also where the
    /// next line starts.
    #[allow(clippy::too_many_arguments)]
    fn wrap_word(&mut self, st: &Style, spans: &Spans, t: &[u8], mut s: usize, end: usize, wrap_w: f32, any_when_stuck: bool, brk: Option<(&[u8], usize)>) -> (usize, usize) {
        let own;
        let (brk, para) = match brk {
            Some(b) => b,
            None => {
                own = break_map(t, s, end);
                (&own[..], s)
            }
        };
        let text = s;
        let mut text_end = s; // after the last character that is not a blank
        let mut cand: Option<(usize, usize)> = None; // the last place this line may end, and its text's end
        let (mut next_line, mut result) = (end, end);
        let (mut w, mut w_text) = (0.0f32, 0.0f32);
        let mut overflowing = false;
        let mut pen = Pen::default();

        while s < end {
            let (cp, used) = utf8_next(t, s, end);
            let next = s + used;
            if cp == 0x0D {
                pen.prev = cp;
                s = next;
                continue;
            }
            let b = brk[s - para];
            if s > text && b != BRK_NONE {
                // a hard break, or the end of a word too wide for the line
                if b == BRK_MANDATORY || overflowing {
                    next_line = s;
                    result = text_end;
                    break;
                }
                cand = Some((s, text_end));
            }
            let r = resolve(st, spans, s);
            let (cw, _) = self.pen_go(&mut pen, &r, cp);
            w += cw;
            let blank = is_blank(cp) || is_hard_break(cp);
            if !blank {
                w_text = w;
                text_end = next;
            }
            if !blank && !overflowing && w_text > wrap_w && s > text {
                if let Some((c, ce)) = cand {
                    next_line = c;
                    result = ce;
                    break;
                }
                // a word longer than the line: Text.Wrap breaks it here, WordWrap runs on
                if any_when_stuck {
                    next_line = s;
                    result = s;
                    break;
                }
                overflowing = true;
            }
            s = next;
        }
        // always a character a line, however narrow
        if next_line <= text && text < end {
            next_line = text + utf8_next(t, text, end).1;
            result = next_line;
        }
        (result, next_line)
    }

    /// Between any two characters, which is Text.WrapAnywhere.
    fn wrap_any(&mut self, st: &Style, spans: &Spans, t: &[u8], mut s: usize, end: usize, wrap_w: f32) -> usize {
        let text = s;
        let mut w = 0.0;
        let mut pen = Pen::default();
        while s < end {
            let (cw, bytes) = self.step(st, spans, t, s, end, &mut pen);
            if w + cw > wrap_w && s > text {
                break;
            }
            w += cw;
            s += bytes;
        }
        if s == text && text < end {
            return text + utf8_next(t, text, end).1;
        }
        s
    }

    /// The largest prefix of [s, e) no wider than `budget`.
    fn fit_head(&mut self, st: &Style, spans: &Spans, t: &[u8], mut s: usize, e: usize, budget: f32) -> usize {
        let mut w = 0.0;
        let mut pen = Pen::default();
        while s < e {
            let (cw, bytes) = self.step(st, spans, t, s, e, &mut pen);
            if w + cw > budget {
                break;
            }
            w += cw;
            s += bytes;
        }
        s
    }

    /// Where the smallest suffix of [s, e) no wider than `budget` starts.
    fn fit_tail(&mut self, st: &Style, spans: &Spans, t: &[u8], s: usize, e: usize, budget: f32) -> usize {
        let mut at = e;
        let mut w = 0.0;
        let mut after = Resolved::default(); // ...and the code point at `at`
        let mut after_cp = 0;
        while at > s {
            let mut prev = at - 1;
            while prev > s && t[prev] & 0xC0 == 0x80 {
                prev -= 1;
            }
            let (cp, _) = utf8_next(t, prev, e);
            let mut cw = 0.0;
            if cp != 0x0A && cp != 0x0D {
                let r = resolve(st, spans, prev);
                cw = self.glyph_advance(&r, cp) + self.pair_kern(r.face, r.px, cp, after.face, after.px, after_cp);
                after = r;
            }
            after_cp = cp;
            if w + cw > budget {
                break;
            }
            w += cw;
            at = prev;
        }
        at
    }

    /// Every line's box (Line::top, base, h), and the layout's height.
    fn line_boxes(&mut self, out: &mut Layout, st: &Style, spans: &Spans, lh: f32) -> f32 {
        let a0 = if st.face.is_some() { self.baseline(st.face, st.px) } else { 0.0 };
        let d0 = lh - a0;
        let mut extra = 0.0; // what the lines above grew by, together
        for i in 0..out.lines.len() {
            let ln = out.lines[i];
            let (mut a_max, mut d_max) = (a0, d0);
            if ln.complex() {
                let mut g = ln.g_from as usize;
                while g < ln.g_to as usize && g < out.glyphs.len() {
                    a_max = a_max.max(out.glyphs[g].asc);
                    d_max = d_max.max(out.glyphs[g].below);
                    g += 1;
                }
            } else {
                // the spans over what the line draws, in their own face and size
                let mut over = |fonts: &mut Fonts, from: usize, to: usize| {
                    let (_, first) = spans.at(from);
                    let in_order = first >= 0;
                    for k in (if in_order { first as usize } else { 0 })..spans.s.len() {
                        let sp = &spans.s[k];
                        if in_order && sp.from >= to {
                            break;
                        }
                        if sp.from >= to || sp.to <= from || (sp.face.is_none() && !(sp.px > 0.0)) {
                            continue;
                        }
                        let f = if sp.face.is_some() { sp.face } else { st.face };
                        let px = if sp.px > 0.0 { sp.px } else { st.px };
                        if f.is_none() {
                            continue;
                        }
                        let a = fonts.baseline(f, px);
                        a_max = a_max.max(a);
                        d_max = d_max.max(fonts.line_height(f, px) - a);
                    }
                };
                over(self, ln.from, ln.to);
                if ln.ellipsis == 2 {
                    over(self, ln.from2, ln.to2);
                }
            }
            let ln = &mut out.lines[i];
            ln.top = (i as f32 * lh + extra + 0.5).floor();
            ln.base = a_max;
            ln.h = lh;
            if a_max > a0 || d_max > d0 {
                ln.h = a_max + d_max;
                extra += ln.h - lh;
            }
        }
        out.lines.len() as f32 * lh + extra
    }

    /// The last line laid out, which a newline ends: its width without the blanks before
    /// the break.
    fn drop_trailing_blanks(&mut self, out: &mut Layout, st: &Style, spans: &Spans, t: &[u8]) {
        let ln = *out.lines.last().unwrap();
        let mut e = ln.to;
        while e > ln.from && matches!(t[e - 1], b' ' | b'\t' | b'\r') {
            e -= 1;
        }
        if e == ln.to {
            return;
        }
        if !ln.complex() {
            out.lines.last_mut().unwrap().width = self.measure_range(st, spans, t, ln.from, e);
            return;
        }
        let mut tw = 0.0;
        let c_to = (ln.c_to as usize).min(out.clusters.len());
        for c in &out.clusters[(ln.c_from as usize).min(c_to)..c_to] {
            if c.byte_from as usize >= e && (c.byte_from as usize) < ln.to {
                tw += c.x1 - c.x0;
            }
        }
        if tw <= 0.0 {
            return;
        }
        out.lines.last_mut().unwrap().width = (ln.width - tw).max(0.0);
        if ln.rtl {
            let g_to = (ln.g_to as usize).min(out.glyphs.len());
            for g in &mut out.glyphs[(ln.g_from as usize).min(g_to)..g_to] {
                g.x -= tw;
            }
            for c in &mut out.clusters[(ln.c_from as usize).min(c_to)..c_to] {
                c.x0 -= tw;
                c.x1 -= tw;
            }
        }
    }

    /// Lays `t` out. `wrap_w` 0 means no limit, `max_lines` 0 means no limit.
    #[allow(clippy::too_many_arguments)]
    pub fn lay_out(&mut self, out: &mut Layout, st: &Style, t: &[u8], spans: &[Span], wrap_w: f32, wrap: Wrap, max_lines: i32, elide: Elide) {
        let spans = &Spans::new(spans);
        out.lines.clear();
        out.glyphs.clear();
        out.clusters.clear();
        out.w = 0.0;
        out.h = 0.0;
        out.truncated = false;
        let end = t.len();

        let lh = if st.line_height > 0.0 { st.line_height } else { self.line_height(st.face, st.px) };
        let breaking = wrap != Wrap::None && wrap_w > 0.0;
        // the patterns of the language, when the text asked for hyphenation; soft hyphens
        // work without
        let pattern = if HYPHEN && st.hyphenate { rdil_text::hyphen::find(if st.hyph_lang.is_empty() { &st.lang } else { &st.hyph_lang }) } else { None };

        let mut s = 0;
        loop {
            let para_end = t[s..].iter().position(|&c| c == b'\n').map_or(end, |i| s + i);
            let mut p = s;
            let complex = cx::needs_complex(self, &t[s..para_end], st);
            if complex {
                // right to left, shaped or emoji: laid out as a whole (cx.rs)
                self.cx_layout_paragraph(out, st, spans, t, s, para_end, if breaking { wrap_w } else { 0.0 }, if breaking { wrap } else { Wrap::None });
            }
            // where a line may and must break, once for the paragraph (UAX #14): when it
            // wraps, or holds a hard line break of its own
            let hard_breaks = !complex && has_hard_break(&t[s..para_end]);
            let brk = if !complex && ((breaking && wrap != Wrap::Anywhere) || hard_breaks) { break_map(t, s, para_end) } else { Vec::new() };
            loop {
                if complex {
                    break;
                }
                let mut eol = para_end;
                let mut resume = None;
                let mut hyphen = false;
                if breaking {
                    if wrap == Wrap::Anywhere {
                        eol = self.wrap_any(st, spans, t, p, para_end, wrap_w);
                    } else {
                        let (e, r) = self.wrap_word(st, spans, t, p, para_end, wrap_w, wrap == Wrap::WordOrAny, Some((&brk, s)));
                        eol = e;
                        resume = Some(r);
                        if HYPHEN {
                            let (e2, hy) = self.try_hyphenate(st, spans, t, p, eol, para_end, wrap_w, pattern);
                            hyphen = hy;
                            if e2 != eol {
                                eol = e2;
                                resume = Some(eol);
                            }
                        }
                    }
                } else if hard_breaks {
                    let (e, r) = self.wrap_word(st, spans, t, p, para_end, 1.0e30, false, Some((&brk, s)));
                    eol = e;
                    resume = Some(r);
                }
                let mut width = self.measure_range(st, spans, t, p, eol);
                if hyphen {
                    let r = resolve(st, spans, eol - 1);
                    width += self.glyph_advance(&r, 0x2D);
                }
                out.lines.push(Line { from: p, to: eol, width, hyphen, ..Line::default() });
                // a line cut anywhere may end in a blank that still fitted: it hangs
                if breaking && wrap == Wrap::Anywhere && eol < para_end {
                    self.drop_trailing_blanks(out, st, spans, t);
                }
                // after a hard break the next line starts with whatever follows it,
                // blanks and all; after any other, past the blanks dropped
                let after_hard = resume.is_some_and(|r| r > p && r < para_end && !brk.is_empty() && brk[r - s] == BRK_MANDATORY);
                p = resume.unwrap_or(eol);
                if !after_hard {
                    while p < para_end && (t[p] == b' ' || t[p] == b'\t') {
                        p += 1;
                    }
                }
                if p >= para_end {
                    break;
                }
            }

            if para_end >= end {
                break;
            }
            // a line a newline ends is as wide as its last character that is not a blank
            if !out.lines.is_empty() {
                self.drop_trailing_blanks(out, st, spans, t);
            }
            s = para_end + 1;
            if s >= end {
                break; // a trailing newline adds no line
            }
        }

        if max_lines > 0 && out.lines.len() as i32 > max_lines {
            out.lines.truncate(max_lines as usize);
            out.truncated = true;
            // the last visible line never runs past its own paragraph
            let last_from = out.lines.last().unwrap().from;
            let para_stop = t[last_from..].iter().position(|&c| c == b'\n').map(|i| last_from + i);
            let last_end = para_stop.unwrap_or(end);
            if elide == Elide::None || !(wrap_w > 0.0) {
                let keep = *out.lines.last().unwrap();
                if keep.complex() {
                    out.glyphs.truncate(keep.g_to as usize);
                    out.clusters.truncate(keep.c_to as usize);
                }
            } else if cx::needs_complex(self, &t[last_from..last_end], st) {
                // ...which is a complex line when any of that is complex text
                let last = *out.lines.last().unwrap();
                if last.complex() {
                    out.glyphs.truncate(last.g_from as usize);
                    out.clusters.truncate(last.c_from as usize);
                }
                out.lines.pop();
                self.cx_layout_elided(out, st, spans, t, last.from, last_end, if wrap_w > 0.0 { wrap_w } else { 1.0e9 }, elide, para_stop.is_some());
            } else {
                // what is left of the text belongs on the last visible line, so that an
                // ellipsis lands after as much as fits rather than after a word break
                let width = self.measure_range(st, spans, t, last_from, last_end);
                let extra = if para_stop.is_some() && elide == Elide::Right {
                    let r = resolve(st, spans, last_from);
                    Some(self.glyph_advance(&r, ELLIPSIS))
                } else {
                    None
                };
                let kept = out.lines.last_mut().unwrap();
                kept.to = last_end;
                kept.hyphen = false;
                kept.width = width;
                // cut at a line break the line is not over the width, but it is still not
                // the whole text: the ellipsis says so (Right only)
                if let Some(ew) = extra {
                    kept.ellipsis = 3;
                    kept.width += ew;
                }
            }
        }

        if elide != Elide::None && wrap_w > 0.0 && !out.lines.is_empty() {
            let ln = *out.lines.last().unwrap();
            // a box exactly as wide as the text is not over it
            let tie = 1.0 / 64.0;
            if ln.width > wrap_w + tie && ln.complex() {
                out.glyphs.truncate(ln.g_from as usize);
                out.clusters.truncate(ln.c_from as usize);
                out.lines.pop();
                out.truncated = true;
                self.cx_layout_elided(out, st, spans, t, ln.from, ln.to, wrap_w, elide, false);
            } else if ln.width > wrap_w + tie {
                let mut ln = ln;
                ln.hyphen = false;
                let (from, to) = (ln.from, ln.to);
                let r = resolve(st, spans, ln.from);
                let ew = self.glyph_advance(&r, ELLIPSIS);
                out.truncated = true;
                match elide {
                    Elide::Right => {
                        ln.to = self.fit_head(st, spans, t, from, to, wrap_w - ew);
                        ln.ellipsis = 3;
                    }
                    Elide::Left => {
                        ln.from = self.fit_tail(st, spans, t, from, to, wrap_w - ew);
                        ln.ellipsis = 1;
                    }
                    _ => {
                        let budget = wrap_w - ew;
                        let cut1 = self.fit_head(st, spans, t, from, to, budget * elide_head_share(elide));
                        let used = self.measure_range(st, spans, t, from, cut1);
                        let cut2 = self.fit_tail(st, spans, t, cut1, to, budget - used);
                        ln.to = cut1;
                        ln.from2 = cut2;
                        ln.to2 = to;
                        ln.ellipsis = 2;
                    }
                }
                ln.width = self.measure_range(st, spans, t, ln.from, ln.to) + ew;
                if ln.ellipsis == 2 {
                    ln.width += self.measure_range(st, spans, t, ln.from2, ln.to2);
                }
                *out.lines.last_mut().unwrap() = ln;
            }
        }

        for ln in &out.lines {
            if ln.width > out.w {
                out.w = ln.width;
            }
        }
        out.h = self.line_boxes(out, st, spans, lh);
    }

    /// The whole of `t` as one span, which is what a plain Text is.
    #[allow(clippy::too_many_arguments)]
    pub fn lay_out_plain(&mut self, out: &mut Layout, st: &Style, t: &[u8], wrap_w: f32, wrap: Wrap, max_lines: i32, elide: Elide) {
        let one = [Span { from: 0, to: t.len(), ..Span::default() }];
        self.lay_out(out, st, t, &one, wrap_w, wrap, max_lines, elide);
    }

    /// Where a line has to break so that it fits in `wrap_w`: an offset into `t`.
    pub fn wrap_position(&mut self, f: FaceId, px: f32, t: &[u8], wrap_w: f32) -> usize {
        if f.is_none() || t.is_empty() {
            return 0;
        }
        let one = [Span { from: 0, to: t.len(), ..Span::default() }];
        self.wrap_word(&Style::new(f, px), &Spans::new(&one), t, 0, t.len(), wrap_w, false, None).0
    }

    pub fn measure(&mut self, f: FaceId, px: f32, t: &[u8], wrap_w: f32) -> Measured {
        if f.is_none() {
            return Measured::default();
        }
        let mut lay = Layout::default();
        self.lay_out_plain(&mut lay, &Style::new(f, px), t, wrap_w, if wrap_w > 0.0 { Wrap::Word } else { Wrap::None }, 0, Elide::None);
        Measured { w: lay.w, h: lay.h, lines: lay.lines.len() as i32 }
    }

    /// The advance of one code point in a style, emboldening, spacing and small capitals
    /// included.
    pub fn advance_styled(&mut self, st: &Style, cp: u32) -> f32 {
        let r = resolve(st, &Spans::new(&[]), 0);
        self.glyph_advance(&r, cp)
    }

    pub fn kern_styled(&mut self, st: &Style, mut a: u32, mut b: u32) -> f32 {
        let mut ra = resolve(st, &Spans::new(&[]), 0);
        let mut rb = ra;
        small_cap(&mut ra, &mut a);
        small_cap(&mut rb, &mut b);
        self.pair_kern(ra.face, ra.px, a, rb.face, rb.px, b)
    }
}

/// Where a line may (1) or must (2) break before each byte of [para, end), by UAX #14: at
/// each character's first byte, 0 elsewhere, and 2 at `end`. '\r' is no character here.
fn break_map(t: &[u8], para: usize, end: usize) -> Vec<u8> {
    let len = end - para;
    let mut out = vec![0u8; len + 1];
    let (mut cps, mut at) = (Vec::with_capacity(len), Vec::with_capacity(len));
    let mut q = para;
    while q < end {
        let (cp, used) = utf8_next(t, q, end);
        if cp != 0x0D {
            // (a surrogate or a code point past U+10FFFF has the class of U+FFFD: AL)
            cps.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
            at.push(q - para);
        }
        q += used;
    }
    let b = rdil_text::linebreak::breaks(&cps);
    for i in 0..cps.len() {
        out[at[i]] = b[i] as u8;
    }
    out[len] = BRK_MANDATORY;
    out
}

/// Whether the bytes hold a hard line break other than '\n'.
fn has_hard_break(s: &[u8]) -> bool {
    (0..s.len()).any(|q| {
        let c = s[q];
        c == 0x0B || c == 0x0C || (c == 0xC2 && q + 1 < s.len() && s[q + 1] == 0x85) || (c == 0xE2 && q + 2 < s.len() && s[q + 1] == 0x80 && (s[q + 2] == 0xA8 || s[q + 2] == 0xA9))
    })
}

// ---- DIL's free functions ----

#[allow(clippy::too_many_arguments)]
pub fn lay_out(out: &mut Layout, st: &Style, t: &[u8], spans: &[Span], wrap_w: f32, wrap: Wrap, max_lines: i32, elide: Elide) {
    with(|s| s.lay_out(out, st, t, spans, wrap_w, wrap, max_lines, elide));
}
pub fn lay_out_plain(out: &mut Layout, st: &Style, t: &[u8], wrap_w: f32, wrap: Wrap, max_lines: i32, elide: Elide) {
    with(|s| s.lay_out_plain(out, st, t, wrap_w, wrap, max_lines, elide));
}
pub fn wrap_position(f: FaceId, px: f32, t: &[u8], wrap_w: f32) -> usize {
    with(|s| s.wrap_position(f, px, t, wrap_w))
}
pub fn measure(f: FaceId, px: f32, t: &[u8], wrap_w: f32) -> Measured {
    with(|s| s.measure(f, px, t, wrap_w))
}
pub fn advance_styled(st: &Style, cp: u32) -> f32 {
    with(|s| s.advance_styled(st, cp))
}
pub fn kern_styled(st: &Style, a: u32, b: u32) -> f32 {
    with(|s| s.kern_styled(st, a, b))
}
