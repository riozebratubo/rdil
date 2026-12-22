//! Q-R1.2 prototype: three ways to hold rdil's elements, measured on the work a frame does.
//!
//!   enum      one arena of nodes; each node = common fields + `enum Kind` payload,
//!             generational ids checked on every access (D3's default)
//!   dyn       the same arena, payload `Box<dyn Element>` (open set, a vtable call per op)
//!   unchecked the enum arena with ids dereferenced without the bounds/generation check:
//!             what D3's unsafe-core fallback would buy
//!
//! The tree: a column of ROWS rows, each row a container holding a rectangle and two
//! texts (5 nodes a row with the row's own column), ~20,000 nodes: an app's
//! ui::Main holds ~19,000. The "component" above it holds 64 properties with
//! transitive dirty masks, as dilc emits them: a write is one OR, flush evaluates
//! only the dirty bindings, and each binding writes one node.
//!
//! Each frame: one property write -> flush (its binding writes TARGETS text nodes)
//! -> incremental layout (only marked subtrees re-measured) -> paint (every node).
//! Then, separately: a full layout and a lone paint walk.

use std::hint::black_box;
use std::time::Instant;

const ROWS: usize = 4000;
const TARGETS: usize = 40;
const FRAMES: usize = 2000;

// ------------------------------------------------------------------ ids and the arena

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Id {
    idx: u32,
    generation: u32,
}

const NONE: Id = Id { idx: u32::MAX, generation: 0 };

#[derive(Clone, Copy, Default, Debug)]
pub struct Core {
    parent: Option<Id>,
    first_child: Option<Id>,
    next_sibling: Option<Id>,
    // inputs
    fixed_h: f32, // < 0: from content
    visible: bool,
    opacity: f32,
    // results (relative to the parent)
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    laid_w: f32, // the width it was last laid out at
    layout_dirty: bool,
    paint_dirty: bool,
}

#[derive(Clone, Copy, Default)]
pub struct Vertex {
    x: f32,
    y: f32,
    color: u32,
}

/// What a kind of element does; the tree's algorithms see only this.
pub trait Element {
    fn is_column(&self) -> bool;
    fn spacing(&self) -> f32;
    fn measure_h(&self, w: f32) -> f32;
    fn paint(&self, x: f32, y: f32, w: f32, h: f32, out: &mut Vec<Vertex>);
    fn set_text_len(&mut self, n: u32);
}

// ---- the closed set: an enum

pub enum Kind {
    Column { spacing: f32 },
    Row,
    Rect { color: u32 },
    Text { len: u32, size: f32 },
}

impl Element for Kind {
    #[inline]
    fn is_column(&self) -> bool {
        matches!(self, Kind::Column { .. })
    }
    #[inline]
    fn spacing(&self) -> f32 {
        match self {
            Kind::Column { spacing } => *spacing,
            _ => 0.0,
        }
    }
    #[inline]
    fn measure_h(&self, w: f32) -> f32 {
        match self {
            Kind::Text { len, size } => {
                let per_line = (w / (size * 0.55)).max(1.0);
                (*len as f32 / per_line).ceil().max(1.0) * size * 1.25
            }
            Kind::Rect { .. } => 8.0,
            _ => 0.0,
        }
    }
    #[inline]
    fn paint(&self, x: f32, y: f32, w: f32, h: f32, out: &mut Vec<Vertex>) {
        match self {
            Kind::Rect { color } => quad(out, x, y, w, h, *color),
            Kind::Text { len, size } => {
                for i in 0..(*len).min(16) {
                    quad(out, x + i as f32 * size * 0.55, y, size * 0.5, *size, 0xff00_0000);
                }
            }
            _ => {}
        }
    }
    #[inline]
    fn set_text_len(&mut self, n: u32) {
        if let Kind::Text { len, .. } = self {
            *len = n;
        }
    }
}

// ---- the open set: trait objects (same behaviour, one struct per kind)

struct DColumn(f32);
struct DRow;
struct DRect(u32);
struct DText(u32, f32);

impl Element for DColumn {
    fn is_column(&self) -> bool { true }
    fn spacing(&self) -> f32 { self.0 }
    fn measure_h(&self, _w: f32) -> f32 { 0.0 }
    fn paint(&self, _: f32, _: f32, _: f32, _: f32, _: &mut Vec<Vertex>) {}
    fn set_text_len(&mut self, _: u32) {}
}
impl Element for DRow {
    fn is_column(&self) -> bool { false }
    fn spacing(&self) -> f32 { 0.0 }
    fn measure_h(&self, _w: f32) -> f32 { 0.0 }
    fn paint(&self, _: f32, _: f32, _: f32, _: f32, _: &mut Vec<Vertex>) {}
    fn set_text_len(&mut self, _: u32) {}
}
impl Element for DRect {
    fn is_column(&self) -> bool { false }
    fn spacing(&self) -> f32 { 0.0 }
    fn measure_h(&self, _w: f32) -> f32 { 8.0 }
    fn paint(&self, x: f32, y: f32, w: f32, h: f32, out: &mut Vec<Vertex>) { quad(out, x, y, w, h, self.0) }
    fn set_text_len(&mut self, _: u32) {}
}
impl Element for DText {
    fn is_column(&self) -> bool { false }
    fn spacing(&self) -> f32 { 0.0 }
    fn measure_h(&self, w: f32) -> f32 {
        let per_line = (w / (self.1 * 0.55)).max(1.0);
        (self.0 as f32 / per_line).ceil().max(1.0) * self.1 * 1.25
    }
    fn paint(&self, x: f32, y: f32, _w: f32, _h: f32, out: &mut Vec<Vertex>) {
        for i in 0..self.0.min(16) {
            quad(out, x + i as f32 * self.1 * 0.55, y, self.1 * 0.5, self.1, 0xff00_0000);
        }
    }
    fn set_text_len(&mut self, n: u32) { self.0 = n }
}

impl Element for Box<dyn Element> {
    #[inline]
    fn is_column(&self) -> bool { (**self).is_column() }
    #[inline]
    fn spacing(&self) -> f32 { (**self).spacing() }
    #[inline]
    fn measure_h(&self, w: f32) -> f32 { (**self).measure_h(w) }
    #[inline]
    fn paint(&self, x: f32, y: f32, w: f32, h: f32, out: &mut Vec<Vertex>) { (**self).paint(x, y, w, h, out) }
    #[inline]
    fn set_text_len(&mut self, n: u32) { (**self).set_text_len(n) }
}

#[inline]
fn quad(out: &mut Vec<Vertex>, x: f32, y: f32, w: f32, h: f32, color: u32) {
    out.push(Vertex { x, y, color });
    out.push(Vertex { x: x + w, y, color });
    out.push(Vertex { x, y: y + h, color });
    out.push(Vertex { x: x + w, y: y + h, color });
}

struct Slot<K> {
    generation: u32,
    core: Core,
    kind: K,
}

/// The arena. CHECKED: every id is bounds- and generation-checked (a stale id panics);
/// unchecked: the unsafe core's direct access.
pub struct Tree<K, const CHECKED: bool> {
    slots: Vec<Slot<K>>,
}

impl<K: Element, const CHECKED: bool> Tree<K, CHECKED> {
    fn new() -> Self {
        Tree { slots: Vec::new() }
    }

    fn add(&mut self, parent: Option<Id>, fixed_h: f32, kind: K) -> Id {
        let id = Id { idx: self.slots.len() as u32, generation: 1 };
        let core = Core { parent, fixed_h, visible: true, opacity: 1.0, layout_dirty: true, paint_dirty: true, ..Core::default() };
        self.slots.push(Slot { generation: 1, core, kind });
        if let Some(p) = parent {
            // append as the last child
            match self.core(p).first_child {
                None => self.core_mut(p).first_child = Some(id),
                Some(mut c) => {
                    while let Some(n) = self.core(c).next_sibling {
                        c = n;
                    }
                    self.core_mut(c).next_sibling = Some(id);
                }
            }
        }
        id
    }

    #[inline]
    fn slot(&self, id: Id) -> &Slot<K> {
        if CHECKED {
            let s = &self.slots[id.idx as usize];
            assert!(s.generation == id.generation, "stale id");
            s
        } else {
            // SAFETY: prototype only. Ids come from add() and nodes are never removed,
            // which is the invariant the unsafe core would have to keep.
            unsafe { self.slots.get_unchecked(id.idx as usize) }
        }
    }

    #[inline]
    fn slot_mut(&mut self, id: Id) -> &mut Slot<K> {
        if CHECKED {
            let s = &mut self.slots[id.idx as usize];
            assert!(s.generation == id.generation, "stale id");
            s
        } else {
            // SAFETY: as slot().
            unsafe { self.slots.get_unchecked_mut(id.idx as usize) }
        }
    }

    #[inline]
    fn core(&self, id: Id) -> &Core {
        &self.slot(id).core
    }
    #[inline]
    fn core_mut(&mut self, id: Id) -> &mut Core {
        &mut self.slot_mut(id).core
    }

    /// A write that changes geometry: the node and every node holding it re-lay out.
    fn mark_layout(&mut self, id: Id) {
        let mut cur = Some(id);
        while let Some(c) = cur {
            let core = self.core_mut(c);
            if core.layout_dirty {
                break; // the chain above is marked already
            }
            core.layout_dirty = true;
            core.paint_dirty = true;
            cur = core.parent;
        }
    }

    /// Lays the subtree out at width w; returns its height. An unmarked node laid out at
    /// the same width answers from what it kept (incremental layout).
    fn layout(&mut self, id: Id, w: f32) -> f32 {
        {
            let c = self.core(id);
            if !c.layout_dirty && c.laid_w == w {
                return c.h;
            }
        }
        let h = if self.slot(id).kind.is_column() {
            let spacing = self.slot(id).kind.spacing();
            let mut y = 0.0;
            let mut child = self.core(id).first_child;
            let mut first = true;
            while let Some(c) = child {
                if !first {
                    y += spacing;
                }
                first = false;
                let ch = self.layout(c, w);
                let cc = self.core_mut(c);
                cc.x = 0.0;
                cc.y = y;
                y += ch;
                child = cc.next_sibling;
            }
            y
        } else if self.core(id).first_child.is_some() {
            // a row: children side by side, equal widths
            let mut n = 0;
            let mut child = self.core(id).first_child;
            while let Some(c) = child {
                n += 1;
                child = self.core(c).next_sibling;
            }
            let cw = w / n as f32;
            let mut x = 0.0;
            let mut h: f32 = 0.0;
            let mut child = self.core(id).first_child;
            while let Some(c) = child {
                let ch = self.layout(c, cw);
                let cc = self.core_mut(c);
                cc.x = x;
                cc.y = 0.0;
                x += cw;
                h = h.max(ch);
                child = cc.next_sibling;
            }
            h
        } else {
            let fixed = self.core(id).fixed_h;
            if fixed >= 0.0 { fixed } else { self.slot(id).kind.measure_h(w) }
        };
        let c = self.core_mut(id);
        c.w = w;
        c.h = h;
        c.laid_w = w;
        c.layout_dirty = false;
        h
    }

    fn paint(&mut self, id: Id, ox: f32, oy: f32, out: &mut Vec<Vertex>) {
        let s = self.slot_mut(id);
        if !s.core.visible || s.core.opacity == 0.0 {
            return;
        }
        s.core.paint_dirty = false;
        let (x, y) = (ox + s.core.x, oy + s.core.y);
        let s = self.slot(id);
        s.kind.paint(x, y, s.core.w, s.core.h, out);
        let mut child = s.core.first_child;
        while let Some(c) = child {
            self.paint(c, x, y, out);
            child = self.core(c).next_sibling;
        }
    }
}

// ------------------------------------------------------------------ the component

/// What dilc would emit around the tree: 64 int properties, transitive dirty masks,
/// one binding per property, each writing TARGETS text nodes' text.
struct Component {
    props: [i32; 64],
    dirty: u64,
    masks: [u64; 64],
    targets: Vec<[Id; TARGETS]>,
}

impl Component {
    #[inline]
    fn set(&mut self, slot: usize, v: i32) {
        if self.props[slot] == v {
            return;
        }
        self.props[slot] = v;
        self.dirty |= self.masks[slot];
    }

    fn flush<K: Element, const C: bool>(&mut self, tree: &mut Tree<K, C>) {
        let mut d = std::mem::take(&mut self.dirty);
        while d != 0 {
            let b = d.trailing_zeros() as usize;
            d &= d - 1;
            let len = (self.props[b & 63].unsigned_abs() % 40) + 1;
            for &id in self.targets[b].iter() {
                tree.slot_mut(id).kind.set_text_len(len);
                tree.mark_layout(id);
            }
        }
    }
}

// ------------------------------------------------------------------ the run

fn build<K: Element, const C: bool>(make: &dyn Fn(u8, u32) -> K) -> (Tree<K, C>, Id, Component) {
    let mut t = Tree::<K, C>::new();
    let root = t.add(None, -1.0, make(0, 0));
    let mut texts = Vec::new();
    for r in 0..ROWS {
        let row = t.add(Some(root), -1.0, make(1, 0));
        t.add(Some(row), -1.0, make(2, 0xff33_6699));
        texts.push(t.add(Some(row), -1.0, make(3, (r % 30) as u32 + 1)));
        texts.push(t.add(Some(row), -1.0, make(3, (r % 7) as u32 + 1)));
        t.add(Some(row), 4.0, make(2, 0xffcc_cccc));
    }
    // binding b writes TARGETS texts spread over the list; property p's mask is
    // itself and the binding after it (a transitive chain, as dilc would compute)
    let mut targets = Vec::new();
    for b in 0..64 {
        let mut a = [NONE; TARGETS];
        for (i, slot) in a.iter_mut().enumerate() {
            *slot = texts[(b * 97 + i * 211) % texts.len()];
        }
        targets.push(a);
    }
    let mut masks = [0u64; 64];
    for (p, m) in masks.iter_mut().enumerate() {
        *m = (1u64 << p) | (1u64 << ((p + 1) % 64));
    }
    (t, root, Component { props: [0; 64], dirty: 0, masks, targets })
}

fn run<K: Element, const C: bool>(name: &str, make: &dyn Fn(u8, u32) -> K) {
    let (mut t, root, mut comp) = build::<K, C>(make);
    let mut out: Vec<Vertex> = Vec::with_capacity(1 << 20);
    let width = 1080.0;

    // first frame: everything new
    t.layout(root, width);
    out.clear();
    t.paint(root, 0.0, 0.0, &mut out);

    let start = Instant::now();
    let mut verts = 0usize;
    for f in 0..FRAMES {
        comp.set(f % 64, f as i32 + 1);
        comp.flush(&mut t);
        t.layout(root, width);
        out.clear();
        t.paint(root, 0.0, 0.0, &mut out);
        verts += out.len();
    }
    let frame = start.elapsed().as_secs_f64() * 1e6 / FRAMES as f64;

    // a full layout: everything marked (a scale or language change)
    let start = Instant::now();
    for i in 0..50 {
        for s in t.slots.iter_mut() {
            s.core.layout_dirty = true;
        }
        t.layout(root, width - (i % 2) as f32);
    }
    let full = start.elapsed().as_secs_f64() * 1e6 / 50.0;

    // write + flush + incremental layout only
    let start = Instant::now();
    for f in 0..FRAMES {
        comp.set(f % 64, -(f as i32) - 7);
        comp.flush(&mut t);
        t.layout(root, width);
    }
    let incr = start.elapsed().as_secs_f64() * 1e6 / FRAMES as f64;

    // a paint walk alone
    let start = Instant::now();
    for _ in 0..200 {
        out.clear();
        t.paint(root, 0.0, 0.0, &mut out);
    }
    let paint = start.elapsed().as_secs_f64() * 1e6 / 200.0;

    black_box(verts);
    println!(
        "{name:<10} nodes {:>6}  frame {frame:>8.1} us   write+flush+incr layout {incr:>7.1} us   full layout {full:>8.1} us   paint {paint:>8.1} us   node {:>3} B",
        t.slots.len(),
        std::mem::size_of::<Slot<K>>()
    );
}

fn make_enum(k: u8, v: u32) -> Kind {
    match k {
        0 => Kind::Column { spacing: 2.0 },
        1 => Kind::Row,
        2 => Kind::Rect { color: v },
        _ => Kind::Text { len: v, size: 16.0 },
    }
}

fn make_dyn(k: u8, v: u32) -> Box<dyn Element> {
    match k {
        0 => Box::new(DColumn(2.0)),
        1 => Box::new(DRow),
        2 => Box::new(DRect(v)),
        _ => Box::new(DText(v, 16.0)),
    }
}

fn main() {
    let rounds = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(3);
    for r in 0..rounds {
        println!("-- round {}", r + 1);
        run::<Kind, true>("enum", &make_enum);
        run::<Box<dyn Element>, true>("dyn", &make_dyn);
        run::<Kind, false>("unchecked", &make_enum);
    }
}
