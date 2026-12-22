//! Document layout (DIL's dil_layout): the model ([`crate::flow`]) placed in lines, boxes,
//! tables and pages. CSS 2.1's block and table layout (sections 8, 9, 10 and 17.5) with CSS
//! Fragmentation 3's page breaks, widows and orphans and repeated table headers, in one
//! column.
//!
//! Coordinates are layout units down one long column: page p covers
//! [p * page_h, (p + 1) * page_h) and keeps `margin` clear at its top and bottom.
//!
//! Where DIL differs, on purpose: padding counts only on lists and table cells; a word wider
//! than the column is broken between characters; CSS line-height is not read
//! (`Options::line_height` is the reader's setting, over every block); pictures are kept
//! within the page.

use crate::flow::{self, Flow, Item, LINE_BREAK, PICTURE};
use crate::html_dom::{Dom, Kind, Node, NodeId, Ns};
use crate::style::{self as css, Align, BorderStyle, Display, Length, ListType, Style, Transform, VAlign, WhiteSpace};
use crate::{Options, Pictures};
use rdil_render::font::{self, FaceId};
use rdil_text::linebreak::{self, Break as LineBreak};
use rdil_text::{hyphen, ucase};

const SLACK: f32 = 0.01;
const UNBOUNDED: f32 = 1.0e7;
/// a length a book asks for, at most: some pages
const MOST: f32 = 10000.0;
/// of boxes moved to stay whole, a document
const RETRIES: u32 = 4000;
/// tables laid out inside one another; past it, their text only
const TABLES: u32 = 24;

/// How the characters under one element are drawn.
#[derive(Clone, Debug)]
pub(crate) struct Look {
    pub face: FaceId,
    pub px: f32,
    pub bold: i32,
    pub slant: bool,
    pub small_caps: bool,
    pub visible: bool,
    pub color: u32,
    pub background: Option<u32>,
    pub lines: u8,
    /// of the baseline, up
    pub rise: f32,
    pub white_space: WhiteSpace,
    pub transform: Transform,
    pub letter_spacing: f32,
    pub word_spacing: f32,
    /// above and under the baseline
    pub ascent: f32,
    pub below: f32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Glyph {
    /// from the column's left edge
    pub x: f32,
    pub advance: f32,
    /// as shown; None draws nothing
    pub cp: Option<char>,
    /// its character in the block's text
    pub at: usize,
    pub look: usize,
    /// the `<a href>` node
    pub link: Option<NodeId>,
    /// the `<img>` node, and its height
    pub picture: Option<NodeId>,
    pub height: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Line {
    pub block: usize,
    pub x: f32,
    pub y: f32,
    /// leaves out trailing spaces
    pub w: f32,
    pub h: f32,
    pub base: f32,
    pub g0: usize,
    pub g1: usize,
    /// characters of the block's text
    pub from: usize,
    pub to: usize,
    /// the same in UTF-16 units
    pub start: usize,
    pub len: usize,
    pub page: i32,
    /// a table's header, shown again on a later page
    pub repeat: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Frame {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub background: Option<u32>,
    /// by side
    pub border: [f32; 4],
    pub style: [BorderStyle; 4],
    pub color: [u32; 4],
}

impl Default for Frame {
    fn default() -> Self {
        Frame {
            x0: 0.0,
            y0: 0.0,
            x1: 0.0,
            y1: -1.0,
            background: None,
            border: [0.0; 4],
            style: [BorderStyle::None; 4],
            color: [0; 4],
        }
    }
}

impl Frame {
    fn paints(&self) -> bool {
        self.background.is_some() || self.border.iter().any(|&w| w > 0.0)
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Marker {
    /// the line it stands beside
    pub line: usize,
    pub look: usize,
    pub kind: ListType,
    pub number: i64,
    /// where the item's text starts
    pub right: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct BlockBox {
    pub top: f32,
    pub bottom: f32,
}

#[derive(Debug, Default)]
pub(crate) struct Laid {
    pub looks: Vec<Look>,
    pub glyphs: Vec<Glyph>,
    pub lines: Vec<Line>,
    /// outer before inner
    pub frames: Vec<Frame>,
    pub markers: Vec<Marker>,
    /// by `Flow::blocks`
    pub blocks: Vec<BlockBox>,
    pub height: f32,
    pub pages: i32,
    /// the `<body>`'s, over every page
    pub background: Option<u32>,
}

fn element(n: &Node, name: &str) -> bool {
    n.kind == Kind::Element && n.ns == Ns::Html && n.name == name
}

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\u{1680}' | '\u{2000}'..='\u{2006}' | '\u{2008}'..='\u{200A}' | '\u{205F}' | '\u{3000}')
}

fn zero_width(c: char) -> bool {
    matches!(c, '\u{AD}' | '\u{200B}'..='\u{200F}' | '\u{2028}' | '\u{2060}' | '\u{FEFF}')
}

fn preserves(w: WhiteSpace) -> bool {
    matches!(w, WhiteSpace::Pre | WhiteSpace::PreWrap)
}

fn wraps(w: WhiteSpace) -> bool {
    !matches!(w, WhiteSpace::Pre | WhiteSpace::NoWrap)
}

fn resolve(l: Length, of: f32) -> f32 {
    let v = if l.is_auto {
        0.0
    } else if l.percent {
        l.value * of / 100.0
    } else {
        l.value
    };
    v.clamp(-MOST, MOST)
}

fn map_case(c: char, f: fn(u32) -> u32) -> char {
    char::from_u32(f(c as u32)).unwrap_or(c)
}

/// A character of a block, measured, before it has a place.
#[derive(Clone, Copy)]
struct Measured {
    cp: char,
    advance: f32,
    at: usize,
    look: usize,
    link: Option<NodeId>,
    picture: Option<NodeId>,
    height: f32,
}

struct Broken {
    /// into the characters
    from: usize,
    to: usize,
    /// without trailing spaces
    width: f32,
    hyphen: bool,
    /// the block's last line, or ends in a break
    hard: bool,
}

/// A column's boxes: the elements around its blocks and tables.
enum Tree {
    Element { node: NodeId, children: Vec<Tree> },
    Leaf(Item),
}

#[derive(Clone)]
struct State {
    glyphs: usize,
    lines: usize,
    frames: usize,
    markers: usize,
    y: f32,
    plus: f32,
    minus: f32,
    page: i32,
    force: bool,
    unplaced: Vec<usize>,
}

#[derive(Clone, Copy, Default)]
struct Widths {
    min: f32,
    max: f32,
}

impl Widths {
    fn take(&mut self, w: Widths) {
        self.min = self.min.max(w.min);
        self.max = self.max.max(w.max);
    }
}

struct Columns {
    widths: Vec<Widths>,
    /// 0: not said
    fixed: Vec<f32>,
    percent: Vec<f32>,
}

struct Placed {
    cell: usize,
    frame: usize,
    lines: usize,
    lines_end: usize,
    frames_end: usize,
    /// where its content ends
    end: f32,
    last_row: usize,
    first_page: i32,
    end_page: i32,
}

impl Clone for Placed {
    fn clone(&self) -> Self {
        Placed { ..*self }
    }
}

struct Grid {
    table: usize,
    /// of the columns
    x: Vec<f32>,
    w: Vec<f32>,
    spacing: f32,
    /// the cells starting in each
    rows: Vec<Vec<usize>>,
}

/// The margins, edges and content width across a block.
struct Across {
    left: f32,
    inner_left: f32,
    inner_right: f32,
    width: f32,
}

struct Engine<'a> {
    dom: &'a Dom,
    styles: &'a [Style],
    flow: &'a Flow,
    o: &'a Options,
    pictures: &'a Pictures,
    out: Laid,
    look_of: Vec<Option<usize>>,
    paged: bool,
    /// the bottom of what is placed
    y: f32,
    /// the margin waiting under it, collapsed
    plus: f32,
    minus: f32,
    page: i32,
    /// a break asked for after what is placed
    force: bool,
    repeating: bool,
    retries: u32,
    /// of tables, being laid out or measured
    nesting: u32,
    /// frames opened, their top not yet known
    unplaced: Vec<usize>,
    measured: Vec<Option<Widths>>,
}

pub(crate) fn run(dom: &Dom, styles: &[Style], flow: &Flow, o: &Options, pictures: &Pictures) -> Laid {
    if flow.blocks.is_empty() {
        return Laid { pages: 1, ..Laid::default() };
    }
    let mut e = Engine {
        dom,
        styles,
        flow,
        o,
        pictures,
        out: Laid { blocks: vec![BlockBox::default(); flow.blocks.len()], ..Laid::default() },
        look_of: vec![None; dom.nodes.len()],
        paged: o.page_h > 2.0 * o.margin + 1.0,
        y: o.margin,
        plus: 0.0,
        minus: 0.0,
        page: 0,
        force: false,
        repeating: false,
        retries: RETRIES,
        nesting: 0,
        unplaced: Vec::new(),
        measured: vec![None; flow.tables.len()],
    };
    let left = o.margin;
    let right = (left + 1.0).max(o.page_w - o.margin);
    let root = e.tree(&flow.body, 0);
    e.children(&root, left, right);
    e.flush_margin();
    e.out.height = e.y + o.margin;
    e.finish();
    e.out
}

impl Engine<'_> {
    // -- pages ------------------------------------------------------------------------------

    fn page_top(&self, p: i32) -> f32 {
        p as f32 * self.o.page_h + self.o.margin
    }

    fn page_bottom(&self, p: i32) -> f32 {
        (p + 1) as f32 * self.o.page_h - self.o.margin
    }

    fn page_room(&self) -> f32 {
        if self.paged { self.o.page_h - 2.0 * self.o.margin } else { UNBOUNDED }
    }

    fn page_at(&self, y: f32) -> i32 {
        if self.paged { (((y + SLACK) / self.o.page_h).floor() as i32).max(0) } else { 0 }
    }

    fn margin(&self) -> f32 {
        self.plus + self.minus
    }

    fn at_top(&self) -> bool {
        !self.paged || self.y <= self.page_top(self.page) + SLACK
    }

    fn fits(&self, h: f32) -> bool {
        !self.paged || self.y + self.margin() + h <= self.page_bottom(self.page) + SLACK
    }

    fn add_margin(&mut self, m: f32) {
        self.plus = self.plus.max(m);
        self.minus = self.minus.min(m);
    }

    /// To the top of the next page; the margin at an unforced break is dropped.
    fn break_page(&mut self) {
        if !self.paged {
            return;
        }
        let mut p = self.page.saturating_add(1);
        while self.page_top(p) < self.y - SLACK && p < i32::MAX - 1 {
            p += 1;
        }
        self.page = p;
        self.y = self.page_top(p);
        (self.plus, self.minus) = (0.0, 0.0);
    }

    fn forced_break(&mut self) {
        self.force = false;
        (self.plus, self.minus) = (0.0, 0.0);
        if !self.at_top() {
            self.break_page();
        }
    }

    fn flush_margin(&mut self) {
        self.y += self.margin();
        (self.plus, self.minus) = (0.0, 0.0);
    }

    /// Room for `h` of something that is not split: the margin is used up, and the frames
    /// waiting for a top get theirs.
    fn place(&mut self, h: f32) -> f32 {
        if self.force {
            self.forced_break();
        }
        if !self.fits(h) && !self.at_top() {
            self.break_page();
        }
        self.flush_margin();
        self.page = self.page.max(self.page_at(self.y));
        for b in self.unplaced.drain(..) {
            self.out.frames[b].y0 = self.y;
        }
        self.y
    }

    fn save(&self) -> State {
        State {
            glyphs: self.out.glyphs.len(),
            lines: self.out.lines.len(),
            frames: self.out.frames.len(),
            markers: self.out.markers.len(),
            y: self.y,
            plus: self.plus,
            minus: self.minus,
            page: self.page,
            force: self.force,
            unplaced: self.unplaced.clone(),
        }
    }

    fn restore(&mut self, s: &State) {
        self.out.glyphs.truncate(s.glyphs);
        self.out.lines.truncate(s.lines);
        self.out.frames.truncate(s.frames);
        self.out.markers.truncate(s.markers);
        self.y = s.y;
        self.plus = s.plus;
        self.minus = s.minus;
        self.page = s.page;
        self.force = s.force;
        self.unplaced.clone_from(&s.unplaced);
    }

    // -- looks ------------------------------------------------------------------------------

    fn face_of(&self, s: &Style) -> font::Selected {
        let mut family = s.family.split(',').next().unwrap_or("");
        if family == "serif" || family == "sans-serif" {
            family = "";
        }
        if family.is_empty() {
            family = &self.o.family;
        }
        font::select((!family.is_empty()).then_some(family), i32::from(s.weight), s.italic)
    }

    fn look(&mut self, node: NodeId) -> usize {
        if let Some(i) = self.look_of[node] {
            return i;
        }
        let s = &self.styles[node];
        let sel = self.face_of(s);
        let mut l = Look {
            face: sel.face,
            bold: sel.fake_bold,
            slant: sel.fake_italic,
            px: s.font_size.clamp(1.0, 1000.0),
            small_caps: s.small_caps,
            visible: s.visible,
            color: s.color,
            background: None,
            lines: s.lines,
            rise: 0.0,
            white_space: s.white_space,
            transform: s.transform,
            letter_spacing: s.letter_spacing,
            word_spacing: s.word_spacing,
            ascent: 0.0,
            below: 0.0,
        };
        // What the inline elements around the text add: a background, a shift.
        let mut at = Some(node);
        while let Some(i) = at.filter(|&i| self.dom.nodes[i].kind == Kind::Element) {
            let a = &self.styles[i];
            if a.display != Display::Inline {
                break;
            }
            let parent = self.dom.nodes[i].parent;
            let parent_px = parent.map_or(a.font_size, |p| self.styles[p].font_size);
            l.background = l.background.or(a.background);
            match a.valign {
                VAlign::Super => l.rise += parent_px / 3.0,
                VAlign::Sub => l.rise -= parent_px / 5.0,
                _ => {}
            }
            at = parent;
        }
        l.ascent = font::ascent(l.face, l.px);
        l.below = -font::descent(l.face, l.px) + font::line_gap(l.face, l.px);
        let i = self.out.looks.len();
        self.out.looks.push(l);
        self.look_of[node] = Some(i);
        i
    }

    // -- characters -------------------------------------------------------------------------

    /// The size a picture is shown at, in a column `room` wide.
    fn picture_size(&self, node: NodeId, room: f32) -> Option<(f32, f32)> {
        let s = &self.styles[node];
        let natural = self.dom.nodes[node]
            .attr("src")
            .and_then(|src| self.pictures.size.as_ref().and_then(|size| size(src)))
            .filter(|&(w, h)| w > 0.0 && h > 0.0);
        let bounded = room < UNBOUNDED;
        let has_w = !s.width.is_auto && (!s.width.percent || bounded);
        let has_h = !s.height.is_auto && !s.height.percent;
        let mut w = if has_w { resolve(s.width, room) } else { 0.0 };
        let mut h = if has_h { resolve(s.height, 0.0) } else { 0.0 };
        if !has_w && !has_h {
            (w, h) = natural?;
        } else if !has_w {
            w = natural.map_or(h, |(nw, nh)| h * nw / nh);
        } else if !has_h {
            h = natural.map_or(w, |(nw, nh)| w * nh / nw);
        }
        let ratio = if w > 0.0 { h / w } else { 0.0 };
        if !s.max_width.is_auto && (!s.max_width.percent || bounded) {
            let most = resolve(s.max_width, room);
            if w > most {
                w = most;
                h = w * ratio;
            }
        }
        if self.o.scale_images && bounded && w > room {
            w = room;
            h = w * ratio;
        }
        if self.o.scale_images && self.paged && h > self.page_room() && h > 0.0 {
            w *= self.page_room() / h;
            h = self.page_room();
        }
        Some((w.clamp(0.0, MOST), h.clamp(0.0, MOST)))
    }

    fn characters(&mut self, index: usize, room: f32) -> Vec<Measured> {
        let flow = self.flow;
        let b = &flow.blocks[index];
        let mut out = Vec::with_capacity(b.text.len());
        let (mut run, mut picture) = (0, 0);
        let mut look_now = self.look(b.node);
        let mut link = None;
        let mut word_start = true;
        for (i, &ch) in b.text.iter().enumerate() {
            while run < b.runs.len() && b.runs[run].at <= i {
                look_now = self.look(b.runs[run].node);
                link = b.runs[run].link;
                run += 1;
            }
            let mut c = Measured { cp: ch, advance: 0.0, at: i, look: look_now, link, picture: None, height: 0.0 };
            if ch == PICTURE && picture < b.pictures.len() {
                let node = b.pictures[picture];
                picture += 1;
                c.picture = Some(node);
                if let Some((w, h)) = self.picture_size(node, room) {
                    c.advance = w;
                    c.height = h;
                }
                out.push(c);
                word_start = false;
                continue;
            }
            let l = &self.out.looks[look_now];
            match l.transform {
                Transform::Uppercase => c.cp = map_case(c.cp, ucase::to_upper),
                Transform::Capitalize if word_start => c.cp = map_case(c.cp, ucase::to_upper),
                Transform::Lowercase => c.cp = map_case(c.cp, ucase::to_lower),
                _ => {}
            }
            word_start = is_space(c.cp) || c.cp == LINE_BREAK || c.cp == '\u{A0}';
            if !zero_width(c.cp) {
                let mut shown = if c.cp == '\t' { ' ' } else { c.cp };
                let mut px = l.px;
                if l.small_caps {
                    let up = map_case(shown, ucase::to_upper);
                    if up != shown {
                        shown = up;
                        px *= 0.7;
                    }
                }
                c.advance = font::advance(l.face, shown as u32, px) + l.letter_spacing;
                if l.bold != 0 {
                    c.advance += font::embolden_by(px, l.bold);
                }
                if c.cp == ' ' || c.cp == '\u{A0}' {
                    c.advance += l.word_spacing;
                }
            }
            out.push(c);
        }
        out
    }

    // -- lines ------------------------------------------------------------------------------

    /// Where the lines of `chars` may or must end (UAX #14, and white-space).
    fn opportunities(&self, chars: &[Measured]) -> Vec<LineBreak> {
        let cps: Vec<char> = chars.iter().map(|c| c.cp).collect();
        let mut at = linebreak::breaks(&cps);
        for i in 1..chars.len() {
            if at[i] == LineBreak::Allowed && !wraps(self.out.looks[chars[i - 1].look].white_space) {
                at[i] = LineBreak::None;
            }
        }
        at
    }

    fn hyphen_width(&self, c: &Measured) -> f32 {
        let l = &self.out.looks[c.look];
        font::advance(l.face, u32::from('-'), l.px)
    }

    fn tab_advance(&self, c: &Measured, x: f32) -> f32 {
        let l = &self.out.looks[c.look];
        let stop = 8.0 * font::advance(l.face, u32::from(' '), l.px);
        if stop > 0.0 { stop - x % stop } else { 0.0 }
    }

    /// Where the language's patterns let the word holding `i` break, as late as still fits
    /// before `limit`. `x` holds each character's left.
    fn hyphenation_break(&self, chars: &[Measured], x: &[f32], from: usize, i: usize, limit: f32) -> Option<usize> {
        let language = if self.o.hyph_language.is_empty() {
            rdil_text::i18n::current_language()
        } else {
            self.o.hyph_language.clone()
        };
        let p = hyphen::find(&language)?;
        let letter = |c: char| ucase::to_upper(c as u32) != ucase::to_lower(c as u32);
        let (mut a, mut b) = (i, i);
        while a > from && letter(chars[a - 1].cp) {
            a -= 1;
        }
        while b < chars.len() && letter(chars[b].cp) {
            b += 1;
        }
        if !(4..=100).contains(&(b - a)) {
            return None;
        }
        let word: Vec<u32> = chars[a..b].iter().map(|c| c.cp as u32).collect();
        let allowed = hyphen::hyphenate(p, &word);
        let mut k = i.min(b - 1);
        while k > a && k > from {
            if allowed[k - a] && x[k] + self.hyphen_width(&chars[k - 1]) <= limit {
                return Some(k);
            }
            k -= 1;
        }
        None
    }

    fn break_lines(&self, chars: &[Measured], width: f32, indent: f32) -> Vec<Broken> {
        let mut out: Vec<Broken> = Vec::new();
        let at = self.opportunities(chars);
        let n = chars.len();
        let mut x = vec![0.0f32; n + 1];
        let mut from = 0;
        while from < n {
            let limit = width - if out.is_empty() { indent } else { 0.0 } + SLACK;
            let (mut pen, mut solid) = (0.0f32, 0.0f32);
            let mut allowed: Option<usize> = None;
            let mut allowed_solid = 0.0f32;
            let (mut hyphen, mut allowed_hyphen, mut hard) = (false, false, false);
            let mut to = n;
            let mut w = 0.0f32;
            let mut i = from;
            while i < n {
                let c = &chars[i];
                let l = &self.out.looks[c.look];
                x[i] = pen;
                let adv = if c.cp == '\t' { self.tab_advance(c, pen) } else { c.advance };
                let hangs = is_space(c.cp) || c.cp == LINE_BREAK;
                if !hangs && i > from && pen + adv > limit && wraps(l.white_space) {
                    let cut = if self.o.hyphenate { self.hyphenation_break(chars, &x, from, i, limit) } else { None };
                    if let Some(cut) = cut.filter(|&cut| cut > from && allowed.is_none_or(|a| cut > a)) {
                        to = cut;
                        w = x[cut];
                        hyphen = true;
                        break;
                    }
                    if let Some(a) = allowed.filter(|&a| a > from) {
                        to = a;
                        w = allowed_solid;
                        hyphen = allowed_hyphen;
                        break;
                    }
                    // One word wider than the column: between characters, but not before a
                    // mark that belongs to the one before.
                    if !matches!(linebreak::class_of(c.cp), linebreak::Class::CM | linebreak::Class::ZWJ) {
                        to = i;
                        w = solid;
                        break;
                    }
                }
                pen += adv;
                if !hangs {
                    solid = pen;
                }
                if i + 1 < n && at[i + 1] == LineBreak::Mandatory {
                    to = i + 1;
                    w = solid;
                    hard = true;
                    break;
                }
                if i + 1 < n && at[i + 1] == LineBreak::Allowed {
                    let shy = c.cp == '\u{AD}';
                    let need = if shy { solid + self.hyphen_width(c) } else { solid };
                    if !shy || need <= limit {
                        allowed = Some(i + 1);
                        allowed_solid = solid;
                        allowed_hyphen = shy;
                    }
                }
                i += 1;
            }
            if i == n {
                to = n;
                w = solid;
                hard = true;
            }
            if to <= from {
                to = from + 1;
            }
            let width = w + if hyphen { self.hyphen_width(&chars[to - 1]) } else { 0.0 };
            out.push(Broken { from, to, width, hyphen, hard: hard || to == n });
            from = to;
        }
        out
    }

    /// The line's height and baseline (from its top), and its glyphs.
    #[allow(clippy::too_many_arguments)]
    fn make_line(&mut self, block: usize, chars: &[Measured], u16s: &[usize], br: &Broken, x0: f32, width: f32, indent: f32, align: Align) -> Line {
        let flow = self.flow;
        let b = &flow.blocks[block];
        let strut_look = self.look(b.node);
        let strut = self.out.looks[strut_look].clone();
        let (mut above, mut below) = (strut.ascent, strut.below);
        for c in &chars[br.from..br.to] {
            let l = &self.out.looks[c.look];
            if let Some(picture) = c.picture {
                let under = picture_drop(self.styles[picture].valign, c.height, &strut);
                above = above.max(c.height - under);
                below = below.max(under);
                continue;
            }
            above = above.max(l.ascent + l.rise);
            below = below.max(l.below - l.rise);
        }
        let mut line = Line { block, ..Line::default() };
        if !chars.is_empty() {
            line.from = chars[br.from].at;
            line.to = chars.get(br.to).map_or(b.text.len(), |c| c.at);
        }
        line.start = u16s[line.from];
        line.len = u16s[line.to] - line.start;
        line.h = (((above + below - SLACK).ceil()) * self.o.line_height).max(0.0);
        line.base = (line.h - (above + below)) * 0.5 + above;
        line.w = br.width;

        let room = width - indent;
        let spare = room - br.width;
        let (mut shift, mut stretch) = (indent, 0.0f32);
        match align {
            Align::Right => shift += spare.max(0.0),
            Align::Center => shift += (spare * 0.5).max(0.0),
            Align::Justify if !br.hard && spare > 0.0 => {
                let mut last = br.to;
                while last > br.from && is_space(chars[last - 1].cp) {
                    last -= 1;
                }
                let spaces = chars[br.from..last].iter().filter(|c| c.cp == ' ' || c.cp == '\u{A0}').count();
                stretch = if spaces > 0 { spare / spaces as f32 } else { 0.0 };
            }
            _ => {}
        }
        line.x = x0 + shift;
        line.g0 = self.out.glyphs.len();
        let mut pen = 0.0f32;
        for c in &chars[br.from..br.to] {
            let mut advance = if c.cp == '\t' { self.tab_advance(c, pen) } else { c.advance };
            if c.cp == ' ' || c.cp == '\u{A0}' {
                advance += stretch;
            }
            let shown = !(zero_width(c.cp) || c.cp == '\t' || c.picture.is_some());
            self.out.glyphs.push(Glyph {
                x: line.x + pen,
                advance,
                cp: shown.then_some(c.cp),
                at: c.at,
                look: c.look,
                link: c.link,
                picture: c.picture,
                height: c.height,
            });
            pen += advance;
        }
        if br.hyphen
            && let Some(&last) = self.out.glyphs.last()
        {
            let advance = self.hyphen_width(&chars[br.to - 1]);
            self.out.glyphs.push(Glyph { x: line.x + br.width - advance, advance, cp: Some('-'), picture: None, ..last });
        }
        line.g1 = self.out.glyphs.len();
        line.repeat = self.repeating;
        line
    }

    // -- blocks -----------------------------------------------------------------------------

    fn text_block(&mut self, index: usize, x0: f32, x1: f32) {
        let flow = self.flow;
        let b = &flow.blocks[index];
        let s = &self.styles[b.node];
        let width = x1 - x0;

        // A block with nothing in it takes no room, except as a blank line of preformatted
        // text.
        if b.text.is_empty() && b.marker.is_none() && !preserves(s.white_space) && s.white_space != WhiteSpace::PreLine {
            let y = self.y + self.margin();
            let g = self.out.glyphs.len();
            let line = Line { block: index, x: x0, y, base: y, page: self.page, g0: g, g1: g, repeat: self.repeating, ..Line::default() };
            self.out.blocks[index] = BlockBox { top: y, bottom: y };
            self.out.lines.push(line);
            return;
        }

        let indent = resolve(s.text_indent, width);
        let chars = self.characters(index, width);
        let mut broken = self.break_lines(&chars, width, indent);
        // A <br> at the very end of a block ends its line and starts none.
        if broken.is_empty() {
            broken.push(Broken { from: 0, to: 0, width: 0.0, hyphen: false, hard: true });
        }

        let align = if self.o.justify { Align::Justify } else { s.align };
        let mut u16s = vec![0usize; b.text.len() + 1];
        for (i, c) in b.text.iter().enumerate() {
            u16s[i + 1] = u16s[i] + c.len_utf16();
        }
        let lines: Vec<Line> = broken
            .iter()
            .enumerate()
            .map(|(i, br)| self.make_line(index, &chars, &u16s, br, x0, width, if i > 0 { 0.0 } else { indent }, align))
            .collect();

        let count = lines.len();
        let orphans = usize::from(s.orphans).max(1);
        let widows = usize::from(s.widows).max(1);
        if self.force {
            self.forced_break();
        }
        let mut next = 0;
        while next < count {
            let mut fit = 0;
            let mut tall = 0.0f32;
            while next + fit < count && self.fits(tall + lines[next + fit].h) {
                tall += lines[next + fit].h;
                fit += 1;
            }
            let left = count - next;
            let mut take = fit;
            if fit < left {
                take = fit.min(left.saturating_sub(widows));
                if next == 0 && take < orphans {
                    take = 0;
                }
                if take < 1 {
                    if !self.at_top() {
                        self.break_page();
                        continue;
                    }
                    take = fit.max(1); // no page could do better
                }
            }
            for _ in 0..take {
                let mut line = lines[next];
                line.y = self.place(line.h);
                line.base += line.y;
                line.page = self.page;
                if next == 0 {
                    self.out.blocks[index].top = line.y;
                    if let Some((kind, number)) = b.marker {
                        let look = self.look(b.node);
                        self.out.markers.push(Marker { line: self.out.lines.len(), look, kind, number, right: x0 });
                    }
                }
                self.y += line.h;
                self.out.blocks[index].bottom = self.y;
                self.out.lines.push(line);
                next += 1;
            }
            if next < count {
                self.break_page();
            }
        }
    }

    fn pads(&self, node: NodeId) -> bool {
        let n = &self.dom.nodes[node];
        element(n, "ul") || element(n, "ol") || element(n, "menu") || element(n, "dir")
    }

    /// CSS 2.1 10.3: the widths across a block in a column `room` wide.
    fn across(&self, node: NodeId, room: f32, replaced: Option<f32>) -> Across {
        let s = &self.styles[node];
        let pads = self.pads(node);
        let mut left = resolve(s.margin[css::LEFT], room);
        let right = resolve(s.margin[css::RIGHT], room);
        let inner_left = s.border_width[css::LEFT] + if pads { resolve(s.padding[css::LEFT], room) } else { 0.0 };
        let inner_right = s.border_width[css::RIGHT] + if pads { resolve(s.padding[css::RIGHT], room) } else { 0.0 };
        let taken = left + right + inner_left + inner_right;
        let sized = !s.width.is_auto || replaced.is_some();
        let mut width = match replaced {
            Some(w) => w,
            None => {
                let w = if s.width.is_auto { room - taken } else { resolve(s.width, room) };
                if s.max_width.is_auto { w } else { w.min(resolve(s.max_width, room)) }
            }
        };
        width = width.max(1.0);
        if sized || width < room - taken {
            let spare = (room - width - inner_left - inner_right).max(0.0);
            let (la, ra) = (s.margin[css::LEFT].is_auto, s.margin[css::RIGHT].is_auto);
            if la && ra {
                left = spare * 0.5;
            } else if la {
                left = (spare - right).max(0.0);
            }
        }
        Across { left, inner_left, inner_right, width }
    }

    fn boxed(&mut self, node: NodeId, children: &[Tree], x0: f32, x1: f32) {
        let dom = self.dom;
        let s = &self.styles[node];
        let n = &dom.nodes[node];
        let room = x1 - x0;

        if s.break_before == css::Break::Always {
            self.force = true;
        }
        if self.force {
            self.forced_break();
        }

        if element(n, "hr") {
            self.rule(node, children, x0, x1);
        } else if s.display == Display::Table {
            // The wrapper: its margins go around the captions and the grid, which does its
            // own widths and borders.
            self.add_margin(resolve(s.margin[css::TOP], room));
            self.children(children, x0, x1);
            self.add_margin(resolve(s.margin[css::BOTTOM], room));
        } else {
            let replaced = if element(n, "img") { self.picture_size(node, room).map(|(w, _)| w) } else { None };
            let a = self.across(node, room, replaced);
            let pads = self.pads(node);
            let pt = if pads { resolve(s.padding[css::TOP], room) } else { 0.0 };
            let pb = if pads { resolve(s.padding[css::BOTTOM], room) } else { 0.0 };
            let above = s.border_width[css::TOP] + pt;
            let under = s.border_width[css::BOTTOM] + pb;

            let mut b = frame_of(s);
            b.x0 = x0 + a.left;
            b.x1 = b.x0 + a.inner_left + a.width + a.inner_right;
            let is_root = element(n, "html") || element(n, "body");
            if is_root && b.background.is_some() {
                self.out.background = b.background.take();
            }
            let content = b.x0 + a.inner_left;
            let index = self.out.frames.len();
            self.out.frames.push(b);
            self.add_margin(resolve(s.margin[css::TOP], room));
            self.unplaced.push(index);
            let sized = !s.height.is_auto && !s.height.percent && !element(n, "img") && !is_root;
            if above > 0.0 {
                self.place(above);
                self.y += above;
            }
            self.children(children, content, content + a.width);
            let waiting = self.unplaced.iter().position(|&i| i == index);
            if under > 0.0 || sized {
                if waiting.is_some() {
                    self.place(0.0);
                }
                if under > 0.0 {
                    self.place(under);
                }
                if sized {
                    self.flush_margin();
                    self.y = self.out.frames[index].y0 + above + resolve(s.height, 0.0) + under;
                    self.page = self.page.max(self.page_at(self.y));
                } else {
                    self.y += under;
                }
                self.out.frames[index].y1 = self.y;
            } else if let Some(at) = waiting {
                self.unplaced.remove(at); // empty: its margins go through it
            } else {
                self.out.frames[index].y1 = self.y;
            }
            self.add_margin(resolve(s.margin[css::BOTTOM], room));
        }

        if s.break_after == css::Break::Always {
            self.force = true;
        }
    }

    fn rule(&mut self, node: NodeId, children: &[Tree], x0: f32, x1: f32) {
        let s = &self.styles[node];
        let room = x1 - x0;
        let width = if s.width.is_auto { room } else { resolve(s.width, room).max(1.0) };
        let thick = s.border_width[css::TOP].max(resolve(s.height, 0.0));
        let left = match self.dom.nodes[node].attr("align") {
            Some("left") => x0,
            Some("right") => x1 - width,
            _ => x0 + (room - width) * 0.5,
        };
        self.add_margin(resolve(s.margin[css::TOP], room));
        let y = self.place(thick);
        if s.visible && thick > 0.0 {
            self.out.frames.push(Frame {
                x0: left,
                x1: left + width,
                y0: y,
                y1: y + thick,
                background: Some(s.border_color[css::TOP]),
                ..Frame::default()
            });
        }
        for c in children {
            if let Tree::Leaf(Item::Block(block)) = *c {
                let g = self.out.glyphs.len();
                self.out.lines.push(Line {
                    block,
                    x: left,
                    y,
                    base: y,
                    h: thick,
                    page: self.page,
                    g0: g,
                    g1: g,
                    repeat: self.repeating,
                    ..Line::default()
                });
                self.out.blocks[block] = BlockBox { top: y, bottom: y + thick };
            }
        }
        self.y += thick;
        self.add_margin(resolve(s.margin[css::BOTTOM], room));
    }

    fn item(&mut self, t: &Tree, x0: f32, x1: f32) {
        match t {
            Tree::Leaf(Item::Block(i)) => self.text_block(*i, x0, x1),
            Tree::Leaf(Item::Table(i)) => self.table(*i, x0, x1),
            Tree::Element { node, children } => self.boxed(*node, children, x0, x1),
        }
    }

    /// The page of the first and the last thing placed from line `from` on.
    fn span_of(&self, from: usize) -> Option<(i32, i32)> {
        self.out.lines[from..]
            .iter()
            .filter(|l| l.h > 0.0 && !l.repeat)
            .fold(None, |span, l| Some(span.map_or((l.page, l.page), |(a, b): (i32, i32)| (a.min(l.page), b.max(l.page)))))
    }

    fn left_behind(&self, frame: usize, first_page: i32) -> bool {
        self.out
            .frames
            .get(frame)
            .is_some_and(|b| b.paints() && b.y1 > b.y0 && b.y0 < self.page_top(first_page) - self.o.margin)
    }

    fn children(&mut self, items: &[Tree], x0: f32, x1: f32) {
        let styles = self.styles;
        let style_of = |t: &Tree| match t {
            Tree::Element { node, .. } => Some(&styles[*node]),
            Tree::Leaf(_) => None,
        };
        // What was there before the previous child, should it have to move to stay with
        // this one (break-after: avoid).
        let mut previous: Option<State> = None;
        for (i, c) in items.iter().enumerate() {
            let before = self.save();
            self.item(c, x0, x1);
            if !self.paged {
                continue;
            }
            let mut span = self.span_of(before.lines);

            // Once more from the next page: break-inside: avoid, if it fits one; and a box
            // whose border or background would be left behind with all it holds on the page
            // after.
            if let Some((first, last)) = span
                && self.retries > 0
                && before.y > self.page_top(before.page) + SLACK
                && (self.left_behind(before.frames, first)
                    || (first != last
                        && style_of(c).is_some_and(|s| s.break_inside == css::Break::Avoid)
                        && self.y - self.out.lines[before.lines].y <= self.page_room()))
            {
                self.retries -= 1;
                self.restore(&before);
                self.force = true;
                self.item(c, x0, x1);
                span = self.span_of(before.lines);
            }

            if let (Some((first, _)), Some(back)) = (span, &previous)
                && self.retries > 0
                && (style_of(&items[i - 1]).is_some_and(|s| s.break_after == css::Break::Avoid)
                    || style_of(c).is_some_and(|s| s.break_before == css::Break::Avoid))
            {
                // The previous child ended on an earlier page than this begins.
                let previous_last = self.out.lines[back.lines..before.lines]
                    .iter()
                    .filter(|l| l.h > 0.0 && !l.repeat)
                    .map(|l| l.page)
                    .max();
                if previous_last.is_some_and(|p| first > p) && back.y > self.page_top(back.page) + SLACK {
                    self.retries -= 1;
                    let back = back.clone();
                    self.restore(&back);
                    self.force = true;
                    self.item(&items[i - 1], x0, x1);
                    self.item(c, x0, x1);
                }
            }
            previous = span.is_some().then_some(before);
        }
    }

    // -- the box tree -----------------------------------------------------------------------

    /// The elements that are boxes around `node`, outermost first, inside `root`.
    fn chain(&self, node: NodeId, root: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut at = Some(node);
        while let Some(i) = at.filter(|&i| i != 0 && i != root) {
            let d = self.styles[i].display;
            if self.dom.nodes[i].kind == Kind::Element
                && !matches!(d, Display::Inline | Display::RowGroup | Display::Row | Display::Cell)
            {
                out.push(i);
            }
            at = self.dom.nodes[i].parent;
        }
        out.reverse();
        out
    }

    fn tree(&self, items: &[Item], root: NodeId) -> Vec<Tree> {
        // The elements open around the last item, each with what it holds so far.
        let mut open: Vec<(NodeId, Vec<Tree>)> = Vec::new();
        let mut top = Vec::new();
        fn close(open: &mut Vec<(NodeId, Vec<Tree>)>, top: &mut Vec<Tree>, keep: usize) {
            while open.len() > keep {
                let Some((node, children)) = open.pop() else { break };
                let holder = open.last_mut().map_or(&mut *top, |o| &mut o.1);
                holder.push(Tree::Element { node, children });
            }
        }
        for &item in items {
            let node = match item {
                Item::Block(i) => self.flow.blocks[i].node,
                Item::Table(i) => self.flow.tables[i].node,
            };
            let around = self.chain(node, root);
            let keep = open.iter().zip(&around).take_while(|(o, a)| o.0 == **a).count();
            close(&mut open, &mut top, keep);
            open.extend(around[keep..].iter().map(|&n| (n, Vec::new())));
            open.last_mut().map_or(&mut top, |o| &mut o.1).push(Tree::Leaf(item));
        }
        close(&mut open, &mut top, 0);
        top
    }

    // -- tables -----------------------------------------------------------------------------

    fn cell_edges(&self, node: Option<NodeId>, room: f32) -> [f32; 4] {
        match node {
            Some(node) => {
                let s = &self.styles[node];
                std::array::from_fn(|side| s.border_width[side] + resolve(s.padding[side], room))
            }
            None => [0.0; 4],
        }
    }

    /// What a box of a column would like to be across, and the least it can be.
    fn measure(&mut self, t: &Tree) -> Widths {
        let mut w = Widths::default();
        match t {
            Tree::Leaf(Item::Block(index)) => {
                let chars = self.characters(*index, UNBOUNDED);
                let at = self.opportunities(&chars);
                let (mut line, mut word, mut spaces, mut word_spaces) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
                for (i, c) in chars.iter().enumerate() {
                    let adv = if c.cp == '\t' { self.tab_advance(c, line) } else { c.advance };
                    match at[i] {
                        LineBreak::Mandatory => (line, word, spaces, word_spaces) = (0.0, 0.0, 0.0, 0.0),
                        LineBreak::Allowed => (word, word_spaces) = (0.0, 0.0),
                        LineBreak::None => {}
                    }
                    if is_space(c.cp) || c.cp == LINE_BREAK {
                        spaces += adv;
                        word_spaces += adv;
                        continue;
                    }
                    line += spaces + adv;
                    word += word_spaces + adv;
                    (spaces, word_spaces) = (0.0, 0.0);
                    w.max = w.max.max(line);
                    w.min = w.min.max(word);
                }
                let indent = resolve(self.styles[self.flow.blocks[*index].node].text_indent, 0.0).max(0.0);
                w.min += indent;
                w.max += indent;
            }
            Tree::Leaf(Item::Table(index)) => return self.table_widths(*index),
            Tree::Element { node, children } => {
                for c in children {
                    let inner = self.measure(c);
                    w.take(inner);
                }
                let s = &self.styles[*node];
                if s.display != Display::Table {
                    let a = self.across(*node, 0.0, None);
                    let edges = a.inner_left + a.inner_right + resolve(s.margin[css::LEFT], 0.0) + resolve(s.margin[css::RIGHT], 0.0);
                    if !s.width.is_auto && !s.width.percent {
                        let m = w.min.max(resolve(s.width, 0.0));
                        (w.min, w.max) = (m, m);
                    }
                    w.min += edges;
                    w.max += edges;
                }
            }
        }
        w
    }

    fn columns(&mut self, index: usize) -> Columns {
        let flow = self.flow;
        let t = &flow.tables[index];
        let ts = &self.styles[t.node];
        let spacing = if ts.border_collapse { 0.0 } else { ts.border_spacing };
        let mut out = Columns { widths: vec![Widths::default(); t.columns], fixed: vec![0.0; t.columns], percent: vec![0.0; t.columns] };
        let mut of_cell = vec![Widths::default(); t.cells.len()];
        for (k, c) in t.cells.iter().enumerate() {
            let inside = self.tree(&c.items, c.node.unwrap_or(t.node));
            let mut w = Widths::default();
            for item in &inside {
                let inner = self.measure(item);
                w.take(inner);
            }
            let p = self.cell_edges(c.node, 0.0);
            let edges = p[css::LEFT] + p[css::RIGHT];
            w.min += edges;
            w.max += edges;
            if let Some(node) = c.node {
                let said = self.styles[node].width;
                if !said.is_auto && c.columns == 1 {
                    let slot = if said.percent { &mut out.percent } else { &mut out.fixed };
                    let value = (said.value + if said.percent { 0.0 } else { edges }).min(MOST);
                    slot[c.column] = slot[c.column].max(value);
                }
            }
            of_cell[k] = w;
            if c.columns == 1 {
                out.widths[c.column].take(w);
            }
        }
        // <col width>, in the order the columns come.
        let dom = self.dom;
        let mut cols: Vec<NodeId> = Vec::new();
        for i in dom.children(t.node) {
            if element(&dom.nodes[i], "col") {
                cols.push(i);
            } else if element(&dom.nodes[i], "colgroup") {
                cols.extend(dom.children(i).filter(|&j| element(&dom.nodes[j], "col")));
            }
        }
        let mut column = 0;
        for node in cols {
            let span = dom.nodes[node].attr("span").and_then(|a| a.trim().parse::<usize>().ok()).unwrap_or(1).clamp(1, 1000);
            let said = self.styles[node].width;
            for _ in 0..span {
                if column >= t.columns {
                    break;
                }
                if !said.is_auto {
                    let slot = if said.percent { &mut out.percent } else { &mut out.fixed };
                    slot[column] = slot[column].max(said.value.min(MOST));
                }
                column += 1;
            }
        }
        for (k, c) in t.cells.iter().enumerate() {
            if c.columns == 1 {
                continue;
            }
            let gaps = spacing * (c.columns - 1) as f32;
            spread(&mut out.widths[c.column..c.column + c.columns], of_cell[k].min - gaps, true);
            spread(&mut out.widths[c.column..c.column + c.columns], of_cell[k].max - gaps, false);
        }
        for w in &mut out.widths {
            w.max = w.max.max(w.min);
        }
        out
    }

    fn table_edges(&self, index: usize) -> f32 {
        let t = &self.flow.tables[index];
        let s = &self.styles[t.node];
        let spacing = if s.border_collapse { 0.0 } else { s.border_spacing };
        s.border_width[css::LEFT] + s.border_width[css::RIGHT] + spacing * (t.columns + 1) as f32
    }

    fn table_widths(&mut self, index: usize) -> Widths {
        if let Some(w) = self.measured[index] {
            return w;
        }
        if self.nesting >= TABLES {
            return Widths::default();
        }
        self.nesting += 1;
        let c = self.columns(index);
        self.nesting -= 1;
        let mut w = Widths::default();
        for (i, width) in c.widths.iter().enumerate() {
            w.min += width.min.max(c.fixed[i]);
            w.max += if c.fixed[i] > 0.0 { width.min.max(c.fixed[i]) } else { width.max };
        }
        let s = &self.styles[self.flow.tables[index].node];
        let edges = self.table_edges(index);
        w.min += edges;
        w.max += edges;
        if !s.width.is_auto && !s.width.percent {
            let m = w.min.max(resolve(s.width, 0.0));
            (w.min, w.max) = (m, m);
        }
        self.measured[index] = Some(w);
        w
    }

    fn cell_frame(&self, table: NodeId, c: &flow::Cell) -> Frame {
        let Some(node) = c.node else { return Frame::default() };
        let s = &self.styles[node];
        let mut b = frame_of(s);
        // A row's or a row group's background shows through its cells.
        let mut at = self.dom.nodes[node].parent;
        while let Some(i) = at.filter(|&i| i != table && b.background.is_none()) {
            b.background = self.styles[i].background;
            at = self.dom.nodes[i].parent;
        }
        if self.styles[table].border_collapse {
            // Neighbours share a line: each draws its right and bottom.
            if c.column > 0 {
                b.border[css::LEFT] = 0.0;
            }
            if c.row > 0 {
                b.border[css::TOP] = 0.0;
            }
        }
        b
    }

    fn shift(&mut self, p: &Placed, dy: f32) {
        // Each block once: its lines are together.
        let mut block = None;
        for line in &mut self.out.lines[p.lines..p.lines_end] {
            line.y += dy;
            line.base += dy;
            if block != Some(line.block) {
                block = Some(line.block);
                self.out.blocks[line.block].top += dy;
                self.out.blocks[line.block].bottom += dy;
            }
        }
        for b in &mut self.out.frames[p.frame + 1..p.frames_end] {
            b.y0 += dy;
            b.y1 += dy;
        }
    }

    /// One row from where the cursor is; rowspan cells are carried in `open`.
    fn row(&mut self, g: &Grid, r: usize, open: &mut Vec<Placed>) {
        let flow = self.flow;
        let t = &flow.tables[g.table];
        let top = self.y;
        let page = self.page;
        let mut bottom = top;
        let mut end_page = page;
        for &k in &g.rows[r] {
            let c = &t.cells[k];
            let x = g.x[c.column];
            let width = g.x[c.column + c.columns - 1] + g.w[c.column + c.columns - 1] - x;
            let p = self.cell_edges(c.node, width);
            self.y = top;
            self.page = page;
            (self.plus, self.minus) = (0.0, 0.0);
            let frame = self.out.frames.len();
            let mut b = self.cell_frame(t.node, c);
            b.x0 = x;
            b.x1 = x + width;
            b.y0 = top;
            self.out.frames.push(b);
            let lines = self.out.lines.len();
            self.y += p[css::TOP];
            let inside = self.tree(&c.items, c.node.unwrap_or(t.node));
            let left = x + p[css::LEFT];
            self.children(&inside, left, (left + 1.0).max(x + width - p[css::RIGHT]));
            self.flush_margin(); // a cell's margins stay in it
            self.force = false;
            self.y += p[css::BOTTOM];
            if let Some(node) = c.node {
                let h = self.styles[node].height;
                if !h.is_auto && !h.percent {
                    self.y = self.y.max(top + resolve(h, 0.0) + p[css::TOP] + p[css::BOTTOM]);
                }
            }
            end_page = end_page.max(self.page);
            open.push(Placed {
                cell: k,
                frame,
                lines,
                lines_end: self.out.lines.len(),
                frames_end: self.out.frames.len(),
                end: self.y,
                last_row: c.row + c.rows - 1,
                first_page: page,
                end_page: self.page,
            });
        }
        for p in open.iter().filter(|p| p.last_row <= r) {
            bottom = bottom.max(p.end);
        }
        // The row's own height.
        if let Some(node) = g.rows[r].iter().find_map(|&k| t.cells[k].node)
            && let Some(tr) = self.dom.nodes[node].parent
        {
            let h = self.styles[tr].height;
            if !h.is_auto && !h.percent {
                bottom = bottom.max(top + resolve(h, 0.0));
            }
        }
        self.y = bottom;
        self.page = end_page.max(self.page_at(bottom));
        let (done, rest): (Vec<Placed>, Vec<Placed>) = std::mem::take(open).into_iter().partition(|p| p.last_row <= r);
        *open = rest;
        for p in done {
            self.out.frames[p.frame].y1 = bottom;
            if let Some(node) = t.cells[p.cell].node
                && p.first_page == p.end_page
            {
                let spare = bottom - p.end;
                match self.styles[node].valign {
                    VAlign::Middle if spare > 0.0 => self.shift(&p, spare * 0.5),
                    VAlign::Bottom if spare > 0.0 => self.shift(&p, spare),
                    _ => {}
                }
            }
        }
    }

    fn header_row(&self, t: &flow::Table, row: usize) -> bool {
        let Some(node) = t.cells.iter().filter(|c| c.row == row).find_map(|c| c.node) else { return false };
        let group = self.dom.nodes[node].parent.and_then(|tr| self.dom.nodes[tr].parent);
        group.is_some_and(|g| element(&self.dom.nodes[g], "thead"))
    }

    /// A table too deep to be one: its blocks one under another, without recursion.
    fn stacked(&mut self, index: usize, x0: f32, x1: f32) {
        let flow = self.flow;
        let mut open = vec![Item::Table(index)];
        while let Some(item) = open.pop() {
            match item {
                Item::Block(i) => self.text_block(i, x0, x1),
                Item::Table(i) => open.extend(flow.tables[i].cells.iter().rev().flat_map(|c| c.items.iter().rev().copied())),
            }
        }
    }

    fn table(&mut self, index: usize, x0: f32, x1: f32) {
        if self.nesting >= TABLES {
            self.stacked(index, x0, x1);
            return;
        }
        self.nesting += 1;
        self.grid_table(index, x0, x1);
        self.nesting -= 1;
    }

    fn grid_table(&mut self, index: usize, x0: f32, x1: f32) {
        let flow = self.flow;
        let t = &flow.tables[index];
        let s = &self.styles[t.node];
        let room = x1 - x0;
        let ml = resolve(s.margin[css::LEFT], room);
        let mr = resolve(s.margin[css::RIGHT], room);
        let bl = s.border_width[css::LEFT];
        let c = self.columns(index);
        let edges = self.table_edges(index);

        let stated = !s.width.is_auto;
        let (mut least, mut most, mut by_percent) = (0.0f32, 0.0f32, 0.0f32);
        for (i, w) in c.widths.iter().enumerate() {
            least += w.min.max(c.fixed[i]);
            most += if c.fixed[i] > 0.0 { w.min.max(c.fixed[i]) } else { w.max };
            if c.percent[i] > 0.0 {
                by_percent = by_percent.max(w.max * 100.0 / c.percent[i]);
            }
        }
        let avail = room - ml - mr - edges;
        let total = if stated { resolve(s.width, room) - edges } else { most.max(by_percent).min(avail) };
        let total = total.max(least);

        let w = column_widths(&c, total, stated);
        let spacing = if s.border_collapse { 0.0 } else { s.border_spacing };
        let width = edges + w.iter().sum::<f32>();

        let align = self.dom.nodes[t.node].attr("align");
        let (auto_l, auto_r) = (s.margin[css::LEFT].is_auto, s.margin[css::RIGHT].is_auto);
        let left = if align == Some("center") || (auto_l && auto_r) {
            x0 + ((room - width) * 0.5).max(0.0)
        } else if align == Some("right") || auto_l {
            x0 + (room - width - mr).max(0.0)
        } else {
            x0 + ml
        };

        let mut x = left + bl + spacing;
        let xs: Vec<f32> = w
            .iter()
            .map(|&width| {
                let at = x;
                x += width + spacing;
                at
            })
            .collect();
        let mut rows = vec![Vec::new(); t.rows];
        for (k, cell) in t.cells.iter().enumerate() {
            rows[cell.row].push(k);
        }
        let g = Grid { table: index, x: xs, w, spacing, rows };

        let above = s.border_width[css::TOP] + g.spacing;
        let under = s.border_width[css::BOTTOM] + g.spacing;
        self.place(above);
        let frame = self.out.frames.len();
        let mut b = frame_of(s);
        b.x0 = left;
        b.x1 = left + width;
        b.y0 = self.y;
        self.out.frames.push(b);
        self.y += above;

        let mut header = 0;
        while header < t.rows && self.header_row(t, header) {
            header += 1;
        }
        let mut header_height = 0.0f32;

        let mut open = Vec::new();
        for r in 0..t.rows {
            let before = self.save();
            let was_open = open.clone();
            if self.force {
                self.forced_break();
            }
            self.row(&g, r, &mut open);
            // A row that crossed a page starts on the next, if a page can hold it.
            if self.paged && self.page != before.page && before.y > self.page_top(before.page) + above + SLACK && self.retries > 0 {
                let mut content = self.y - before.y.max(self.page_top(self.page));
                if self.out.lines.len() > before.lines {
                    content = self.y - self.out.lines[before.lines].y;
                }
                let repeat = header > 0 && r >= header && header_height < self.page_room() * 0.5;
                if content <= self.page_room() - if repeat { header_height } else { 0.0 } {
                    self.retries -= 1;
                    self.restore(&before);
                    open = was_open;
                    self.break_page();
                    if repeat {
                        self.repeating = true;
                        let mut head = Vec::new();
                        for h in 0..header {
                            self.row(&g, h, &mut head);
                            self.y += g.spacing;
                        }
                        self.repeating = false;
                    }
                    self.row(&g, r, &mut open);
                }
            }
            self.y += g.spacing;
            if r < header {
                header_height = self.y - before.y;
            }
        }
        if t.rows > 0 {
            self.y -= g.spacing;
        }
        self.y += under;
        self.out.frames[frame].y1 = self.y;
    }

    // -- the end ----------------------------------------------------------------------------

    fn finish(&mut self) {
        let mut last = 0;
        if self.paged {
            for l in self.out.lines.iter().filter(|l| l.h > 0.0) {
                last = last.max(l.page);
            }
            for b in &self.out.frames {
                if b.y1 > b.y0 && b.paints() {
                    last = last.max(self.page_at(b.y1 - 2.0 * SLACK));
                }
            }
        }
        self.out.pages = last.saturating_add(1);
    }
}

fn frame_of(s: &Style) -> Frame {
    Frame {
        background: s.background.filter(|_| s.visible),
        border: s.border_width,
        style: if s.visible { s.border_style } else { [BorderStyle::None; 4] },
        color: s.border_color,
        ..Frame::default()
    }
}

/// How far a picture reaches under the baseline (CSS vertical-align).
pub(crate) fn picture_drop(v: VAlign, h: f32, strut: &Look) -> f32 {
    match v {
        VAlign::Middle => (h * 0.5 - strut.px * 0.25).max(0.0),
        VAlign::Top => (h - strut.ascent).max(0.0),
        VAlign::Bottom => h.min(strut.below),
        _ => 0.0,
    }
}

/// Widens the columns a spanning cell covers until they hold what it needs.
fn spread(w: &mut [Widths], need: f32, least: bool) {
    let have: f32 = w.iter().map(|c| if least { c.min } else { c.max }).sum();
    let weight: f32 = w.iter().map(|c| c.max).sum();
    if need <= have {
        return;
    }
    let count = w.len() as f32;
    for c in w {
        let share = if weight > 0.0 { c.max / weight } else { 1.0 / count };
        let slot = if least { &mut c.min } else { &mut c.max };
        *slot += (need - have) * share;
    }
}

/// CSS 2.1 17.5.2.2, with the room shared as browsers do: each column its least, and what is
/// left by how much more each would like.
fn column_widths(c: &Columns, total: f32, stated: bool) -> Vec<f32> {
    let mut w = vec![0.0f32; c.widths.len()];
    let mut free = Vec::new();
    let mut taken = 0.0f32;
    for (i, width) in w.iter_mut().enumerate() {
        let want = if c.percent[i] > 0.0 { c.percent[i] * total / 100.0 } else { c.fixed[i] };
        if want > 0.0 {
            *width = want.max(c.widths[i].min);
            taken += *width;
        } else {
            free.push(i);
        }
    }
    let least: f32 = free.iter().map(|&i| c.widths[i].min).sum();
    let most: f32 = free.iter().map(|&i| c.widths[i].max).sum();
    let rest = total - taken;
    for &i in &free {
        let cw = c.widths[i];
        w[i] = if rest >= most {
            cw.max + (rest - most) * if most > 0.0 { cw.max / most } else { 1.0 / free.len() as f32 }
        } else if rest > least {
            cw.min + (rest - least) * (cw.max - cw.min) / (most - least)
        } else {
            cw.min
        };
    }
    if free.is_empty() && stated && taken > 0.0 && taken < total {
        for v in &mut w {
            *v *= total / taken;
        }
    }
    w
}
