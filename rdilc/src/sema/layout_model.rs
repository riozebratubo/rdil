//! The layout model (dil_sema.cpp 39072..39955): Graph, Sibs, add_inputs(), given_extent(),
//! add_content(), aligned_along(), add_text_content(), anchored_by(), anchored(),
//! always_anchored(), place_axis(), layout_model(), read_nodes().
//!
//! A binding that reads resolved geometry -- `box.width`, `list.contentHeight` -- has to
//! know which other bindings can change that geometry: to decide how many layout passes to
//! run, and to tell a real loop from a harmless one. So this mirrors what the runtime
//! layouts actually do, per axis. Each element gets a node for its measured size, the
//! constraints handed to it, its resolved position and size, and its content size, per
//! axis. Edges point at what each depends on; binding slots are the leaves. All that is ever
//! asked is which slots are reachable. It is an over-approximation on purpose: anything
//! missed would be a layout pass too few; anything extra is at worst a pass too many.

use super::elements::{across_mode, fills_along, find_assignment, is_free, is_size_input, kind_of, parent_kind_for, scroll_vertical, slot_of, state_slot_of, text_height_varies};
use super::info::{GeoRead, Info};
use super::read_element::kids;
use super::run::Sema;
use crate::ast::*;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
enum Node {
    Mw,
    Mh,
    Avw,
    Avh,
    Rx,
    Ry,
    Rw,
    Rh,
    Cw,
    Ch,
}
use Node::*;
const NODES: usize = 10;

struct Graph {
    elems: usize,
    /// one per slot, after the element nodes
    leaves: usize,
    adj: Vec<Vec<usize>>,
}

impl Graph {
    fn node(&self, f: &File, e: ElemId, k: Node) -> usize {
        f.elem(e).index as usize * NODES + k as usize
    }
    fn leaf(&self, s: i32) -> usize {
        self.elems * NODES + s as usize
    }
    fn is_leaf(&self, n: usize) -> bool {
        n >= self.elems * NODES && n < self.elems * NODES + self.leaves
    }
    fn edge(&mut self, from: usize, to: usize) {
        self.adj[from].push(to);
    }
    fn slot(&mut self, from: usize, s: i32) {
        if s >= 0 {
            let l = self.leaf(s);
            self.edge(from, l);
        }
    }
    /// A node standing for a set of others -- "every child's main size" -- so N children
    /// reach their N siblings through one shared node rather than N*N edges (dilc review
    /// 2026-10-19).
    fn hub(&mut self) -> usize {
        self.adj.push(Vec::new());
        self.adj.len() - 1
    }
}

/// What the children of one parent share in the layout model, made once per parent: its
/// child list, each child's place in it, and the hub nodes.
struct Sibs {
    kids: Vec<ElemId>,
    pos: HashMap<ElemId, usize>,
    content: Option<usize>,
    all_m: Option<usize>,
    stretch: [Option<usize>; NODES],
    pre: [Vec<usize>; NODES],
    suf: [Vec<usize>; NODES],
}

/// Width or height and their caps, plus visibility and grid spans, which move an item on
/// both axes, and the Layout.* that say the same things.
fn add_inputs(g: &mut Graph, f: &File, from: usize, e: ElemId, horizontal: bool) {
    const W: [&str; 17] = [
        "width",
        "minWidth",
        "maxWidth",
        "visible",
        "columnSpan",
        "rowSpan",
        "Layout.minimumWidth",
        "Layout.maximumWidth",
        "Layout.preferredWidth",
        "Layout.fillWidth",
        "Layout.margins",
        "Layout.leftMargin",
        "Layout.rightMargin",
        "Layout.row",
        "Layout.column",
        "Layout.columnSpan",
        "Layout.rowSpan",
    ];
    const H: [&str; 17] = [
        "height",
        "minHeight",
        "maxHeight",
        "visible",
        "columnSpan",
        "rowSpan",
        "Layout.minimumHeight",
        "Layout.maximumHeight",
        "Layout.preferredHeight",
        "Layout.fillHeight",
        "Layout.margins",
        "Layout.topMargin",
        "Layout.bottomMargin",
        "Layout.row",
        "Layout.column",
        "Layout.columnSpan",
        "Layout.rowSpan",
    ];
    let x = f.elem(e);
    for n in if horizontal { &W } else { &H } {
        g.slot(from, slot_of(x, n));
        g.slot(from, state_slot_of(f, x, n));
    }
    // How many instances there are decides how much room each one gets.
    if let Some(r) = x.owning_repeat {
        g.slot(from, f.elem(r).repeat_count_slot);
    }
}

/// Whether measuring an element's extent on one axis ignores its content: it was given a
/// length rather than `content`, `fill` or nothing. A state might change the mode, so that
/// does not count.
fn given_extent(f: &File, e: &Element, horizontal: bool) -> bool {
    let name = if horizontal { "width" } else { "height" };
    let Some(a) = find_assignment(e, name) else { return false };
    if a.value.is_none() || a.size_mode != SizeMode::Affine {
        return false;
    }
    state_slot_of(f, e, name) < 0
}

fn add_content(g: &mut Graph, f: &File, from: usize, e: ElemId) {
    let x = f.elem(e);
    for a in &x.props {
        if a.slot >= 0 && a.geometry && !is_size_input(&a.name) {
            g.slot(from, a.slot);
        }
    }
    for st in &x.state_slots {
        if st.0.geometry && !is_size_input(st.0.name) {
            g.slot(from, st.1);
        }
    }
    // A container holding a repeated block has as much content as the count says, and a
    // delegate's own content follows its instance.
    for &ch in &x.children {
        if f.elem(ch).repeat {
            g.slot(from, f.elem(ch).repeat_count_slot);
        }
    }
    if let Some(r) = x.owning_repeat {
        g.slot(from, f.elem(r).repeat_count_slot);
    }
}

/// Layout.alignment gave a flag along a Vertical/HorizontalLayout's line (the third word of
/// its literal, see literal_value).
fn aligned_along(e: &Element) -> bool {
    let Some(a) = find_assignment(e, "Layout.alignment") else { return false };
    a.literal.find("||").is_some_and(|two| two + 2 < a.literal.len())
}

fn add_text_content(g: &mut Graph, from: usize, e: &Element, height: bool) {
    let varies = text_height_varies(e);
    for st in &e.state_slots {
        if st.0.geometry && !is_size_input(st.0.name) {
            g.slot(from, st.1);
        }
    }
    for a in &e.props {
        if a.slot < 0 || !a.geometry || is_size_input(&a.name) {
            continue;
        }
        if height && a.name == "text" && !varies {
            continue;
        }
        g.slot(from, a.slot);
    }
}

fn anchored_by(a: &[AnchorEdge], horizontal: bool) -> bool {
    let range = if horizontal { 0..3 } else { 3..7 };
    a[range].iter().any(|x| x.target.is_some())
}

/// Anchored on the axis in every state, so it is never placed by x or y.
fn always_anchored(e: &Element, horizontal: bool) -> bool {
    anchored_by(&e.anchor, horizontal) && e.anchor_alts.iter().all(|alt| anchored_by(alt, horizontal))
}

const EDGE_NAMES: [&str; 7] = ["anchors.left", "anchors.right", "anchors.horizontalCenter", "anchors.top", "anchors.bottom", "anchors.verticalCenter", "anchors.baseline"];

/// Where a child of an Item or a Rectangle goes on one axis, and how big it is there. With
/// nothing anchored on the axis: its own x or y from the parent's corner, at the size it
/// measures to. With anchors: the lines it follows, and the margins and offsets that push
/// off them. Two anchors on the axis decide the size as well.
fn place_axis(g: &mut Graph, f: &File, e: ElemId, p: ElemId, horizontal: bool, anchor: Option<&[AnchorEdge]>) {
    let x = f.elem(e);
    let anchor: &[AnchorEdge] = anchor.unwrap_or(&x.anchor);
    let (pos_k, size_k, meas_k, av_k) = if horizontal { (Rx, Rw, Mw, Avw) } else { (Ry, Rh, Mh, Avh) };
    let range = if horizontal { 0..3 } else { 3..7 };
    let pos = g.node(f, e, pos_k);
    let size = g.node(f, e, size_k);
    let n = anchor[range.clone()].iter().filter(|a| a.target.is_some()).count();

    // An edge chosen while running may follow any of its lines, or none: where the element
    // goes, and how big, depends on each of them and on what chooses.
    for i in range.clone() {
        if !x.anchor_dyn[i] {
            continue;
        }
        for ch in &x.anchor_choices[i] {
            let t = ch.target.expect("a choice's target");
            for from in [pos, size] {
                let (tp, ts) = (g.node(f, t, pos_k), g.node(f, t, size_k));
                g.edge(from, tp);
                g.edge(from, ts);
            }
        }
        g.slot(pos, slot_of(x, EDGE_NAMES[i]));
        g.slot(size, slot_of(x, EDGE_NAMES[i]));
    }

    if n == 0 {
        let pp = g.node(f, p, pos_k);
        g.edge(pos, pp);
        let axis = if horizontal { "x" } else { "y" };
        g.slot(pos, slot_of(x, axis));
        g.slot(pos, state_slot_of(f, x, axis));
        // `width: fill` in an Item takes the Item's size, whatever it holds.
        let extent = if horizontal { "width" } else { "height" };
        let to = if find_assignment(x, extent).is_some_and(|sa| sa.size_mode == SizeMode::Fill) && state_slot_of(f, x, extent) < 0 { g.node(f, p, size_k) } else { g.node(f, e, meas_k) };
        g.edge(size, to);
        add_inputs(g, f, size, e, horizontal);
        return;
    }

    let follow = |g: &mut Graph, from: usize| {
        for i in range.clone() {
            let Some(t) = anchor[i].target else { continue };
            let (tp, ts) = (g.node(f, t, pos_k), g.node(f, t, size_k));
            g.edge(from, tp);
            g.edge(from, ts);
            if anchor[i].line == b'B' {
                add_content(g, f, from, t); // where its baseline is depends on its text
            }
        }
        let names: &[&str] = if horizontal {
            &["anchors.margins", "anchors.leftMargin", "anchors.rightMargin", "anchors.horizontalCenterOffset"]
        } else {
            &["anchors.margins", "anchors.topMargin", "anchors.bottomMargin", "anchors.verticalCenterOffset", "anchors.baselineOffset"]
        };
        for nm in names {
            g.slot(from, slot_of(x, nm));
            g.slot(from, state_slot_of(f, x, nm));
        }
    };

    follow(g, pos);
    if n >= 2 {
        follow(g, size);
        let av = g.node(f, e, av_k);
        follow(g, av);
    } else {
        let m = g.node(f, e, meas_k);
        g.edge(size, m);
        add_inputs(g, f, size, e, horizontal);
        g.edge(pos, size);
    }
    if !horizontal && anchor[6].target.is_some() {
        add_content(g, f, pos, e); // lined up by its own baseline
    }
}

/// The graph with its per-parent hubs, made as the elements ask for them.
struct Builder {
    g: Graph,
    sibs: HashMap<ElemId, Sibs>,
}

impl Builder {
    fn sibs(&mut self, f: &File, p: ElemId) -> &mut Sibs {
        self.sibs.entry(p).or_insert_with(|| {
            let kids = kids(f, p);
            let pos = kids.iter().enumerate().map(|(i, &k)| (k, i)).collect();
            Sibs { kids, pos, content: None, all_m: None, stretch: [None; NODES], pre: Default::default(), suf: Default::default() }
        })
    }

    /// The parent's own content slots (add_content), behind one node.
    fn content_of(&mut self, f: &File, p: ElemId) -> usize {
        if let Some(c) = self.sibs(f, p).content {
            return c;
        }
        let h = self.g.hub();
        self.sibs(f, p).content = Some(h);
        add_content(&mut self.g, f, h, p);
        h
    }

    /// Every child's MW and MH.
    fn all_m_of(&mut self, f: &File, p: ElemId) -> usize {
        if let Some(a) = self.sibs(f, p).all_m {
            return a;
        }
        let h = self.g.hub();
        self.sibs(f, p).all_m = Some(h);
        for c in self.sibs(f, p).kids.clone() {
            let (mw, mh) = (self.g.node(f, c, Mw), self.g.node(f, c, Mh));
            self.g.edge(h, mw);
            self.g.edge(h, mh);
        }
        h
    }

    /// Every child's <k> and its `stretch`.
    fn stretch_of(&mut self, f: &File, p: ElemId, k: Node) -> usize {
        if let Some(s) = self.sibs(f, p).stretch[k as usize] {
            return s;
        }
        let h = self.g.hub();
        self.sibs(f, p).stretch[k as usize] = Some(h);
        for c in self.sibs(f, p).kids.clone() {
            let n = self.g.node(f, c, k);
            self.g.edge(h, n);
            self.g.slot(h, slot_of(f.elem(c), "stretch"));
        }
        h
    }

    /// <k> of the children before e (pre) and after it (suf), made once per parent and k.
    fn chains(&mut self, f: &File, p: ElemId, k: Node) {
        if !self.sibs(f, p).pre[k as usize].is_empty() {
            return;
        }
        let kids = self.sibs(f, p).kids.clone();
        let n = kids.len();
        let mut pre = Vec::with_capacity(n + 1);
        for i in 0..=n {
            let h = self.g.hub();
            if i > 0 {
                self.g.edge(h, pre[i - 1]);
                let c = self.g.node(f, kids[i - 1], k);
                self.g.edge(h, c);
            }
            pre.push(h);
        }
        let mut suf = vec![0; n + 1];
        for i in (0..=n).rev() {
            let h = self.g.hub();
            if i < n {
                self.g.edge(h, suf[i + 1]);
                let c = self.g.node(f, kids[i], k);
                self.g.edge(h, c);
            }
            suf[i] = h;
        }
        let s = self.sibs(f, p);
        s.pre[k as usize] = pre;
        s.suf[k as usize] = suf;
    }

    /// <k> of the children before e; a child not in the list (a ParentChange's other
    /// parent) has every child before it.
    fn before(&mut self, f: &File, p: ElemId, e: ElemId, k: Node) -> usize {
        self.chains(f, p, k);
        let s = self.sibs(f, p);
        let at = s.pos.get(&e).copied().unwrap_or(s.kids.len());
        s.pre[k as usize][at]
    }

    /// <k> of every child after e, or None when it is not among them.
    fn after(&mut self, f: &File, p: ElemId, e: ElemId, k: Node) -> Option<usize> {
        self.chains(f, p, k);
        let s = self.sibs(f, p);
        s.pos.get(&e).map(|&at| s.suf[k as usize][at + 1])
    }
}

/// A child's width or height bound to this element's own (`height: parent.height`): sized
/// from outside, and left out of the element's extent on that axis.
fn sized_by(f: &File, info: &Info, ch: ElemId, e: ElemId, horizontal: bool) -> bool {
    let Some(a) = find_assignment(f.elem(ch), if horizontal { "width" } else { "height" }) else { return false };
    if a.slot < 0 {
        return false;
    }
    let what = if horizontal { b'w' } else { b'h' };
    info.slots[a.slot as usize].geo_reads.iter().any(|r| !r.watch_only && r.elem == Some(e) && r.what == what)
}

fn read_nodes(g: &Graph, f: &File, info: &Info, r: &GeoRead, out: &mut Vec<usize>) {
    let Some(e) = r.elem else { return };
    let x = f.elem(e);
    match r.what {
        b'x' | b'y' => {
            let k = if r.what == b'x' { Rx } else { Ry };
            out.push(g.node(f, e, k));
            out.push(match x.parent {
                Some(p) => g.node(f, p, k),
                None => g.leaf(info.bounds_slot),
            });
            for &p in &x.alt_parents {
                out.push(g.node(f, p, k));
            }
        }
        b'w' => out.push(g.node(f, e, Rw)),
        b'h' => out.push(g.node(f, e, Rh)),
        b'W' | b'H' => {
            let wide = r.what == b'W';
            let mk = if wide { Mw } else { Mh };
            if kind_of(f, x) == "Flickable" {
                // The children's extent, or the size written.
                for ch in kids(f, e) {
                    out.push(g.node(f, ch, mk));
                    let at = slot_of(f.elem(ch), if wide { "x" } else { "y" });
                    if at >= 0 {
                        out.push(g.leaf(at));
                    }
                }
                let given = slot_of(x, if wide { "contentWidth" } else { "contentHeight" });
                if given >= 0 {
                    out.push(g.leaf(given));
                }
                return;
            }
            if let Some(&first) = kids(f, e).first() {
                out.push(g.node(f, first, mk));
            }
        }
        _ => {}
    }
}

impl Sema<'_> {
    pub fn layout_model(&mut self, f: &mut File) {
        let info = self.current_info.take().expect("no component is being checked");
        let mut b = Builder { g: Graph { elems: info.elements.len(), leaves: info.slots.len(), adj: Vec::new() }, sibs: HashMap::new() };
        b.g.adj = vec![Vec::new(); b.g.elems * NODES + info.slots.len()];
        let f: &File = f;

        for &e in &info.elements {
            let x = f.elem(e);
            if x.is_handler || !x.attached_as.is_empty() || x.pseudo {
                continue; // no geometry of its own, and never placed
            }
            let n = |b: &Builder, k: Node| b.g.node(f, e, k);
            let kind = kind_of(f, x);

            // ---- measured size ----
            let (mw, avw, cw) = (n(&b, Mw), n(&b, Avw), n(&b, Cw));
            add_inputs(&mut b.g, f, mw, e, true);
            b.g.edge(mw, avw);
            if !given_extent(f, x, true) {
                b.g.edge(mw, cw);
            }
            let (mh, avh, ch) = (n(&b, Mh), n(&b, Avh), n(&b, Ch));
            add_inputs(&mut b.g, f, mh, e, false);
            b.g.edge(mh, avh);
            b.g.edge(mh, avw); // wrapping text is taller when narrower
            if !given_extent(f, x, false) {
                b.g.edge(mh, ch);
            }

            // ---- content size ----
            let kid_nodes = |b: &mut Builder, from: usize, mws: bool, mhs: bool| {
                for c in kids(f, e) {
                    if mws {
                        let t = b.g.node(f, c, Mw);
                        b.g.edge(from, t);
                    }
                    if mhs {
                        let t = b.g.node(f, c, Mh);
                        b.g.edge(from, t);
                    }
                }
            };
            match kind {
                "Text" => {
                    add_text_content(&mut b.g, cw, x, false);
                    add_text_content(&mut b.g, ch, x, true);
                    b.g.edge(cw, avw);
                    b.g.edge(ch, avw);
                }
                "VerticalLayout" | "HorizontalLayout" | "StackLayout" => {
                    // (a StackLayout: as big as the largest child)
                    add_content(&mut b.g, f, cw, e);
                    add_content(&mut b.g, f, ch, e);
                    for c in kids(f, e) {
                        let (cmw, cmh) = (b.g.node(f, c, Mw), b.g.node(f, c, Mh));
                        b.g.edge(cw, cmw);
                        b.g.edge(ch, cmh);
                    }
                }
                "GridLayout" => {
                    for k in [cw, ch] {
                        add_content(&mut b.g, f, k, e);
                        b.g.edge(k, avw);
                        kid_nodes(&mut b, k, true, true);
                    }
                }
                "Row" | "Column" => {
                    // The children's sizes, the spacing and the padding. Across the line, a
                    // child whose size is bound to this positioner's takes it from outside, as
                    // it is left out there.
                    add_content(&mut b.g, f, cw, e);
                    add_content(&mut b.g, f, ch, e);
                    let column = kind == "Column";
                    for c in kids(f, e) {
                        if !(column && sized_by(f, &info, c, e, true)) {
                            let t = b.g.node(f, c, Mw);
                            b.g.edge(cw, t);
                        }
                        if !(!column && sized_by(f, &info, c, e, false)) {
                            let t = b.g.node(f, c, Mh);
                            b.g.edge(ch, t);
                        }
                    }
                }
                "Flow" | "Grid" => {
                    // A Flow's lines wrap at the room it has; a Grid's tracks are its
                    // children's sizes. Both counted blunt, as GridLayout is.
                    for k in [cw, ch] {
                        add_content(&mut b.g, f, k, e);
                        if kind == "Flow" {
                            b.g.edge(k, avw);
                            b.g.edge(k, avh);
                        }
                        kid_nodes(&mut b, k, true, true);
                    }
                }
                // Not an Image: it holds children, but its size is its
                // picture's, whatever they reach.
                k if is_free(k) && k != "Flickable" && k != "Image" => {
                    // The extent of the children: each one's measured size, pushed out by where
                    // it says it is. A child anchored on an axis is placed from this element's
                    // size, so it is left out of the extent on that axis -- unless a state
                    // takes the anchor away. A child a ParentChange can move in counts as well.
                    add_content(&mut b.g, f, cw, e);
                    add_content(&mut b.g, f, ch, e);
                    let mut held = kids(f, e);
                    held.extend(x.alt_children.iter().copied());
                    for c in held {
                        let cx = f.elem(c);
                        if !always_anchored(cx, true) && !sized_by(f, &info, c, e, true) {
                            let t = b.g.node(f, c, Mw);
                            b.g.edge(cw, t);
                            b.g.slot(cw, slot_of(cx, "x"));
                            b.g.slot(cw, state_slot_of(f, cx, "x"));
                        }
                        if !always_anchored(cx, false) && !sized_by(f, &info, c, e, false) {
                            let t = b.g.node(f, c, Mh);
                            b.g.edge(ch, t);
                            b.g.slot(ch, slot_of(cx, "y"));
                            b.g.slot(ch, state_slot_of(f, cx, "y"));
                        }
                    }
                }
                "ScrollView" if !kids(f, e).is_empty() => {
                    // Only the cross axis has content: along the scrolling axis a ScrollView
                    // measures to nothing.
                    let vert = scroll_vertical(x);
                    let k = if vert { cw } else { ch };
                    add_content(&mut b.g, f, k, e);
                    let t = b.g.node(f, kids(f, e)[0], if vert { Mw } else { Mh });
                    b.g.edge(k, t);
                }
                _ => {}
            }

            // ---- constraints and rect, from the parent ----
            let Some(parent) = x.parent else {
                for k in [Avw, Avh, Rx, Ry, Rw, Rh] {
                    let nk = n(&b, k);
                    b.g.slot(nk, info.bounds_slot);
                }
                continue;
            };
            // What the states change about where it is: its anchors, and its parent, which
            // is then any of those a ParentChange can give it.
            for ao in info.anchor_ovs.iter().filter(|ao| ao.elem == Some(e)) {
                for k in [Avw, Avh, Rx, Ry, Rw, Rh] {
                    let nk = n(&b, k);
                    b.g.slot(nk, ao.slot);
                }
            }
            for po in info.parent_ovs.iter().filter(|po| po.elem == Some(e)) {
                for k in [Avw, Avh, Rx, Ry, Rw, Rh] {
                    let nk = n(&b, k);
                    b.g.slot(nk, po.slot);
                }
            }

            let mut parents = vec![parent];
            parents.extend(x.alt_parents.iter().copied());
            for p in parents {
                let pk = parent_kind_for(f, p, x).to_string();
                let pn = |b: &Builder, k: Node| b.g.node(f, p, k);
                // Mirroring can turn a child's position over, and whether it does is decided
                // by the child and by everything above it that hands mirroring down.
                let rx = n(&b, Rx);
                let mut up = Some(e);
                while let Some(u) = up {
                    for name in ["LayoutMirroring.enabled", "LayoutMirroring.childrenInherit"] {
                        b.g.slot(rx, slot_of(f.elem(u), name));
                        b.g.slot(rx, state_slot_of(f, f.elem(u), name));
                    }
                    up = f.elem(u).parent;
                }

                if pk == "VerticalLayout" || pk == "HorizontalLayout" {
                    let vert = pk == "VerticalLayout";
                    let (m_m, m_c) = if vert { (Mh, Mw) } else { (Mw, Mh) };
                    let (r_m, r_c) = if vert { (Rh, Rw) } else { (Rw, Rh) };
                    let (p_m, p_c) = if vert { (Ry, Rx) } else { (Rx, Ry) };
                    let av_c = if vert { Avw } else { Avh };
                    let content = b.content_of(f, p);

                    // Constraints: the cross axis comes down from the parent, at measure time
                    // from its own constraints, at arrange time from its resolved rect.
                    let (nav, pav, prc) = (n(&b, av_c), pn(&b, av_c), pn(&b, r_c));
                    b.g.edge(nav, pav);
                    add_inputs(&mut b.g, f, nav, p, vert);
                    b.g.edge(nav, prc);
                    b.g.edge(nav, content);

                    // Cross size and position.
                    let align = across_mode(x, vert);
                    let (nrc, nmc, npc, ppc) = (n(&b, r_c), n(&b, m_c), n(&b, p_c), pn(&b, p_c));
                    b.g.edge(nrc, prc);
                    b.g.edge(nrc, content);
                    add_inputs(&mut b.g, f, nrc, e, vert);
                    if align != "stretch" {
                        b.g.edge(nrc, nmc);
                    }
                    add_inputs(&mut b.g, f, npc, e, vert); // its own margins across
                    b.g.edge(npc, ppc);
                    b.g.edge(npc, content);
                    if matches!(align.as_str(), "center" | "end" | "any") {
                        b.g.edge(npc, prc);
                        b.g.edge(npc, nrc);
                    }

                    // Main size: its own measurement, plus a share of the slack if it
                    // stretches -- and the slack depends on every sibling.
                    let (nrm, nmm, prm) = (n(&b, r_m), n(&b, m_m), pn(&b, r_m));
                    b.g.edge(nrm, nmm);
                    add_inputs(&mut b.g, f, nrm, e, !vert);
                    if fills_along(x, !vert) {
                        b.g.edge(nrm, prm);
                        b.g.edge(nrm, content);
                        let st = b.stretch_of(f, p, m_m);
                        b.g.edge(nrm, st);
                    }
                    // Placed inside a wider cell along the line by its Layout.alignment
                    // (S3-11): from its own size and the cell's.
                    let npm = n(&b, p_m);
                    if aligned_along(x) {
                        b.g.edge(npm, nrm);
                        b.g.edge(npm, nmm);
                    }
                    // Main position: everything before it in the run.
                    let ppm = pn(&b, p_m);
                    b.g.edge(npm, ppm);
                    b.g.edge(npm, content);
                    let bf = b.before(f, p, e, r_m);
                    b.g.edge(npm, bf);
                } else if pk == "StackLayout" {
                    // Every child is given the stack's whole rect.
                    for k in [Avw, Avh] {
                        let (nk, pk2, pr) = (n(&b, k), pn(&b, k), pn(&b, if k == Avw { Rw } else { Rh }));
                        b.g.edge(nk, pk2);
                        b.g.edge(nk, pr);
                        add_inputs(&mut b.g, f, nk, p, k == Avw);
                        let content = b.content_of(f, p);
                        b.g.edge(nk, content);
                    }
                    for k in [Rx, Ry, Rw, Rh] {
                        let (nk, pk2) = (n(&b, k), pn(&b, k));
                        b.g.edge(nk, pk2);
                    }
                } else if pk == "Row" || pk == "Column" {
                    // Sliding into place: moved in every frame the positioner's transitions
                    // run.
                    let motion = f.elem(p).motion_slot;
                    let (rx, ry) = (n(&b, Rx), n(&b, Ry));
                    b.g.slot(rx, motion);
                    b.g.slot(ry, motion);

                    let horiz = pk == "Row";
                    let av_c = if horiz { Avh } else { Avw };
                    let (m_m, m_c) = if horiz { (Mw, Mh) } else { (Mh, Mw) };
                    let (r_m, r_c) = if horiz { (Rw, Rh) } else { (Rh, Rw) };
                    let (p_m, p_c) = if horiz { (Rx, Ry) } else { (Ry, Rx) };
                    let content = b.content_of(f, p);

                    // Across the line a child is measured against what the positioner had,
                    // less its padding; along it, against nothing.
                    let (nav, pav, prc) = (n(&b, av_c), pn(&b, av_c), pn(&b, r_c));
                    b.g.edge(nav, pav);
                    b.g.edge(nav, prc);
                    add_inputs(&mut b.g, f, nav, p, !horiz);
                    b.g.edge(nav, content);

                    // Its size is its own.
                    let (nrm, nmm, nrc, nmc) = (n(&b, r_m), n(&b, m_m), n(&b, r_c), n(&b, m_c));
                    b.g.edge(nrm, nmm);
                    add_inputs(&mut b.g, f, nrm, e, horiz);
                    b.g.edge(nrc, nmc);
                    add_inputs(&mut b.g, f, nrc, e, !horiz);

                    // Along the line: after every sibling before it, or after it when laid out
                    // right to left, so all of them count.
                    let (npm, ppm, prm) = (n(&b, p_m), pn(&b, p_m), pn(&b, r_m));
                    b.g.edge(npm, ppm);
                    b.g.edge(npm, prm);
                    b.g.edge(npm, content);
                    let bf = b.before(f, p, e, r_m);
                    b.g.edge(npm, bf);
                    if let Some(rest) = b.after(f, p, e, r_m) {
                        b.g.edge(npm, rest);
                    }

                    // Across it: by its alignment inside the line.
                    let (npc, ppc) = (n(&b, p_c), pn(&b, p_c));
                    b.g.edge(npc, ppc);
                    b.g.edge(npc, prc);
                    b.g.edge(npc, content);
                    b.g.edge(npc, nrc);
                } else if pk == "Flow" || pk == "Grid" {
                    let motion = f.elem(p).motion_slot;
                    let (rx, ry) = (n(&b, Rx), n(&b, Ry));
                    b.g.slot(rx, motion);
                    b.g.slot(ry, motion);
                    // A Flow's child is measured against the room its lines wrap at; a Grid's
                    // against nothing.
                    if pk == "Flow" {
                        for k in [Avw, Avh] {
                            let (nk, pk2, pr) = (n(&b, k), pn(&b, k), pn(&b, if k == Avw { Rw } else { Rh }));
                            b.g.edge(nk, pk2);
                            b.g.edge(nk, pr);
                            add_inputs(&mut b.g, f, nk, p, k == Avw);
                            let content = b.content_of(f, p);
                            b.g.edge(nk, content);
                        }
                    }
                    let (rw, mw, rh, mh) = (n(&b, Rw), n(&b, Mw), n(&b, Rh), n(&b, Mh));
                    b.g.edge(rw, mw);
                    add_inputs(&mut b.g, f, rw, e, true);
                    b.g.edge(rh, mh);
                    add_inputs(&mut b.g, f, rh, e, false);
                    // Where it goes depends on every sibling's size. Blunt on purpose.
                    for k in [Rx, Ry] {
                        let nk = n(&b, k);
                        for pk2 in [Rx, Ry, Rw, Rh] {
                            let t = pn(&b, pk2);
                            b.g.edge(nk, t);
                        }
                        let content = b.content_of(f, p);
                        b.g.edge(nk, content);
                        let am = b.all_m_of(f, p);
                        b.g.edge(nk, am);
                    }
                } else if is_free(&pk) {
                    // What a child's percentages and `fill` resolve against: what the parent
                    // was offered when it measures, and the size it was given when it arranges.
                    for k in [Avw, Avh] {
                        let horiz = k == Avw;
                        let (nk, pk2, pr) = (n(&b, k), pn(&b, k), pn(&b, if horiz { Rw } else { Rh }));
                        b.g.edge(nk, pk2);
                        b.g.edge(nk, pr);
                        add_inputs(&mut b.g, f, nk, p, horiz);
                        let content = b.content_of(f, p);
                        b.g.edge(nk, content);
                    }
                    // Its own x and y from the parent's corner at its own size, or the lines it
                    // follows, per axis -- in every state.
                    place_axis(&mut b.g, f, e, p, true, None);
                    place_axis(&mut b.g, f, e, p, false, None);
                    for alt in &x.anchor_alts {
                        place_axis(&mut b.g, f, e, p, true, Some(alt));
                        place_axis(&mut b.g, f, e, p, false, Some(alt));
                    }
                    // A Loader given a size gives it to what it made.
                    if pk == "Loader" {
                        let (rw, rh, prw, prh) = (n(&b, Rw), n(&b, Rh), pn(&b, Rw), pn(&b, Rh));
                        b.g.edge(rw, prw);
                        b.g.edge(rh, prh);
                        add_inputs(&mut b.g, f, rw, p, true);
                        add_inputs(&mut b.g, f, rh, p, false);
                    }
                    // Inside a Flickable, where a child is moves with the content.
                    if pk == "Flickable"
                        && let Some(&ss) = self.scroll_slot.get(&p)
                    {
                        let (rx, ry) = (n(&b, Rx), n(&b, Ry));
                        b.g.slot(rx, ss);
                        b.g.slot(ry, ss);
                    }
                } else if pk == "GridLayout" {
                    // Column widths come from every child, so this is blunt on purpose. Where
                    // the grid is moves its children and sizes none of them: with the grid's
                    // place behind a child's size too, a grid in a window's footer (a
                    // NavigationBar) made the window's body margin, which reads the footer's
                    // height, depend on itself through the footer's y -- a layout cycle that
                    // was none (controls audit 2026-12-31).
                    for k in [Avw, Rx, Ry, Rw, Rh] {
                        let nk = n(&b, k);
                        for pk2 in [Avw, Rx, Ry, Rw] {
                            if matches!(pk2, Rx | Ry) && !matches!(k, Rx | Ry) {
                                continue;
                            }
                            let t = pn(&b, pk2);
                            b.g.edge(nk, t);
                        }
                        add_inputs(&mut b.g, f, nk, p, true);
                        let content = b.content_of(f, p);
                        b.g.edge(nk, content);
                        let am = b.all_m_of(f, p);
                        b.g.edge(nk, am);
                    }
                } else if pk == "ScrollView" {
                    let vert = scroll_vertical(f.elem(p));
                    let m_m = if vert { Mh } else { Mw };
                    let (r_m, r_c) = if vert { (Rh, Rw) } else { (Rw, Rh) };
                    let (p_m, p_c) = if vert { (Ry, Rx) } else { (Rx, Ry) };
                    let av_c = if vert { Avw } else { Avh };
                    let content = b.content_of(f, p);

                    let (nav, pav, prc) = (n(&b, av_c), pn(&b, av_c), pn(&b, r_c));
                    b.g.edge(nav, pav);
                    add_inputs(&mut b.g, f, nav, p, vert);
                    b.g.edge(nav, prc);
                    b.g.edge(nav, content);

                    let (nrc, npc, ppc) = (n(&b, r_c), n(&b, p_c), pn(&b, p_c));
                    b.g.edge(nrc, prc);
                    b.g.edge(nrc, content);
                    b.g.edge(npc, ppc);
                    b.g.edge(npc, content);

                    let (nrm, nmm, npm, ppm) = (n(&b, r_m), n(&b, m_m), n(&b, p_m), pn(&b, p_m));
                    b.g.edge(nrm, nmm);
                    b.g.edge(npm, ppm);
                    b.g.edge(npm, content);
                    if let Some(&ss) = self.scroll_slot.get(&p) {
                        b.g.slot(npm, ss);
                    }
                }
            }
        }

        // ---- each binding's layout reads -> the slots that can change them ----
        let mut info = info;
        let g = b.g;
        let first_leaf = g.elems * NODES;
        for si in 0..info.slots.len() {
            if info.slots[si].geo_reads.is_empty() {
                continue;
            }
            let mut stack = Vec::new();
            for r in &info.slots[si].geo_reads {
                if !r.watch_only {
                    read_nodes(&g, f, &info, r, &mut stack);
                }
            }
            let mut seen = vec![false; g.adj.len()];
            let mut geo_deps = Vec::new();
            while let Some(cur) = stack.pop() {
                if seen[cur] {
                    continue;
                }
                seen[cur] = true;
                if g.is_leaf(cur) {
                    geo_deps.push((cur - first_leaf) as i32);
                }
                stack.extend_from_slice(&g.adj[cur]);
            }
            // Whether it has been laid out at all: an element whose size is all constants
            // still reads 0 until the first layout that reaches it. That first layout is the
            // component being given its box, which is the bounds changing; so every layout
            // read hears the bounds too.
            geo_deps.push(info.bounds_slot);
            info.slots[si].geo_deps.extend(geo_deps);
        }
        self.current_info = Some(info);
    }
}
