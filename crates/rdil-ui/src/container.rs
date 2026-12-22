//! Item and Rectangle, the containers that place each child where the child says
//! (dil_item.cpp): at its own x and y, at its own size -- or by its anchors.
//!
//! Every Rectangle is one of these, so the free-placement rules, anchors included, are
//! read in one place.

use crate::Cx;
use crate::input::Dispatch;
use crate::paint::GradientDef;
use crate::item::{AnchorLine, AnchorRef, AnchorTarget, Anchors, ItemId, Transit, Tree};
use crate::values::{Color, Constraints, Ctx, Rect, Size, SizeMode, UNBOUNDED, Vec2};

/// A filled, rounded box with an optional border: what a Rectangle is, and what a
/// container paints behind its children when it is given a colour (DIL's `Panel`). A
/// default colour is fully transparent, so one given none draws nothing at all.
#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    pub color: Color,
    pub border_color: Color,
    pub radius: f32,
    pub border: f32,
    /// border.pixelAligned: drawn a whole number of device pixels wide
    pub border_aligned: bool,
    /// Per-corner radii, clockwise from the top left. Less than 0 is "whatever `radius` is".
    pub radius_tl: f32,
    pub radius_tr: f32,
    pub radius_br: f32,
    pub radius_bl: f32,
    /// Per-side border widths. Less than 0 is "whatever `border` is".
    pub border_l: f32,
    pub border_t: f32,
    pub border_r: f32,
    pub border_b: f32,
    /// `gradient: Gradient { ... }`: drawn instead of the colour when it has stops.
    pub gradient: Option<Box<GradientDef>>,
}

impl Default for Panel {
    fn default() -> Panel {
        Panel { color: Color::default(), border_color: Color::default(), radius: 0.0, border: 0.0, border_aligned: true, radius_tl: -1.0, radius_tr: -1.0, radius_br: -1.0, radius_bl: -1.0, border_l: -1.0, border_t: -1.0, border_r: -1.0, border_b: -1.0, gradient: None }
    }
}

/// A container that puts each child where the child says (DIL's `ItemContainer`). Its
/// content size is its children's extent: the furthest right and bottom edge any of them
/// reaches from its own top-left.
#[derive(Clone, Debug, Default)]
pub struct Container {
    pub panel: Panel,
    /// default false: a child may reach outside, as a badge over a corner does.
    pub clip: bool,
    /// A Popup's contentItem: with one child alone, its implicit size is the content's
    /// even when the child fills it.
    pub popup_content: bool,
    pub children: Vec<ItemId>,
}

/// One laid-out child while its container measures: where its leading edge is on each
/// axis once worked out.
struct Kid {
    it: ItemId,
    size: Size,
    lead_at: [f32; 2],
    measured: bool,
    /// 0 not yet, 1 being worked out (a loop of siblings: NaN), 2 known
    lead_state: [u8; 2],
}

impl Tree {
    /// Puts `child` at the end of `container`'s children.
    pub fn add(&mut self, container: ItemId, child: ItemId) {
        if !self.nodes.contains(child.0) {
            return;
        }
        let Some(kids) = self.nodes.get_mut(container.0).and_then(|n| n.kids_mut()) else { return };
        kids.push(child);
        if let Some(n) = self.nodes.get_mut(child.0) {
            n.parent = Some(container);
        }
        // an EditableToolBar's row orders its children again (DIL's BoxLayout::add)
        self.toolbar_child_added(container);
        self.row_order_child_added(container);
        self.relayout(container);
    }

    /// Empties `container`'s children, destroying none: what a repeated block does before
    /// it lists them again, its copies among them (DIL's `children.clear()`).
    pub fn clear_children(&mut self, container: ItemId) {
        if let Some(kids) = self.nodes.get_mut(container.0).and_then(|n| n.kids_mut()) {
            kids.clear();
        }
        self.relayout(container);
    }

    /// ParentChange: moves `it` out of the container holding it and into `to`, at `at` in
    /// its children (at the end when `at` is past it), and says whether it moved.
    pub fn move_item(&mut self, it: ItemId, to: ItemId, at: i32) -> bool {
        let Some(from) = self.nodes.get(it.0).map(|n| n.parent) else { return false };
        if from == Some(to) || self.nodes.get(to.0).and_then(|n| n.container()).is_none() {
            return false;
        }
        // not into itself or anything it holds: the tree would be a loop
        let mut p = Some(to);
        while let Some(x) = p {
            if x == it {
                return false;
            }
            p = self.nodes.get(x.0).and_then(|n| n.parent);
        }
        if let Some(from) = from {
            self.relayout(from);
            if let Some(c) = self.nodes.get_mut(from.0).and_then(|n| n.container_mut())
                && let Some(i) = c.children.iter().position(|&k| k == it)
            {
                c.children.remove(i);
            }
        }
        if let Some(n) = self.nodes.get_mut(it.0) {
            n.parent = Some(to);
        }
        if let Some(c) = self.nodes.get_mut(to.0).and_then(|n| n.container_mut()) {
            if at < 0 || at as usize >= c.children.len() {
                c.children.push(it);
            } else {
                c.children.insert(at as usize, it);
            }
        }
        self.relayout(to);
        true
    }

    /// Where a child's x and y are measured from, as the last layout placed them: the
    /// corner (a Flickable's is its content moved by its position).
    pub fn child_origin(&self, id: ItemId) -> Vec2 {
        self.flick_child_origin(id).unwrap_or_else(|| self.frame(id).tl())
    }

    // ---- ParentAnimation's `via` ----

    /// `it` is held in `via` while `owner` runs, on its way to `home`, at `at`. Its x and
    /// y stay in home's terms, so the container holding it meanwhile adds the difference
    /// between the two as it places it.
    pub fn transit_begin(&mut self, it: ItemId, via: ItemId, home: ItemId, at: i32, owner: u64) {
        self.transit_drop(it);
        self.move_item(it, via, -1);
        self.transits.push(Transit { item: it, home, at, owner });
    }

    /// Takes every item `owner` holds home.
    pub fn transit_end(&mut self, owner: u64) {
        while let Some(i) = self.transits.iter().position(|t| t.owner == owner) {
            let t = self.transits.remove(i);
            self.move_item(t.item, t.home, t.at);
        }
    }

    /// Every trip `owner` holds forgotten, nothing moved.
    pub fn transit_forget(&mut self, owner: u64) {
        self.transits.retain(|t| t.owner != owner);
    }

    /// Forgets `it`'s trip without moving it.
    pub fn transit_drop(&mut self, it: ItemId) {
        if let Some(i) = self.transits.iter().position(|t| t.item == it) {
            self.transits.remove(i);
        }
    }

    /// Where `it` is going, or None when it is not on its way anywhere.
    pub fn transit_home(&self, it: ItemId) -> Option<ItemId> {
        self.transits.iter().find(|t| t.item == it).map(|t| t.home)
    }

    /// What the container placing `it` adds to its x and y: nothing, or the way from its
    /// own corner to its home's, while `it` is on its way there.
    fn transit_offset(&self, container: ItemId, it: ItemId) -> Vec2 {
        match self.transits.iter().find(|t| t.item == it) {
            Some(t) => {
                let (h, o) = (self.child_origin(t.home), self.child_origin(container));
                Vec2 { x: h.x - o.x, y: h.y - o.y }
            }
            None => Vec2 { x: 0.0, y: 0.0 },
        }
    }

    /// The extent of the children, from this item's own top-left. Each is measured against
    /// what this item was offered -- already narrowed by its own width and height -- which
    /// is what a child's percentages and `fill` resolve against.
    ///
    /// A child anchored on an axis is left out of the extent on that axis: where it goes
    /// comes from this item's size, so counting it would be a loop. Except a child held
    /// only by its leading edge to this item's own -- `anchors.top: parent.top` -- which
    /// sits at its margin whatever size this item ends up: childrenRect counts it
    /// there. So is a child held by that edge to a sibling's top or bottom (left or right)
    /// whose own place is one of these.
    pub(crate) fn container_measure_content(&mut self, id: ItemId, c: &Ctx, con: Constraints) -> Size {
        let child = Constraints { max_w: con.max_w, max_h: con.max_h, reference: true, ..Constraints::default() };
        let Some(n) = self.nodes.get(id.0) else { return Size::default() };
        let (w_mode, h_mode) = (n.w_mode, n.h_mode);
        let Some(cont) = n.container() else { return Size::default() };
        let popup_content = cont.popup_content;
        let mut kids: Vec<Kid> = cont.children.iter().filter(|&&k| self.nodes.get(k.0).is_some_and(|n| n.laid_out())).map(|&k| Kid { it: k, size: Size::default(), lead_at: [0.0; 2], measured: false, lead_state: [0; 2] }).collect();

        // a Popup's content item with one child: that child's implicit size
        if popup_content && kids.len() == 1 {
            let only = kids[0].it;
            if self.nodes.get(only.0).and_then(|n| n.anchors.as_ref()).is_some_and(|a| a.horizontal() || a.vertical()) {
                return self.implicit_size(only, c);
            }
        }

        let (mut right, mut bottom) = (0.0f32, 0.0f32);
        for i in 0..kids.len() {
            let it = kids[i].it;
            let (ah, av, hcenter_only, vcenter_only) = match self.nodes.get(it.0).and_then(|n| n.anchors.as_ref()) {
                Some(a) => (
                    a.horizontal(),
                    a.vertical(),
                    a.hcenter.is_set() && !a.left.is_set() && !a.right.is_set(),
                    a.vcenter.is_set() && !a.top.is_set() && !a.bottom.is_set() && !a.baseline.is_set(),
                ),
                None => (false, false, false, false),
            };
            let lh = self.lead(id, &mut kids, i, false, c, child, w_mode, h_mode);
            let lv = self.lead(id, &mut kids, i, true, c, child, w_mode, h_mode);
            if ah && av && lh.is_nan() && lv.is_nan() {
                continue;
            }
            let s = self.kid_size(&mut kids, i, c, child, w_mode, h_mode);
            if !lh.is_nan() {
                right = right.max(lh + s.w);
            }
            if !lv.is_nan() {
                bottom = bottom.max(lv + s.h);
            }
            // Centred on one axis and nothing else on it: wherever the centre lands, the
            // parent has to be at least as big as the child to hold it. This is how a
            // control grows with its content.
            if av && vcenter_only {
                bottom = bottom.max(s.h);
            }
            if ah && hcenter_only {
                right = right.max(s.w);
            }
        }
        Size { w: right, h: bottom }
    }

    /// A child that fills an item sized by its content counts at its own content size --
    /// implicit size of a control whose content item fills it -- and still fills
    /// whatever size the item ends up with when it is arranged.
    fn kid_size(&mut self, kids: &mut [Kid], i: usize, c: &Ctx, child: Constraints, w_mode: SizeMode, h_mode: SizeMode) -> Size {
        if !kids[i].measured {
            let it = kids[i].it;
            let mut cc = child;
            if let Some(n) = self.nodes.get(it.0) {
                if w_mode == SizeMode::Content && n.w_mode == SizeMode::Fill {
                    cc.max_w = UNBOUNDED;
                }
                if h_mode == SizeMode::Content && n.h_mode == SizeMode::Fill {
                    cc.max_h = UNBOUNDED;
                }
            }
            kids[i].size = self.measure(it, c, cc);
            kids[i].measured = true;
        }
        kids[i].size
    }

    /// Where a child's leading edge on an axis is whatever size this item ends up: placed
    /// by x or y; held by that edge, and nothing else on the axis, to this item's own; or
    /// to a sibling's line whose own place is such. NaN when it moves with this item's
    /// size. Right to left the left anchor follows the right edge, which moves with the
    /// width, so it is not one there.
    #[allow(clippy::too_many_arguments)]
    fn lead(&mut self, this: ItemId, kids: &mut [Kid], i: usize, vert: bool, c: &Ctx, child: Constraints, w_mode: SizeMode, h_mode: SizeMode) -> f32 {
        let axis = vert as usize;
        match kids[i].lead_state[axis] {
            2 => return kids[i].lead_at[axis],
            1 => return f32::NAN, // siblings anchored round in a loop
            _ => {}
        }
        kids[i].lead_state[axis] = 1;
        let at = self.lead_worked_out(this, kids, i, vert, c, child, w_mode, h_mode);
        kids[i].lead_state[axis] = 2;
        kids[i].lead_at[axis] = at;
        at
    }

    #[allow(clippy::too_many_arguments)]
    fn lead_worked_out(&mut self, this: ItemId, kids: &mut [Kid], i: usize, vert: bool, c: &Ctx, child: Constraints, w_mode: SizeMode, h_mode: SizeMode) -> f32 {
        let it = kids[i].it;
        let Some(n) = self.nodes.get(it.0) else { return f32::NAN };
        let a: Anchors = match n.anchors.as_deref() {
            Some(a) if (if vert { a.vertical() } else { a.horizontal() }) => *a,
            _ => return if vert { n.y } else { n.x },
        };
        let r = if vert { a.top } else { a.left };
        let others = if vert { a.bottom.is_set() || a.vcenter.is_set() || a.baseline.is_set() } else { a.right.is_set() || a.hcenter.is_set() || n.mirrored() };
        if !r.is_set() || others {
            return f32::NAN;
        }
        let m = a.margin(if vert { a.top_margin } else { a.left_margin });
        let target = match r.item {
            AnchorTarget::Parent => None,
            AnchorTarget::Item(t) if t == this => None,
            AnchorTarget::Item(t) => Some(t),
            AnchorTarget::None => return f32::NAN,
        };
        let Some(target) = target else {
            return if r.line == (if vert { AnchorLine::Top } else { AnchorLine::Left }) { m } else { f32::NAN };
        };
        let Some(j) = kids.iter().position(|k| k.it == target).filter(|&j| j != i) else { return f32::NAN };
        let from = self.lead(this, kids, j, vert, c, child, w_mode, h_mode);
        if from.is_nan() {
            return f32::NAN;
        }
        let s = self.kid_size(kids, j, c, child, w_mode, h_mode);
        let span = if vert { s.h } else { s.w };
        match r.line {
            AnchorLine::Top | AnchorLine::Left => from + m,
            AnchorLine::Bottom | AnchorLine::Right => from + span + m,
            AnchorLine::VCenter | AnchorLine::HCenter => from + span * 0.5 + m,
            _ => f32::NAN,
        }
    }

    /// Half of `px`, an item's width or height: rounded to a whole unit (dp) 
    /// hcenter()/vcenter() round it, unless the item's own anchors.alignWhenCentered says
    /// not to.
    fn half_of(&self, it: ItemId, px: f32, scale: f32) -> f32 {
        if self.nodes.get(it.0).and_then(|n| n.anchors.as_ref()).is_some_and(|a| !a.align_centered) {
            return px * 0.5;
        }
        let s = if scale > 0.0 { scale } else { 1.0 };
        let h = px / s * 0.5;
        (if h >= 0.0 { (h + 0.5).floor() } else { (h - 0.5).ceil() }) * s
    }

    /// Where one line of the parent or of a sibling is, in screen px. The parent's frame
    /// is set at the top of arrange(), and a sibling's by the time anything following it
    /// asks.
    fn line_of(&self, this: ItemId, r: &AnchorRef, scale: f32) -> f32 {
        // a component root's `parent` is whoever places it: this container
        let t = match r.item {
            AnchorTarget::Item(t) => t,
            _ => this,
        };
        let f = self.frame(t);
        match r.line {
            AnchorLine::Left => f.x,
            AnchorLine::Right => f.x + f.w,
            AnchorLine::HCenter => f.x + self.half_of(t, f.w, scale),
            AnchorLine::Top => f.y,
            AnchorLine::Bottom => f.y + f.h,
            AnchorLine::VCenter => f.y + self.half_of(t, f.h, scale),
            AnchorLine::Baseline => f.y + self.baseline(t),
            AnchorLine::None => 0.0,
        }
    }

    /// The rules, one axis at a time. Two anchors on an axis decide the size on it,
    /// which is also what the item is measured against, so a wrapping Text wraps at the
    /// width its anchors give it. One anchor keeps the item's own size and places it; none
    /// leaves it at its x or y.
    fn place_anchored(cx: &mut Cx, this: ItemId, c: &Ctx, it: ItemId, pass: u32, d: Dispatch<'_>) {
        let Some(a) = cx.tree.nodes.get_mut(it.0).and_then(|n| n.anchors.as_deref_mut()) else { return };
        if a.placed == pass {
            return;
        }
        a.placed = pass;
        let a: Anchors = *a;
        let frame = cx.tree.frame(this);

        for r in [a.left, a.right, a.hcenter, a.top, a.bottom, a.vcenter, a.baseline] {
            let AnchorTarget::Item(t) = r.item else { continue };
            if t == this {
                continue;
            }
            let Some(tn) = cx.tree.nodes.get(t.0) else { continue };
            // a hidden sibling is where it would be, keeping its geometry
            let unshown = !tn.laid_out() && !tn.no_layout && tn.parent == Some(this);
            if tn.anchors.is_some() && (tn.laid_out() || unshown) {
                Tree::place_anchored(cx, this, c, t, pass, &mut *d);
            } else if unshown {
                let (tx, ty) = (tn.x, tn.y);
                let s = cx.tree.measure(t, c, Constraints { max_w: frame.w, max_h: frame.h, reference: true, ..Constraints::default() });
                if let Some(tn) = cx.tree.nodes.get_mut(t.0) {
                    tn.place_unshown(Rect { x: frame.x + tx, y: frame.y + ty, w: s.w, h: s.h });
                }
            }
        }

        // ---- horizontal ----
        //
        // Mirrored, an anchored item's left and right swap -- which edge follows, the line
        // it follows, and the margins -- and its centre offset changes sign.
        let (pass_mirror, pass_inherit) = cx.tree.nodes.get(this.0).map_or((false, false), |n| (n.pass_mirror, n.pass_inherit));
        let Some(n) = cx.tree.nodes.get_mut(it.0) else { return };
        n.resolve_mirror(pass_mirror, pass_inherit);
        let (mirrored, laid_out, x, y) = (n.mirrored(), n.laid_out(), n.x, n.y);
        let (mut left, mut right) = (a.left, a.right);
        let (mut lmargin, mut rmargin) = (a.margin(a.left_margin), a.margin(a.right_margin));
        let mut hoffset = a.hcenter_offset;
        if mirrored {
            core::mem::swap(&mut left, &mut right);
            for r in [&mut left, &mut right] {
                r.line = match r.line {
                    AnchorLine::Left => AnchorLine::Right,
                    AnchorLine::Right => AnchorLine::Left,
                    l => l,
                };
            }
            core::mem::swap(&mut lmargin, &mut rmargin);
            hoffset = -hoffset;
        }
        let (has_l, has_r, has_c) = (left.is_set(), right.is_set(), a.hcenter.is_set());
        let l = if has_l { cx.tree.line_of(this, &left, c.scale) + lmargin } else { 0.0 };
        let r = if has_r { cx.tree.line_of(this, &right, c.scale) - rmargin } else { 0.0 };
        let mid_x = if has_c { cx.tree.line_of(this, &a.hcenter, c.scale) + hoffset } else { 0.0 };
        let forced_w = if has_l && has_r {
            (r - l).max(0.0)
        } else if has_l && has_c {
            ((mid_x - l) * 2.0).max(0.0)
        } else if has_r && has_c {
            ((r - mid_x) * 2.0).max(0.0)
        } else {
            -1.0
        };

        // ---- vertical ----
        let (has_t, has_b, has_v, has_bl) = (a.top.is_set(), a.bottom.is_set(), a.vcenter.is_set(), a.baseline.is_set());
        let t = if has_t { cx.tree.line_of(this, &a.top, c.scale) + a.margin(a.top_margin) } else { 0.0 };
        let b = if has_b { cx.tree.line_of(this, &a.bottom, c.scale) - a.margin(a.bottom_margin) } else { 0.0 };
        let cy = if has_v { cx.tree.line_of(this, &a.vcenter, c.scale) + a.vcenter_offset } else { 0.0 };
        let forced_h = if has_t && has_b {
            (b - t).max(0.0)
        } else if has_t && has_v {
            ((cy - t) * 2.0).max(0.0)
        } else if has_b && has_v {
            ((b - cy) * 2.0).max(0.0)
        } else {
            -1.0
        };

        let con = Constraints { max_w: if forced_w >= 0.0 { forced_w } else { frame.w }, max_h: if forced_h >= 0.0 { forced_h } else { frame.h }, reference: true, ..Constraints::default() };
        let s = cx.tree.measure(it, c, con);
        let w = if forced_w >= 0.0 { forced_w } else { s.w };
        let h = if forced_h >= 0.0 { forced_h } else { s.h };

        let px = if has_l {
            l
        } else if has_r {
            r - w
        } else if has_c {
            mid_x - cx.tree.half_of(it, w, c.scale)
        } else {
            frame.x + x
        };
        let py = if has_t {
            t
        } else if has_b {
            b - h
        } else if has_v {
            cy - cx.tree.half_of(it, h, c.scale)
        } else if has_bl {
            cx.tree.line_of(this, &a.baseline, c.scale) + a.baseline_offset - cx.tree.baseline(it)
        } else {
            frame.y + y
        };

        // an AnchorAnimation: from where the item was towards where its anchors put it
        // now, so what it follows can keep moving while it does
        let mut to = Rect { x: px, y: py, w, h };
        if let Some(m) = a.motion.filter(|m| m.live) {
            let o = cx.tree.child_origin(this);
            let k = m.k;
            to.x = o.x + m.from.x + (px - o.x - m.from.x) * k;
            to.y = o.y + m.from.y + (py - o.y - m.from.y) * k;
            to.w = m.from.w + (w - m.from.w) * k;
            to.h = m.from.h + (h - m.from.h) * k;
        }
        if laid_out {
            Tree::arrange_to(cx, it, c, to, &mut *d);
        } else if let Some(n) = cx.tree.nodes.get_mut(it.0) {
            n.place_unshown(to);
        }
    }

    pub(crate) fn container_arrange(cx: &mut Cx, id: ItemId, c: &Ctx, final_rect: Rect, d: Dispatch<'_>) {
        let Some(n) = cx.tree.nodes.get_mut(id.0) else { return };
        n.frame = final_rect;
        let (fills_view, parent, pass_mirror, pass_inherit) = (n.fills_view, n.parent, n.pass_mirror, n.pass_inherit);

        // measured again against the size actually granted, which is what a child's
        // percentages mean once there is one
        let child = Constraints { max_w: final_rect.w, max_h: final_rect.h, reference: true, ..Constraints::default() };

        // Everything placed by x and y first, so a sibling anchored to one finds it where
        // it is. Anchored children after, each once, the siblings it follows before it.
        //
        // A control that fills a ScrollView (a TextArea) has its frame placed on the view
        // instead, so the frame stays where it is while the text scrolls.
        let view = if fills_view { parent.and_then(|p| cx.tree.view_rect(p)) } else { None };
        // the view inside an item's own anchor margins, as it would be inside the control
        let pinned_rect = |tree: &Tree, it: ItemId, view: Rect| -> Rect {
            match tree.nodes.get(it.0).and_then(|n| n.anchors.as_deref()) {
                Some(a) => {
                    let (l, rr) = (a.margin(a.left_margin), a.margin(a.right_margin));
                    let (t, b) = (a.margin(a.top_margin), a.margin(a.bottom_margin));
                    Rect { x: view.x + l, y: view.y + t, w: (view.w - l - rr).max(0.0), h: (view.h - t - b).max(0.0) }
                }
                None => view,
            }
        };
        let mut any_anchored = false;
        for i in 0..cx.tree.child_count(id) {
            let Some(it) = cx.tree.child_at(id, i) else { continue };
            let Some(k) = cx.tree.nodes.get(it.0) else { continue };
            if !k.laid_out() {
                continue;
            }
            let (view_clip, had_clip_rect, view_background, anchored, x, y) = (k.view_clip, k.has_view_clip_rect, k.view_background, k.anchors.is_some(), k.x, k.y);
            if view_clip {
                // the clip stays on the view while what it cuts moves under it
                if view.is_some() || had_clip_rect {
                    cx.tree.repaint(it);
                }
                let rect = view.map(|v| pinned_rect(&cx.tree, it, v));
                if let Some(k) = cx.tree.nodes.get_mut(it.0) {
                    k.has_view_clip_rect = rect.is_some();
                    if let Some(rect) = rect {
                        k.view_clip_rect = rect;
                    }
                }
            }
            if let (Some(v), true) = (view, view_background) {
                let rect = pinned_rect(&cx.tree, it, v);
                if let Some(k) = cx.tree.nodes.get_mut(it.0) {
                    k.resolve_mirror(pass_mirror, pass_inherit);
                }
                Tree::arrange_to(cx, it, c, rect, &mut *d);
                continue;
            }
            if anchored {
                any_anchored = true;
                continue;
            }
            let s = cx.tree.measure(it, c, child);
            if let Some(k) = cx.tree.nodes.get_mut(it.0) {
                k.resolve_mirror(pass_mirror, pass_inherit); // x itself is never mirrored
            }
            let off = if cx.tree.transits.is_empty() { Vec2 { x: 0.0, y: 0.0 } } else { cx.tree.transit_offset(id, it) };
            Tree::arrange_to(cx, it, c, Rect { x: final_rect.x + x + off.x, y: final_rect.y + y + off.y, w: s.w, h: s.h }, &mut *d);
        }
        if !any_anchored {
            return;
        }

        cx.tree.pass = cx.tree.pass.wrapping_add(1);
        let pass = cx.tree.pass;
        if view.is_some() {
            for i in 0..cx.tree.child_count(id) {
                if let Some(k) = cx.tree.child_at(id, i).and_then(|it| cx.tree.nodes.get_mut(it.0))
                    && k.view_background
                    && let Some(a) = k.anchors.as_deref_mut()
                {
                    a.placed = pass; // placed on the view above
                }
            }
        }
        for i in 0..cx.tree.child_count(id) {
            let Some(it) = cx.tree.child_at(id, i) else { continue };
            if cx.tree.nodes.get(it.0).is_some_and(|k| k.laid_out() && k.anchors.is_some()) {
                Tree::place_anchored(cx, id, c, it, pass, &mut *d);
            }
        }
    }
}
