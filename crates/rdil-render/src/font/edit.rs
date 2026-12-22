//! A line of an editor (dil_font.cpp's EditLine): code points laid out as one line, for
//! where the caret is at a position, which position is at an x, and where a selection is
//! drawn. Only a complex line (bidi, shaping, emoji) is answered here; for plain
//! left-to-right text `cx` is false and the editor goes on summing advances.

use super::draw::push_utf8;
use super::{Cluster, Elide, Fonts, Layout, Span, Style, Wrap, cx, with};
use crate::draw::{DrawList, Vec2};
use crate::msvc_sort;

#[derive(Clone, Debug, Default)]
pub struct EditLine {
    pub cx: bool,
    /// the line's paragraph direction
    pub rtl: bool,
    /// one line
    pub lay: Layout,
    /// the text of [from, to)
    pub u8: Vec<u8>,
    /// byte of each code point of the range, then the end
    pub cp_byte: Vec<u32>,
    /// where the range starts in the editor's text
    pub from: usize,
}

fn utf8_of_range(s: &[u32], from: usize, to: usize, cp_byte: &mut Vec<u32>) -> Vec<u8> {
    let mut u8 = Vec::with_capacity((to - from) * 2);
    cp_byte.clear();
    for &c in &s[from..to] {
        cp_byte.push(u8.len() as u32);
        push_utf8(&mut u8, c);
    }
    cp_byte.push(u8.len() as u32);
    u8
}

impl EditLine {
    /// The index (0-based, in the range) of the code point that starts at byte `b`, or the
    /// first one after it.
    fn cp_index_of_byte(&self, b: u32) -> usize {
        self.cp_byte.partition_point(|&x| x < b)
    }

    /// A cluster's code points, as indexes into the range: [lo, hi).
    fn cluster_cps(&self, c: &Cluster) -> (usize, usize) {
        let lo = self.cp_index_of_byte(c.byte_from);
        let hi = self.cp_index_of_byte(c.byte_to);
        (lo, hi.max(lo))
    }

    /// The caret's x at `pos`. `of_byte`, when given, is the cluster each byte of the
    /// line's text is in.
    fn caret_x(&self, pos: usize, of_byte: Option<&[i32]>) -> f32 {
        if !(cx::BIDI && self.cx) || self.lay.lines.is_empty() || pos < self.from {
            return 0.0;
        }
        let ln = &self.lay.lines[0];
        let idx = pos - self.from;
        let n = self.cp_byte.len() - 1;
        let clusters = &self.lay.clusters[ln.c_from as usize..ln.c_to as usize];
        if idx >= n {
            // the end of the text: the trailing edge of the last character, logically
            let mut last: Option<&Cluster> = None;
            for c in clusters {
                if last.is_none_or(|l| c.byte_to > l.byte_to) {
                    last = Some(c);
                }
            }
            return match last {
                None => {
                    if self.rtl {
                        ln.width
                    } else {
                        0.0
                    }
                }
                Some(l) => {
                    if l.rtl {
                        l.x0
                    } else {
                        l.x1
                    }
                }
            };
        }
        let cluster_of = |b: u32| -> Option<usize> {
            if let Some(m) = of_byte {
                let i = if (b as usize) < m.len() { m[b as usize] } else { -1 };
                return if i >= 0 { Some(i as usize) } else { None };
            }
            clusters.iter().position(|c| b >= c.byte_from && b < c.byte_to).map(|i| i + ln.c_from as usize)
        };
        let next = cluster_of(self.cp_byte[idx]);
        let prev = if idx > 0 { cluster_of(self.cp_byte[idx - 1]) } else { None };
        // Between two runs of different direction there are two places a caret could be:
        // leaving a deeper run, where that run ends; entering one, where it starts.
        let all = &self.lay.clusters;
        let mut use_ = next;
        if let Some(p) = prev
            && next.is_none_or(|nx| p != nx && all[p].level > all[nx].level)
        {
            use_ = prev;
        }
        let Some(u) = use_ else {
            return if self.rtl { ln.width } else { 0.0 };
        };
        let (lo, hi) = self.cluster_cps(&all[u]);
        x_in_cluster(&all[u], lo, hi, idx)
    }

    /// For each byte of the line's text, the first of its clusters that covers it, or -1.
    fn cluster_map(&self) -> Vec<i32> {
        let mut of_byte = vec![-1; self.u8.len() + 1];
        let ln = &self.lay.lines[0];
        for i in ln.c_from..ln.c_to {
            let c = &self.lay.clusters[i as usize];
            let mut b = c.byte_from as usize;
            while b < c.byte_to as usize && b < of_byte.len() {
                if of_byte[b] < 0 {
                    of_byte[b] = i as i32;
                }
                b += 1;
            }
        }
        of_byte
    }

    pub fn width(&self) -> f32 {
        self.lay.lines.first().map_or(0.0, |l| l.width)
    }

    /// The x of the caret at position `pos` (from <= pos <= to), from the line's left edge.
    pub fn caret_x_at(&self, pos: usize) -> f32 {
        self.caret_x(pos, None)
    }

    /// The position nearest `x`.
    pub fn position_at(&self, x: f32) -> usize {
        if !(cx::BIDI && self.cx) || self.lay.lines.is_empty() {
            return self.from;
        }
        let of_byte = self.cluster_map();
        let (mut best, mut best_d) = (self.from, 1e30f32);
        for p in self.from..self.from + self.cp_byte.len() {
            let d = (self.caret_x(p, Some(&of_byte)) - x).abs();
            if d < best_d {
                best_d = d;
                best = p;
            }
        }
        best
    }

    /// The stretches of the line [a, b) is drawn over, left to right: one or more.
    pub fn selection(&self, a: usize, b: usize) -> Vec<(f32, f32)> {
        let mut out = Vec::new();
        if !(cx::BIDI && self.cx) || self.lay.lines.is_empty() || b <= a || a >= self.from + self.cp_byte.len() {
            return out;
        }
        let ln = &self.lay.lines[0];
        let (ra, rb) = (a.saturating_sub(self.from), b.saturating_sub(self.from));
        for c in &self.lay.clusters[ln.c_from as usize..ln.c_to as usize] {
            if c.byte_from == c.byte_to {
                continue;
            }
            let (lo, hi) = self.cluster_cps(c);
            let (from, to) = (lo.max(ra), hi.min(rb));
            if from >= to {
                continue;
            }
            let (mut x0, mut x1) = (x_in_cluster(c, lo, hi, from), x_in_cluster(c, lo, hi, to));
            if x0 > x1 {
                std::mem::swap(&mut x0, &mut x1);
            }
            out.push((x0, x1));
        }
        // std::sort over pairs: by first, then second
        msvc_sort::sort_by(&mut out, |p, q| p.0 < q.0 || (!(q.0 < p.0) && p.1 < q.1));
        let mut merged: Vec<(f32, f32)> = Vec::new();
        for r in out {
            match merged.last_mut() {
                Some(m) if r.0 <= m.1 + 0.5 => {
                    if m.1 < r.1 {
                        m.1 = r.1;
                    }
                }
                _ => merged.push(r),
            }
        }
        merged
    }
}

/// The x of a position inside a cluster, p in [lo, hi].
fn x_in_cluster(c: &Cluster, lo: usize, hi: usize, p: usize) -> f32 {
    let f = if hi > lo { (p - lo) as f32 / (hi - lo) as f32 } else { 0.0 };
    if c.rtl { c.x1 - f * (c.x1 - c.x0) } else { c.x0 + f * (c.x1 - c.x0) }
}

impl Fonts {
    /// Whether code points [from, to) of `s` need the complex path.
    pub fn edit_complex(&mut self, st: &Style, s: &[u32], from: usize, to: usize) -> bool {
        if !cx::enabled() || from >= to || to > s.len() {
            return false;
        }
        let mut unused = Vec::new();
        let u8 = utf8_of_range(s, from, to, &mut unused);
        cx::needs_complex(self, &u8, st)
    }

    /// Lays [from, to) out into `e`, as one line however long, trailing blanks included.
    pub fn edit_layout(&mut self, e: &mut EditLine, st: &Style, s: &[u32], from: usize, to: usize) {
        e.from = from;
        e.u8 = utf8_of_range(s, from, to, &mut e.cp_byte);
        e.lay = Layout::default();
        let one = [Span { from: 0, to: e.u8.len(), ..Span::default() }];
        self.lay_out(&mut e.lay, st, &e.u8, &one, 0.0, Wrap::None, 0, Elide::None);
        e.cx = e.lay.lines.first().is_some_and(|l| l.complex());
        e.rtl = cx::BIDI && e.cx && e.lay.lines[0].rtl;
    }

    /// Draws the line at `at`, [sel_a, sel_b) in `sel_col`.
    #[allow(clippy::too_many_arguments)]
    pub fn edit_draw(&mut self, dl: &mut DrawList, st: &Style, e: &EditLine, at: Vec2, col: u32, sel_a: usize, sel_b: usize, sel_col: u32) {
        let cps = e.cp_byte.len() - 1;
        let ra = sel_a.saturating_sub(e.from).min(cps);
        let rb = sel_b.saturating_sub(e.from).min(cps);
        let mut spans = Vec::with_capacity(3);
        if rb > ra {
            let (ba, bb) = (e.cp_byte[ra] as usize, e.cp_byte[rb] as usize);
            spans.push(Span { from: 0, to: ba, ..Span::default() });
            spans.push(Span { from: ba, to: bb, col: sel_col, has_col: true, ..Span::default() });
            spans.push(Span { from: bb, to: e.u8.len(), ..Span::default() });
        } else {
            spans.push(Span { from: 0, to: e.u8.len(), ..Span::default() });
        }
        self.draw(dl, st, &e.lay, &e.u8, &spans, at, col, 0, 0.0);
    }
}

// ---- DIL's free functions ----

pub fn edit_complex(st: &Style, s: &[u32], from: usize, to: usize) -> bool {
    with(|f| f.edit_complex(st, s, from, to))
}
pub fn edit_layout(e: &mut EditLine, st: &Style, s: &[u32], from: usize, to: usize) {
    with(|f| f.edit_layout(e, st, s, from, to));
}
pub fn edit_width(e: &EditLine) -> f32 {
    e.width()
}
pub fn edit_caret_x(e: &EditLine, pos: usize) -> f32 {
    e.caret_x_at(pos)
}
pub fn edit_position_at(e: &EditLine, x: f32) -> usize {
    e.position_at(x)
}
pub fn edit_selection(e: &EditLine, a: usize, b: usize) -> Vec<(f32, f32)> {
    e.selection(a, b)
}
#[allow(clippy::too_many_arguments)]
pub fn edit_draw(dl: &mut DrawList, st: &Style, e: &EditLine, at: Vec2, col: u32, sel_a: usize, sel_b: usize, sel_col: u32) {
    with(|f| f.edit_draw(dl, st, e, at, col, sel_a, sel_b, sel_col));
}
