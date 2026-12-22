//! [`Document`]: the parser, the cascade, the model and the layout put together, and what is
//! asked of a laid-out document -- painting, hit testing, positions (DIL's dil_document.cpp).

use crate::layout::{self, Frame, Glyph, Laid, Line, Marker, picture_drop};
use crate::flow::{self, Flow, LINE_BREAK};
use crate::html_dom::{Dom, NodeId};
use crate::style::{self as css, BorderStyle, ListType, Style, VAlign};
use crate::{BlockInfo, Img, LineInfo, Options, Pictures, html_tree, source_painter};
use rdil_render::draw::{ClipRect, Corners, DrawList, Flush, Vec2};
use rdil_render::font;
use rdil_text::ucase;

fn rect(dl: &mut DrawList, a: Vec2, b: Vec2, col: u32) {
    dl.add_rect_filled(a, b, col, Corners::all(0.0), Flush::default());
}

fn roman(mut n: i64) -> String {
    const STEPS: [(i64, &str); 13] = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut out = String::new();
    for (value, digits) in STEPS {
        while n >= value {
            out.push_str(digits);
            n -= value;
        }
    }
    out
}

/// What a numbered marker says (CSS Counter Styles: out of range, decimal).
fn marker_text(kind: ListType, n: i64) -> String {
    let mut out = match kind {
        ListType::LowerRoman | ListType::UpperRoman if (1..=3999).contains(&n) => roman(n),
        ListType::LowerAlpha | ListType::UpperAlpha if n >= 1 => {
            let mut letters = Vec::new();
            let mut k = n;
            while k > 0 {
                letters.push(b'a' + ((k - 1) % 26) as u8);
                k = (k - 1) / 26;
            }
            letters.iter().rev().map(|&b| char::from(b)).collect()
        }
        _ => n.to_string(),
    };
    if matches!(kind, ListType::UpperRoman | ListType::UpperAlpha) {
        out.make_ascii_uppercase();
    }
    out.push('.');
    out
}

/// One side of a box's border, along the strip from a to b.
fn draw_edge(dl: &mut DrawList, a: Vec2, b: Vec2, style: BorderStyle, color: u32, across: bool) {
    if b.x <= a.x || b.y <= a.y || style == BorderStyle::None || color >> 24 == 0 {
        return;
    }
    let thick = if across { b.y - a.y } else { b.x - a.x };
    let length = if across { b.x - a.x } else { b.y - a.y };
    let mut piece = |from: f32, to: f32, inner0: f32, inner1: f32| {
        if across {
            rect(dl, Vec2::new(a.x + from, a.y + inner0), Vec2::new(a.x + to, a.y + inner1), color);
        } else {
            rect(dl, Vec2::new(a.x + inner0, a.y + from), Vec2::new(a.x + inner1, a.y + to), color);
        }
    };
    match style {
        BorderStyle::Double if thick >= 3.0 => {
            piece(0.0, length, 0.0, (thick / 3.0).floor());
            piece(0.0, length, thick - (thick / 3.0).floor(), thick);
        }
        BorderStyle::Dashed | BorderStyle::Dotted => {
            let dash = if style == BorderStyle::Dashed { thick * 3.0 } else { thick }.max(1.0);
            let mut at = 0.0;
            while at < length {
                piece(at, (at + dash).min(length), 0.0, thick);
                at += dash * 2.0;
            }
        }
        _ => piece(0.0, length, 0.0, thick),
    }
}

/// What the column is drawn through: (x, y) of the column at `origin`, every unit `scale`.
#[derive(Clone, Copy)]
struct View {
    origin: Vec2,
    scale: f32,
}

impl View {
    fn at(self, x: f32, y: f32) -> Vec2 {
        Vec2::new(self.origin.x + x * self.scale, self.origin.y + y * self.scale)
    }
}

/// `top` and `bottom`: the part of the column being shown.
fn draw_frame(dl: &mut DrawList, b: &Frame, top: f32, bottom: f32, v: View) {
    let (y0, y1) = (b.y0.max(top), b.y1.min(bottom));
    if y1 <= y0 {
        return;
    }
    if let Some(background) = b.background {
        rect(dl, v.at(b.x0, y0), v.at(b.x1, y1), background);
    }
    let edge = |dl: &mut DrawList, a: Vec2, z: Vec2, side: usize| {
        draw_edge(dl, a, z, b.style[side], b.color[side], side == css::TOP || side == css::BOTTOM);
    };
    if b.y0 >= top {
        edge(dl, v.at(b.x0, y0), v.at(b.x1, y1.min(y0 + b.border[css::TOP])), css::TOP);
    }
    if b.y1 <= bottom {
        edge(dl, v.at(b.x0, y0.max(y1 - b.border[css::BOTTOM])), v.at(b.x1, y1), css::BOTTOM);
    }
    edge(dl, v.at(b.x0, y0), v.at(b.x0 + b.border[css::LEFT], y1), css::LEFT);
    edge(dl, v.at(b.x1 - b.border[css::RIGHT], y0), v.at(b.x1, y1), css::RIGHT);
}

/// The document's insides.
#[derive(Default)]
struct State {
    pics: Pictures,
    opt: Options,
    dom: Dom,
    styles: Vec<Style>,
    flow: Flow,
    laid: Laid,
    styled: bool,
    done: bool,
}

impl State {
    fn ensure(&mut self) {
        if self.done {
            return;
        }
        if !self.styled {
            let env = css::Env {
                font_px: self.opt.font_px,
                text: self.opt.text,
                link: self.opt.link,
                page_w: self.opt.page_w,
                page_h: self.opt.page_h.max(0.0),
            };
            self.styles = css::compute(&self.dom, &env);
            self.flow = flow::build(&self.dom, &self.styles);
            self.styled = true;
        }
        self.laid = layout::run(&self.dom, &self.styles, &self.flow, &self.opt, &self.pics);
        self.done = true;
    }

    fn page_height(&self) -> f32 {
        if self.opt.page_h > 0.0 { self.opt.page_h } else { self.laid.height }
    }

    /// The block holding a position.
    fn block_at(&self, pos: usize) -> usize {
        self.flow.blocks.partition_point(|b| b.pos <= pos).saturating_sub(1)
    }

    /// The position before character `at` of a block.
    fn position(&self, block: usize, at: usize) -> i32 {
        let b = &self.flow.blocks[block];
        let units: usize = b.text.iter().take(at).map(|c| c.len_utf16()).sum();
        (b.pos + units) as i32
    }

    fn line_start(&self, l: &Line) -> i32 {
        (self.flow.blocks[l.block].pos + l.start) as i32
    }

    /// The line nearest a point: by height first, then across.
    fn line_near(&self, x: f32, y: f32) -> Option<&Line> {
        let mut best: Option<(&Line, f32, f32)> = None;
        for l in self.laid.lines.iter().filter(|l| l.h > 0.0) {
            let dy = if y < l.y {
                l.y - y
            } else if y >= l.y + l.h {
                y - (l.y + l.h) + 0.001
            } else {
                0.0
            };
            let right = l.x + l.w;
            let dx = if x < l.x {
                l.x - x
            } else if x > right {
                x - right
            } else {
                0.0
            };
            if best.is_none_or(|(_, by, bx)| dy < by || (dy == by && dx < bx)) {
                best = Some((l, dy, dx));
            }
        }
        best.map(|b| b.0)
    }

    /// The glyph at a point.
    fn glyph_at(&self, x: f32, y: f32) -> Option<&Glyph> {
        self.laid
            .lines
            .iter()
            .filter(|l| y >= l.y && y < l.y + l.h)
            .flat_map(|l| &self.laid.glyphs[l.g0..l.g1])
            .find(|g| x >= g.x && x < g.x + g.advance)
    }

    fn attribute(&self, node: NodeId, name: &str) -> String {
        self.dom.nodes[node].attr(name).unwrap_or("").to_string()
    }

    fn draw_picture(&self, dl: &mut DrawList, node: NodeId, a: Vec2, b: Vec2) {
        let href = self.dom.nodes[node].attr("src").unwrap_or("");
        if let Some(draw) = &self.pics.draw {
            draw(dl, href, a, b);
            return;
        }
        if let (Some(source), Some(painter)) = (&self.pics.source, source_painter())
            && painter(dl, &source(href), a, b) != 3
        {
            return;
        }
        dl.add_rect(a, b, 0xFFC0_C0C0, Corners::all(0.0), 1.0);
    }

    fn draw_marker(&self, dl: &mut DrawList, m: &Marker, l: &Line, v: View) {
        let look = &self.laid.looks[m.look];
        if !look.visible {
            return;
        }
        let base = v.origin.y + l.base * v.scale;
        let right = v.origin.x + (m.right - look.px * 0.5) * v.scale;
        let px = look.px * v.scale;
        if matches!(m.kind, ListType::Disc | ListType::Circle | ListType::Square) {
            let d = px * 0.35;
            let cy = base - px * 0.3;
            let centre = Vec2::new(right - d * 0.5, cy);
            let a = Vec2::new(centre.x - d * 0.5, cy - d * 0.5);
            let b = Vec2::new(centre.x + d * 0.5, cy + d * 0.5);
            match m.kind {
                ListType::Disc => dl.add_circle_filled(centre, d * 0.5, look.color, 0),
                ListType::Square => rect(dl, a, b, look.color),
                _ => dl.add_rect(a, b, look.color, Corners::all(d * 0.5), v.scale.max(1.0)),
            }
            return;
        }
        let text = marker_text(m.kind, m.number);
        let width: f32 = text.chars().map(|c| font::advance(look.face, c as u32, px)).sum();
        let mut x = right - width;
        for c in text.chars() {
            font::put_char(dl, look.face, px, c as u32, look.bold, look.slant, x, base, look.color);
            x += font::advance(look.face, c as u32, px);
        }
    }

    fn draw_line(&self, dl: &mut DrawList, l: &Line, v: View) {
        let base = v.origin.y + l.base * v.scale;
        let glyphs = &self.laid.glyphs[l.g0..l.g1];
        // Backgrounds first, so none covers a neighbour's ink.
        for g in glyphs {
            let look = &self.laid.looks[g.look];
            if let Some(background) = look.background
                && look.visible
                && g.picture.is_none()
            {
                rect(dl, v.at(g.x, l.y), v.at(g.x + g.advance, l.y + l.h), background);
            }
        }
        for g in glyphs {
            let look = &self.laid.looks[g.look];
            if !look.visible {
                continue;
            }
            let x = v.origin.x + g.x * v.scale;
            if let Some(picture) = g.picture {
                if g.advance <= 0.0 || g.height <= 0.0 {
                    continue;
                }
                let valign: VAlign = self.styles[picture].valign;
                let bottom = base + picture_drop(valign, g.height, look) * v.scale;
                self.draw_picture(dl, picture, Vec2::new(x, bottom - g.height * v.scale), Vec2::new(x + g.advance * v.scale, bottom));
                continue;
            }
            let Some(mut cp) = g.cp.filter(|&c| c != ' ' && c != '\u{A0}') else { continue };
            let mut px = look.px * v.scale;
            if look.small_caps {
                let up = char::from_u32(ucase::to_upper(cp as u32)).unwrap_or(cp);
                if up != cp {
                    cp = up;
                    px *= 0.7;
                }
            }
            font::put_char(dl, look.face, px, cp as u32, look.bold, look.slant, x, base - look.rise * v.scale, look.color);
        }
        // Underlines and strikes, over each stretch of one look.
        for stretch in glyphs.chunk_by(|a, b| a.look == b.look) {
            let look = &self.laid.looks[stretch[0].look];
            // Spaces left hanging at the end of a line are not lined.
            let x1 = stretch.iter().filter(|g| g.x < l.x + l.w - 0.01).map(|g| g.x + g.advance).next_back();
            let Some(x1) = x1.filter(|_| look.lines != 0 && look.visible) else { continue };
            let a = v.origin.x + stretch[0].x * v.scale;
            let b = v.origin.x + x1 * v.scale;
            let line_base = base - look.rise * v.scale;
            let mut deco = 0;
            if look.lines & css::UNDERLINE != 0 {
                deco |= font::UNDERLINE;
            }
            if look.lines & css::LINE_THROUGH != 0 {
                deco |= font::STRIKE_OUT;
            }
            font::draw_decoration(dl, look.face, look.px * v.scale, look.bold, deco, a, b, line_base, look.color);
            if look.lines & css::OVERLINE != 0 {
                let y = (line_base - look.ascent * v.scale + 0.5).floor();
                rect(dl, Vec2::new(a, y), Vec2::new(b, y + (look.px * v.scale / 16.0).max(1.0)), look.color);
            }
        }
    }

    /// Everything of the column between top and bottom; `page` when it is one page.
    fn draw(&self, dl: &mut DrawList, top: f32, bottom: f32, v: View, page: Option<i32>) {
        let shown = |l: &Line| match page {
            Some(p) => l.page == p,
            None => l.y + l.h > top && l.y < bottom,
        };
        for b in &self.laid.frames {
            // A box that crosses pages keeps the page margins clear.
            let (mut from, mut to) = (top, bottom);
            if page.is_some() {
                if b.y0 < top + self.opt.margin {
                    from = top + self.opt.margin;
                }
                if b.y1 > bottom - self.opt.margin {
                    to = bottom - self.opt.margin;
                }
            }
            draw_frame(dl, b, from, to, v);
        }
        for l in self.laid.lines.iter().filter(|l| shown(l)) {
            self.draw_line(dl, l, v);
        }
        for m in &self.laid.markers {
            let l = &self.laid.lines[m.line];
            if shown(l) {
                self.draw_marker(dl, m, l, v);
            }
        }
    }
}

/// One chapter: markup in, pages out.
#[derive(Default)]
pub struct Document {
    s: State,
}

impl Document {
    pub fn new() -> Document {
        Document::default()
    }

    pub fn set_pictures(&mut self, p: Pictures) {
        self.s.pics = p;
        self.s.done = false;
    }

    /// The chapter's markup, as bytes (UTF-8).
    pub fn set_html(&mut self, html: &[u8]) {
        self.s.dom = html_tree::parse(html);
        self.s.styled = false;
        self.s.done = false;
    }

    pub fn set_options(&mut self, o: &Options) {
        let was = &self.s.opt;
        if o.font_px != was.font_px || o.text != was.text || o.link != was.link || o.page_w != was.page_w || o.page_h != was.page_h {
            self.s.styled = false;
        }
        self.s.opt = o.clone();
        self.s.done = false;
    }

    pub fn options(&self) -> &Options {
        &self.s.opt
    }

    /// Lays the document out; a no-op when nothing changed. Everything below does it first.
    pub fn layout(&mut self) {
        self.s.ensure();
    }

    /// >= 1
    pub fn page_count(&mut self) -> i32 {
        self.s.ensure();
        self.s.laid.pages.max(1)
    }

    /// the whole column
    pub fn document_height(&mut self) -> f32 {
        self.s.ensure();
        self.s.laid.height
    }

    /// Options::page_h, or the document's when flowing
    pub fn page_height(&self) -> f32 {
        self.s.page_height()
    }

    /// positions in the document: see [`crate::flow`]
    pub fn length(&mut self) -> i32 {
        self.s.ensure();
        self.s.flow.length as i32
    }

    /// The page, drawn at `origin` (its top-left), every unit `scale` pixels. Flow mode:
    /// page 0 is the column.
    pub fn draw_page(&mut self, dl: &mut DrawList, page: i32, origin: Vec2, scale: f32) {
        self.s.ensure();
        if page < 0 || page >= self.s.laid.pages.max(1) {
            return;
        }
        let o = &self.s.opt;
        let paged = o.page_h > 0.0;
        let height = self.s.page_height();
        let top = if paged { page as f32 * o.page_h } else { 0.0 };
        let b = Vec2::new(origin.x + o.page_w * scale, origin.y + height * scale);
        if let Some(background) = self.s.laid.background {
            rect(dl, origin, b, background);
        } else if o.page_bg != 0 {
            rect(dl, origin, b, o.page_bg);
        }
        dl.push_clip(ClipRect::new(origin.x, origin.y, b.x, b.y), true);
        let v = View { origin: Vec2::new(origin.x, origin.y - top * scale), scale };
        self.s.draw(dl, top, top + height, v, paged.then_some(page));
        dl.pop_clip();
    }

    /// A part of the column, from document y `y0` to `y1`, drawn so that y0 is at origin.
    pub fn draw_range(&mut self, dl: &mut DrawList, y0: f32, y1: f32, origin: Vec2, scale: f32) {
        self.s.ensure();
        let b = Vec2::new(origin.x + self.s.opt.page_w * scale, origin.y + (y1 - y0) * scale);
        dl.push_clip(ClipRect::new(origin.x, origin.y, b.x, b.y), true);
        let v = View { origin: Vec2::new(origin.x, origin.y - y0 * scale), scale };
        self.s.draw(dl, y0, y1, v, None);
        dl.pop_clip();
    }

    /// Points are in document coordinates: x across, y down the whole column. The position
    /// between the characters nearest; -1 for nothing.
    pub fn hit_test(&mut self, x: f32, y: f32, exact: bool) -> i32 {
        self.s.ensure();
        let Some(l) = self.s.line_near(x, y) else {
            return if exact || self.s.flow.blocks.is_empty() { -1 } else { 0 };
        };
        if exact && (y < l.y || y >= l.y + l.h || x < l.x || x >= l.x + l.w) {
            return -1;
        }
        let mut at = l.from;
        for g in &self.s.laid.glyphs[l.g0..l.g1] {
            if x < g.x + g.advance * 0.5 {
                break;
            }
            at = l.to.min(g.at + 1);
        }
        // Past the end of a line is before what ended it.
        let text = &self.s.flow.blocks[l.block].text;
        if at > l.from && at == l.to && at <= text.len() && (text[at - 1] == LINE_BREAK || (at < text.len() && text[at - 1] == ' ')) {
            at -= 1;
        }
        self.s.position(l.block, at)
    }

    pub fn link_at(&mut self, x: f32, y: f32) -> String {
        self.s.ensure();
        match self.s.glyph_at(x, y).and_then(|g| g.link) {
            Some(node) => self.s.attribute(node, "href"),
            None => String::new(),
        }
    }

    pub fn image_at(&mut self, x: f32, y: f32) -> String {
        self.s.ensure();
        match self.s.glyph_at(x, y).and_then(|g| g.picture) {
            Some(node) => self.s.attribute(node, "src"),
            None => String::new(),
        }
    }

    /// which page a position is on
    pub fn page_of_position(&mut self, pos: i32) -> i32 {
        self.s.ensure();
        if self.s.flow.blocks.is_empty() {
            return 0;
        }
        let block = self.s.block_at(pos.max(0) as usize);
        let mut page = 0;
        for l in self.s.laid.lines.iter().filter(|l| l.block == block && !l.repeat) {
            if self.s.line_start(l) > pos {
                break;
            }
            page = l.page;
        }
        page
    }

    /// the first position on a page: the reader's anchor
    pub fn first_position_of_page(&mut self, page: i32) -> i32 {
        self.s.ensure();
        let lines = || self.s.laid.lines.iter().filter(|l| !l.repeat && l.h > 0.0);
        let same = lines().filter(|l| l.page == page).map(|l| self.s.line_start(l)).min();
        let later = || lines().filter(|l| l.page > page).map(|l| self.s.line_start(l)).min();
        same.or_else(later).unwrap_or_else(|| (self.s.flow.length as i32 - 1).max(0))
    }

    /// "#name"'s place, -1 if none
    pub fn position_of_anchor(&mut self, name: &str) -> i32 {
        self.s.ensure();
        self.s.flow.anchors.get(name.strip_prefix('#').unwrap_or(name)).map_or(-1, |&p| p as i32)
    }

    /// the top of its block, in document units
    pub fn y_of_position(&mut self, pos: i32) -> f32 {
        self.s.ensure();
        if self.s.flow.blocks.is_empty() {
            return 0.0;
        }
        self.s.laid.blocks[self.s.block_at(pos.max(0) as usize)].top
    }

    pub fn title(&mut self) -> &str {
        self.s.ensure();
        &self.s.flow.title
    }

    /// For the tests.
    pub fn dump(&mut self) -> Vec<BlockInfo> {
        self.s.ensure();
        let mut out: Vec<BlockInfo> = self
            .s
            .flow
            .blocks
            .iter()
            .zip(&self.s.laid.blocks)
            .map(|(b, g)| BlockInfo { pos: b.pos as i32, len: b.len as i32, top: g.top, bottom: g.bottom, ..BlockInfo::default() })
            .collect();
        for l in self.s.laid.lines.iter().filter(|l| !l.repeat) {
            let b = &mut out[l.block];
            b.lines.push(LineInfo { x: l.x, y: l.y, w: l.w, start: l.start as i32, len: l.len as i32 });
            for g in &self.s.laid.glyphs[l.g0..l.g1] {
                if g.picture.is_some() {
                    b.images.push(Img { pos: self.s.position(l.block, g.at), w: g.advance, h: g.height });
                }
            }
        }
        out
    }
}
