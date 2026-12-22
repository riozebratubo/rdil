// rdil-ui's positioning without a screen: the port of DIL's
// tests/runtime-layout/layout_dtest.cpp. Frames are compared with numbers worked out by
// hand from the layout rules. Everything is in px with no scale, so a number here is the number
// in the frame. Text is left out: it needs a font, and what is under test is where things
// go, not how wide a string is.
//
// DIL's file reads the paint order from a Rectangle subclass that logs its paint; here it
// is read from the draw list, each rectangle a colour of its own. Which item takes a tap
// comes over with hit-testing, and is marked where it goes.
//
//   cargo test -p rdil-ui --test layout

use rdil_test::*;
use rdil_render::draw::{ClipRect, DrawList};
use rdil_ui::{Align, AnchorLine, AnchorRef, AnchorTarget, Anchors, Axis, BoxLayout, Color, Constraints, Container, Ctx, Flow, Grid, GridLayout, ItemId, Kind, LayoutAttached, Node, Positioner, Rect, Size, SizeMode, StackLayout, Tree, UNBOUNDED};

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

/// One block's tree, with DIL's helpers over it.
struct T {
    tree: Tree,
    c: Ctx,
}

impl T {
    fn new() -> T {
        T { tree: Tree::new(), c: Ctx::default() }
    }
    fn item(&mut self) -> ItemId {
        self.tree.create(Kind::Item(Container::default()))
    }
    fn rect(&mut self) -> ItemId {
        self.tree.create(Kind::Rectangle(Container::default()))
    }
    /// A Rectangle of a fixed size, like `Rectangle { width: w; height: h }`.
    fn fixed_rect(&mut self, w: f32, h: f32) -> ItemId {
        let r = self.rect();
        self.fixed(r, w, h);
        r
    }
    fn hlayout(&mut self) -> ItemId {
        self.tree.create(Kind::HorizontalLayout(BoxLayout::new(Axis::Horizontal)))
    }
    fn vlayout(&mut self) -> ItemId {
        self.tree.create(Kind::VerticalLayout(BoxLayout::new(Axis::Vertical)))
    }
    fn n(&mut self, it: ItemId) -> &mut Node {
        self.tree.get_mut(it).expect("the item is in the tree")
    }
    fn fixed(&mut self, it: ItemId, w: f32, h: f32) {
        let n = self.n(it);
        (n.w_mode, n.w_frac, n.w_off) = (SizeMode::Affine, 0.0, w);
        (n.h_mode, n.h_frac, n.h_off) = (SizeMode::Affine, 0.0, h);
    }
    fn add(&mut self, p: ItemId, kids: &[ItemId]) {
        for &k in kids {
            self.tree.add(p, k);
        }
    }
    fn anchors(&mut self, it: ItemId) -> &mut Anchors {
        self.n(it).anchors.get_or_insert_with(|| Box::new(Anchors::default()))
    }
    fn layout(&mut self, it: ItemId) -> &mut LayoutAttached {
        self.n(it).layout.get_or_insert_with(|| Box::new(LayoutAttached::default()))
    }
    fn pos(&mut self, it: ItemId) -> &mut Positioner {
        match &mut self.n(it).kind {
            Kind::Row(p) | Kind::Column(p) => p,
            Kind::Flow(f) => &mut f.pos,
            Kind::Grid(g) => &mut g.pos,
            _ => panic!("not a positioner"),
        }
    }
    fn boxl(&mut self, it: ItemId) -> &mut BoxLayout {
        match &mut self.n(it).kind {
            Kind::VerticalLayout(b) | Kind::HorizontalLayout(b) => b,
            _ => panic!("not a box layout"),
        }
    }
    fn grid(&mut self, it: ItemId) -> &mut Grid {
        match &mut self.n(it).kind {
            Kind::Grid(g) => g,
            _ => panic!("not a Grid"),
        }
    }
    fn grid_layout(&mut self, it: ItemId) -> &mut GridLayout {
        match &mut self.n(it).kind {
            Kind::GridLayout(g) => g,
            _ => panic!("not a GridLayout"),
        }
    }
    fn measure(&mut self, it: ItemId, con: Constraints) -> Size {
        let c = self.c;
        self.tree.measure(it, &c, con)
    }
    fn implicit(&mut self, it: ItemId) -> Size {
        let c = self.c;
        self.tree.implicit_size(it, &c)
    }
    /// Lays `root` out into a rect, as a component's layout() does. A tree built by hand
    /// here writes fields straight, with no generated code to mark what it changed: lay
    /// all of it out.
    fn lay_out(&mut self, root: ItemId, x: f32, y: f32, w: f32, h: f32) {
        let c = self.c;
        self.tree.relayout_all();
        self.tree.measure(root, &c, boxed(w, h));
        self.n(root).resolve_mirror(false, false); // as the generated layout() does
        let mut cx = rdil_ui::Cx::new();
        std::mem::swap(&mut cx.tree, &mut self.tree);
        Tree::arrange_whole(&mut cx, root, &c, Rect::new(x, y, w, h), &mut |_, _, _| {});
        std::mem::swap(&mut cx.tree, &mut self.tree);
    }
    /// A Rectangle of a fixed size that paints `id` as its colour.
    fn mark(&mut self, id: u8, w: f32, h: f32) -> ItemId {
        let r = self.fixed_rect(w, h);
        if let Kind::Rectangle(k) = &mut self.n(r).kind {
            k.panel.color = Color::rgba(id, 0, 0, 255);
        }
        r
    }
    /// The marks in the order they were painted, by rendering `root`.
    fn painted(&mut self, root: ItemId) -> Vec<u8> {
        let c = self.c;
        let mut dl = DrawList::new();
        dl.begin(ClipRect::new(0.0, 0.0, 1000.0, 1000.0));
        // (what a recording would replay is the same drawing; painted afresh here)
        self.tree.set_paint_caching(false);
        let mut cx = rdil_ui::Cx::new();
        std::mem::swap(&mut cx.tree, &mut self.tree);
        Tree::render(&mut cx, root, &c, &mut dl, &mut |_, _, _| {});
        std::mem::swap(&mut cx.tree, &mut self.tree);
        let mut out: Vec<u8> = Vec::new();
        for v in dl.vertices() {
            let id = (v.col & 0xFF) as u8;
            if out.last() != Some(&id) {
                out.push(id);
            }
        }
        out
    }
    fn check_rect(&self, it: ItemId, x: f32, y: f32, w: f32, h: f32, what: &str) {
        let f = self.tree.frame(it);
        expect2!(near(f.x, x) && near(f.y, y) && near(f.w, w) && near(f.h, h), format!("{what}: got {:.2},{:.2} {:.2}x{:.2}, want {x:.2},{y:.2} {w:.2}x{h:.2}", f.x, f.y, f.w, f.h));
    }
}

fn check_size(s: Size, w: f32, h: f32, what: &str) {
    expect2!(near(s.w, w) && near(s.h, h), format!("{what}: got {:.2}x{:.2}, want {w:.2}x{h:.2}", s.w, s.h));
}

fn unbounded() -> Constraints {
    Constraints::default()
}

fn boxed(w: f32, h: f32) -> Constraints {
    Constraints { max_w: w, max_h: h, ..Constraints::default() }
}

fn line(it: ItemId, l: AnchorLine) -> AnchorRef {
    AnchorRef { item: AnchorTarget::Item(it), line: l }
}

//-----------------------------------------------------------------------------
// Stage 1: Item, x, y, z, implicit size
//-----------------------------------------------------------------------------

rdil_test!(Layout, stage1, {
    // The extent of the children, from the item's own corner.
    {
        let mut t = T::new();
        let item = t.item();
        let (a, b) = (t.fixed_rect(40.0, 40.0), t.fixed_rect(40.0, 20.0));
        t.n(b).x = 30.0;
        t.add(item, &[a, b]);
        t.n(item).w_mode = SizeMode::Content;
        check_size(t.measure(item, unbounded()), 70.0, 40.0, "extent of two children");
        check_size(t.implicit(item), 70.0, 40.0, "implicit size is the extent");

        t.lay_out(item, 100.0, 200.0, 300.0, 100.0);
        t.check_rect(a, 100.0, 200.0, 40.0, 40.0, "first child at its corner");
        t.check_rect(b, 130.0, 200.0, 40.0, 20.0, "second child at x 30");

        t.n(b).y = -10.0;
        t.tree.relayout(b);
        check_size(t.measure(item, unbounded()), 70.0, 40.0, "a child above the corner adds nothing");
    }

    // A child's fill and percentages are of the item's own size.
    {
        let mut t = T::new();
        let item = t.item();
        let (fill, half) = (t.rect(), t.rect());
        (t.n(fill).h_mode, t.n(fill).h_off) = (SizeMode::Affine, 10.0);
        let h = t.n(half);
        (h.w_mode, h.w_frac, h.h_mode, h.h_frac, h.x) = (SizeMode::Affine, 0.5, SizeMode::Affine, 0.25, 20.0);
        t.add(item, &[fill, half]);
        t.lay_out(item, 0.0, 0.0, 300.0, 80.0);
        t.check_rect(fill, 0.0, 0.0, 300.0, 10.0, "fill takes the item's width");
        t.check_rect(half, 20.0, 0.0, 150.0, 20.0, "50% and 25% of the item");
    }

    // A child written larger than the item is that large: an Item puts each child at its
    // own size.
    {
        let mut t = T::new();
        let item = t.item();
        let (wide, fill) = (t.fixed_rect(160.0, 16.0), t.rect());
        t.n(wide).x = -30.0;
        (t.n(fill).h_mode, t.n(fill).h_off) = (SizeMode::Affine, 10.0);
        t.add(item, &[wide, fill]);
        t.lay_out(item, 0.0, 0.0, 100.0, 60.0);
        t.check_rect(wide, -30.0, 0.0, 160.0, 16.0, "an explicit width wider than the item is kept");
        t.check_rect(fill, 0.0, 0.0, 100.0, 10.0, "while fill is still the item's width");
    }

    // implicitWidth given a value, and an empty item.
    {
        let mut t = T::new();
        let item = t.item();
        let a = t.fixed_rect(40.0, 40.0);
        t.add(item, &[a]);
        (t.n(item).w_mode, t.n(item).implicit_w) = (SizeMode::Content, 120.0);
        check_size(t.measure(item, unbounded()), 120.0, 40.0, "implicitWidth replaces the extent");
        check_size(t.implicit(item), 120.0, 40.0, "and is what implicitWidth reads");

        let empty = t.item();
        t.n(empty).w_mode = SizeMode::Content;
        check_size(t.measure(empty, boxed(300.0, 300.0)), 0.0, 0.0, "nothing inside is 0 x 0");
    }

    // A Rectangle holding nothing measures as it always did.
    {
        let mut t = T::new();
        let r = t.rect();
        check_size(t.measure(r, boxed(300.0, 300.0)), 300.0, 0.0, "a childless Rectangle fills, 0 tall");
    }

    // z: lowest first, ties in the order added.
    {
        let mut t = T::new();
        let item = t.item();
        let (a, b, d, e) = (t.mark(1, 50.0, 50.0), t.mark(2, 50.0, 50.0), t.mark(3, 50.0, 50.0), t.mark(4, 50.0, 50.0));
        (t.n(a).z, t.n(b).z, t.n(e).z) = (2.0, 1.0, 1.0);
        t.add(item, &[a, b, d, e]);
        t.lay_out(item, 0.0, 0.0, 100.0, 100.0);
        expect2!(t.painted(item) == [3, 2, 4, 1], "paint order by z, ties as written");

        // (the highest z takes the tap; a tie goes to the later one -- with hit-testing)

        t.n(a).z = -1.0;
        expect2!(t.painted(item) == [1, 3, 2, 4], "a negative z paints first");
    }

    // (a child reaching outside an unclipped item still takes a tap there -- with
    // hit-testing)
});

//-----------------------------------------------------------------------------
// Stage 2: anchors
//-----------------------------------------------------------------------------

rdil_test!(Layout, stage2, {
    // Left and right, with margins and one per-edge margin: the width is theirs.
    {
        let mut t = T::new();
        let parent = t.item();
        let bar = t.fixed_rect(40.0, 10.0); // the 40 is overridden
        let a = t.anchors(bar);
        a.left = line(parent, AnchorLine::Left);
        a.right = line(parent, AnchorLine::Right);
        a.margins = 8.0;
        a.right_margin = 20.0;
        t.add(parent, &[bar]);
        t.lay_out(parent, 10.0, 20.0, 300.0, 100.0);
        t.check_rect(bar, 18.0, 20.0, 272.0, 10.0, "left and right decide the width, margins in");
    }

    // One anchor keeps the item's own size; a centre centres it.
    {
        let mut t = T::new();
        let parent = t.item();
        let (r1, r2, r3) = (t.fixed_rect(40.0, 10.0), t.fixed_rect(50.0, 20.0), t.fixed_rect(20.0, 20.0));
        let a1 = t.anchors(r1);
        a1.right = line(parent, AnchorLine::Right);
        a1.margins = 4.0;
        let a2 = t.anchors(r2);
        a2.hcenter = line(parent, AnchorLine::HCenter);
        a2.vcenter = line(parent, AnchorLine::VCenter);
        a2.hcenter_offset = 10.0;
        let a3 = t.anchors(r3);
        a3.bottom = line(parent, AnchorLine::Bottom);
        a3.bottom_margin = 5.0;
        t.n(r3).x = 7.0;
        t.add(parent, &[r1, r2, r3]);
        t.lay_out(parent, 0.0, 0.0, 300.0, 100.0);
        t.check_rect(r1, 256.0, 0.0, 40.0, 10.0, "right with a margin, y from its own y");
        t.check_rect(r2, 135.0, 40.0, 50.0, 20.0, "both centres, with a horizontal offset");
        t.check_rect(r3, 7.0, 75.0, 20.0, 20.0, "bottom with its own margin, x from its own x");
    }

    // Following a sibling written after it: that sibling is placed first.
    {
        let mut t = T::new();
        let parent = t.item();
        let (follower, leader) = (t.fixed_rect(30.0, 30.0), t.fixed_rect(40.0, 20.0));
        (t.n(leader).x, t.n(leader).y) = (50.0, 10.0);
        let a = t.anchors(follower);
        a.left = line(leader, AnchorLine::Right);
        a.left_margin = 6.0;
        a.top = line(leader, AnchorLine::Top);
        t.add(parent, &[follower, leader]);
        t.lay_out(parent, 0.0, 0.0, 300.0, 100.0);
        t.check_rect(follower, 96.0, 10.0, 30.0, 30.0, "to the right of a later sibling");
    }

    // A chain of anchored siblings, written in the opposite order.
    {
        let mut t = T::new();
        let parent = t.item();
        let (a, b, d) = (t.fixed_rect(20.0, 10.0), t.fixed_rect(20.0, 10.0), t.fixed_rect(20.0, 10.0));
        t.anchors(a).left = line(b, AnchorLine::Right);
        t.anchors(b).left = line(d, AnchorLine::Right);
        t.anchors(d).left = line(parent, AnchorLine::Left);
        t.anchors(d).left_margin = 10.0;
        t.add(parent, &[a, b, d]);
        t.lay_out(parent, 0.0, 0.0, 300.0, 100.0);
        t.check_rect(d, 10.0, 0.0, 20.0, 10.0, "the head of the chain");
        t.check_rect(b, 30.0, 0.0, 20.0, 10.0, "the middle");
        t.check_rect(a, 50.0, 0.0, 20.0, 10.0, "the tail, written first");

        // A second pass places everything again, once.
        t.anchors(d).left_margin = 0.0;
        t.lay_out(parent, 0.0, 0.0, 300.0, 100.0);
        t.check_rect(a, 40.0, 0.0, 20.0, 10.0, "a second arrange follows the change");
    }

    // An edge and a centre decide the size between them.
    {
        let mut t = T::new();
        let parent = t.item();
        let r = t.rect();
        let a = t.anchors(r);
        a.left = line(parent, AnchorLine::Left);
        a.left_margin = 10.0;
        a.hcenter = line(parent, AnchorLine::HCenter);
        a.top = line(parent, AnchorLine::Top);
        a.vcenter = line(parent, AnchorLine::VCenter);
        t.add(parent, &[r]);
        t.lay_out(parent, 0.0, 0.0, 300.0, 100.0);
        t.check_rect(r, 10.0, 0.0, 280.0, 100.0, "left + horizontalCenter, top + verticalCenter");
    }

    // A baseline: anything but text has its baseline at its top.
    {
        let mut t = T::new();
        let parent = t.item();
        let (target, r) = (t.fixed_rect(50.0, 30.0), t.fixed_rect(10.0, 10.0));
        t.n(target).y = 20.0;
        let a = t.anchors(r);
        a.baseline = line(target, AnchorLine::Baseline);
        a.baseline_offset = 3.0;
        a.left = line(target, AnchorLine::Right);
        t.add(parent, &[target, r]);
        t.lay_out(parent, 0.0, 0.0, 300.0, 100.0);
        t.check_rect(r, 50.0, 23.0, 10.0, 10.0, "baseline of a box is its top, plus the offset");
    }

    // Anchored on an axis, a child adds nothing to the extent on that axis.
    {
        let mut t = T::new();
        let item = t.item();
        let (plain, pinned) = (t.fixed_rect(40.0, 40.0), t.fixed_rect(100.0, 10.0));
        t.n(pinned).y = 60.0;
        t.anchors(pinned).right = line(item, AnchorLine::Right);
        t.add(item, &[plain, pinned]);
        t.n(item).w_mode = SizeMode::Content;
        check_size(t.measure(item, unbounded()), 40.0, 70.0, "extent leaves out the anchored axis");
    }

    // Two anchors: the child is measured against the width they give, so what fills
    // inside it fills that.
    {
        let mut t = T::new();
        let (parent, holder) = (t.item(), t.item());
        let inner = t.rect();
        let a = t.anchors(holder);
        a.left = line(parent, AnchorLine::Left);
        a.right = line(parent, AnchorLine::Right);
        a.margins = 10.0;
        (t.n(holder).h_mode, t.n(holder).h_off) = (SizeMode::Affine, 30.0);
        (t.n(inner).h_mode, t.n(inner).h_off) = (SizeMode::Affine, 5.0);
        t.add(holder, &[inner]);
        t.add(parent, &[holder]);
        t.lay_out(parent, 0.0, 0.0, 300.0, 100.0);
        t.check_rect(holder, 10.0, 0.0, 280.0, 30.0, "a holder between two anchors");
        t.check_rect(inner, 10.0, 0.0, 280.0, 5.0, "and its filling child is as wide");
    }
});

//-----------------------------------------------------------------------------
// Stage 3: Row, Column, Flow and Grid, with sizes and positions worked out by hand.
//-----------------------------------------------------------------------------

rdil_test!(Layout, stage3, {
    // Row: one after another at their own sizes, after padding, with spacing.
    {
        let mut t = T::new();
        let row = t.tree.create(Kind::Row(Positioner::default()));
        let (a, b) = (t.fixed_rect(30.0, 20.0), t.fixed_rect(40.0, 50.0));
        let p = t.pos(row);
        (p.spacing, p.padding, p.left_padding) = (5.0, 10.0, 20.0);
        t.add(row, &[a, b]);
        check_size(t.measure(row, unbounded()), 105.0, 70.0, "a Row is as big as what it holds");
        t.lay_out(row, 0.0, 0.0, 105.0, 70.0);
        t.check_rect(a, 20.0, 10.0, 30.0, 20.0, "first child after the left padding, at the top");
        t.check_rect(b, 55.0, 10.0, 40.0, 50.0, "second after the spacing");
    }

    // Across the line: by alignment, and never stretched.
    {
        let mut t = T::new();
        let row = t.tree.create(Kind::Row(Positioner::default()));
        let (a, b, d) = (t.fixed_rect(10.0, 40.0), t.fixed_rect(10.0, 10.0), t.fixed_rect(10.0, 10.0));
        t.n(b).align = Align::Center;
        t.n(d).align = Align::End;
        t.add(row, &[a, b, d]);
        t.lay_out(row, 0.0, 0.0, 100.0, 40.0);
        t.check_rect(a, 0.0, 0.0, 10.0, 40.0, "stretch is the start, at its own height");
        t.check_rect(b, 10.0, 15.0, 10.0, 10.0, "centred across the row");
        t.check_rect(d, 20.0, 30.0, 10.0, 10.0, "at the end of the row");
    }

    // Right to left: from the right edge back.
    {
        let mut t = T::new();
        let row = t.tree.create(Kind::Row(Positioner::default()));
        let (a, b) = (t.fixed_rect(10.0, 10.0), t.fixed_rect(20.0, 10.0));
        (t.pos(row).spacing, t.pos(row).right_to_left) = (4.0, true);
        t.add(row, &[a, b]);
        t.lay_out(row, 0.0, 0.0, 100.0, 10.0);
        t.check_rect(a, 90.0, 0.0, 10.0, 10.0, "the first child at the right edge");
        t.check_rect(b, 66.0, 0.0, 20.0, 10.0, "the second to its left");
    }

    // Column, with an alignment across it.
    {
        let mut t = T::new();
        let col = t.tree.create(Kind::Column(Positioner::default()));
        let (a, b) = (t.fixed_rect(40.0, 10.0), t.fixed_rect(20.0, 20.0));
        t.pos(col).spacing = 3.0;
        t.n(b).align = Align::End;
        t.add(col, &[a, b]);
        check_size(t.measure(col, unbounded()), 40.0, 33.0, "a Column's size");
        t.lay_out(col, 0.0, 0.0, 40.0, 33.0);
        t.check_rect(a, 0.0, 0.0, 40.0, 10.0, "top child");
        t.check_rect(b, 20.0, 13.0, 20.0, 20.0, "second at the right, after the spacing");
    }

    // A percentage across a Row is of the Row's height; along it, of nothing.
    {
        let mut t = T::new();
        let row = t.tree.create(Kind::Row(Positioner::default()));
        let a = t.rect();
        let n = t.n(a);
        (n.w_mode, n.w_off, n.h_mode, n.h_frac) = (SizeMode::Affine, 12.0, SizeMode::Affine, 0.5);
        (t.n(row).h_mode, t.n(row).h_off) = (SizeMode::Affine, 50.0);
        t.add(row, &[a]);
        t.lay_out(row, 0.0, 0.0, 100.0, 50.0);
        t.check_rect(a, 0.0, 0.0, 12.0, 25.0, "50% of the Row's height");
    }

    // Flow: lines that wrap at its width.
    {
        let mut t = T::new();
        let flow = t.tree.create(Kind::Flow(Flow::default()));
        t.pos(flow).spacing = 10.0;
        let k: Vec<ItemId> = (0..5).map(|i| t.fixed_rect(40.0, if i == 1 { 30.0 } else { 20.0 })).collect();
        t.add(flow, &k);
        check_size(t.measure(flow, boxed(100.0, UNBOUNDED)), 100.0, 90.0, "two lines of two and one");
        t.lay_out(flow, 0.0, 0.0, 100.0, 90.0);
        t.check_rect(k[0], 0.0, 0.0, 40.0, 20.0, "first line, first");
        t.check_rect(k[1], 50.0, 0.0, 40.0, 30.0, "first line, second");
        t.check_rect(k[2], 0.0, 40.0, 40.0, 20.0, "second line starts below the tallest");
        t.check_rect(k[3], 50.0, 40.0, 40.0, 20.0, "second line, second");
        t.check_rect(k[4], 0.0, 70.0, 40.0, 20.0, "third line");

        t.pos(flow).right_to_left = true;
        t.lay_out(flow, 0.0, 0.0, 100.0, 90.0);
        t.check_rect(k[0], 60.0, 0.0, 40.0, 20.0, "right to left, from the right edge");
        t.check_rect(k[1], 10.0, 0.0, 40.0, 30.0, "and leftwards");
    }

    // Flow top to bottom wraps at its height.
    {
        let mut t = T::new();
        let flow = t.tree.create(Kind::Flow(Flow { top_to_bottom: true, ..Flow::default() }));
        t.pos(flow).spacing = 5.0;
        let n = t.n(flow);
        (n.w_mode, n.h_mode, n.h_off) = (SizeMode::Content, SizeMode::Affine, 90.0);
        let k: Vec<ItemId> = (0..3).map(|_| t.fixed_rect(20.0, 40.0)).collect();
        t.add(flow, &k);
        check_size(t.measure(flow, unbounded()), 45.0, 90.0, "two columns");
        t.lay_out(flow, 0.0, 0.0, 45.0, 90.0);
        t.check_rect(k[1], 0.0, 45.0, 20.0, 40.0, "down the first column");
        t.check_rect(k[2], 25.0, 0.0, 20.0, 40.0, "the next column");
    }

    // Grid: four columns unless told, each track as big as its largest.
    {
        let mut t = T::new();
        let grid = t.tree.create(Kind::Grid(Grid::default()));
        t.pos(grid).spacing = 2.0;
        let sizes = [(10.0, 10.0), (20.0, 5.0), (10.0, 30.0), (15.0, 15.0), (12.0, 12.0)];
        let k: Vec<ItemId> = sizes.iter().map(|&(w, h)| t.fixed_rect(w, h)).collect();
        t.add(grid, &k);
        check_size(t.measure(grid, unbounded()), 63.0, 44.0, "four columns, two rows");
        t.lay_out(grid, 0.0, 0.0, 63.0, 44.0);
        t.check_rect(k[1], 14.0, 0.0, 20.0, 5.0, "second column after the widest of the first");
        t.check_rect(k[3], 48.0, 0.0, 15.0, 15.0, "fourth column");
        t.check_rect(k[4], 0.0, 32.0, 12.0, 12.0, "wrapped under the tallest of the first row");
    }

    // Columns given, and the item alignments inside a cell.
    {
        let mut t = T::new();
        let grid = t.tree.create(Kind::Grid(Grid::default()));
        let g = t.grid(grid);
        (g.columns, g.h_item_align, g.v_item_align) = (2, Align::Center, Align::End);
        let (a, b, d) = (t.fixed_rect(10.0, 10.0), t.fixed_rect(30.0, 20.0), t.fixed_rect(20.0, 5.0));
        t.add(grid, &[a, b, d]);
        t.lay_out(grid, 0.0, 0.0, 50.0, 25.0);
        t.check_rect(a, 5.0, 10.0, 10.0, 10.0, "centred in a 20 wide cell, at the bottom of a 20 tall row");
        t.check_rect(b, 20.0, 0.0, 30.0, 20.0, "fills its own cell");
        t.check_rect(d, 0.0, 20.0, 20.0, 5.0, "second row");

        t.pos(grid).right_to_left = true;
        t.lay_out(grid, 0.0, 0.0, 50.0, 25.0);
        t.check_rect(a, 35.0, 10.0, 10.0, 10.0, "right to left, the first column is at the right");
        t.check_rect(b, 0.0, 0.0, 30.0, 20.0, "and the second at the left");
    }

    // Top to bottom, with rows given.
    {
        let mut t = T::new();
        let grid = t.tree.create(Kind::Grid(Grid::default()));
        (t.grid(grid).rows, t.grid(grid).top_to_bottom) = (2, true);
        t.pos(grid).spacing = 1.0;
        let (a, b, d) = (t.fixed_rect(10.0, 10.0), t.fixed_rect(10.0, 10.0), t.fixed_rect(10.0, 10.0));
        t.add(grid, &[a, b, d]);
        t.lay_out(grid, 0.0, 0.0, 21.0, 21.0);
        t.check_rect(b, 0.0, 11.0, 10.0, 10.0, "down the first column");
        t.check_rect(d, 11.0, 0.0, 10.0, 10.0, "then the second");
    }
});

//-----------------------------------------------------------------------------
// Stage 4: Layout.* in the box layouts and GridLayout, DIL's own sharing left as it was,
// and StackLayout.
//-----------------------------------------------------------------------------

rdil_test!(Layout, stage4, {
    // No Layout.*: room shared by stretch exactly as before, and a stretching child held
    // at its maximum leaves the rest unused, as DIL always did.
    {
        let mut t = T::new();
        let row = t.hlayout();
        let (a, b) = (t.fixed_rect(20.0, 10.0), t.fixed_rect(20.0, 10.0));
        (t.n(a).stretch, t.n(a).max_w) = (1.0, 50.0);
        t.n(b).stretch = 1.0;
        t.add(row, &[a, b]);
        t.lay_out(row, 0.0, 0.0, 200.0, 10.0);
        t.check_rect(a, 0.0, 0.0, 50.0, 10.0, "stretch capped by maxWidth, as before");
        t.check_rect(b, 50.0, 0.0, 100.0, 10.0, "the other keeps its share, as before");
    }

    // Layout.fillWidth, preferredWidth, maximumWidth and margins, shared: 400
    // wide, 8 apart; a fixed 60, a filler preferring 40, a filler capped at 80, and a
    // fixed 50 with margins of 4. The capped one stops at 80 and the rest of its share
    // goes to the other filler.
    {
        let mut t = T::new();
        let row = t.hlayout();
        let (fix, grows, capped, marg) = (t.rect(), t.rect(), t.rect(), t.rect());
        t.boxl(row).spacing = 8.0;
        (t.n(row).h_mode, t.n(row).h_off) = (SizeMode::Affine, 32.0);
        t.layout(fix).pref_w = 60.0;
        (t.layout(grows).fill_w, t.layout(grows).pref_w) = (1, 40.0);
        t.layout(capped).fill_w = 1;
        t.n(capped).max_w = 80.0;
        (t.layout(marg).pref_w, t.layout(marg).margins) = (50.0, 4.0);
        t.add(row, &[fix, grows, capped, marg]);
        t.lay_out(row, 0.0, 0.0, 400.0, 32.0);
        t.check_rect(fix, 0.0, 0.0, 60.0, 32.0, "fixed at its preferred width");
        t.check_rect(grows, 68.0, 0.0, 178.0, 32.0, "the filler takes what the capped one could not");
        t.check_rect(capped, 254.0, 0.0, 80.0, 32.0, "a filler stops at its maximum");
        t.check_rect(marg, 346.0, 4.0, 50.0, 24.0, "inside its margins, on both axes");
    }

    // fillWidth false keeps the preferred width whatever stretch says.
    {
        let mut t = T::new();
        let row = t.hlayout();
        let (a, b) = (t.rect(), t.rect());
        (t.layout(a).pref_w, t.layout(a).fill_w) = (30.0, 0);
        t.n(a).stretch = 1.0;
        t.layout(b).fill_w = 1;
        t.add(row, &[a, b]);
        t.lay_out(row, 0.0, 0.0, 200.0, 10.0);
        t.check_rect(a, 0.0, 0.0, 30.0, 10.0, "fill false beats stretch");
        t.check_rect(b, 30.0, 0.0, 170.0, 10.0, "the filler takes the rest");
    }

    // Too little room: fillers give some back, in proportion to how far each is above its
    // minimum; a child with no Layout.* keeps its size.
    {
        let mut t = T::new();
        let row = t.hlayout();
        let (a, b) = (t.rect(), t.rect());
        let d = t.fixed_rect(20.0, 10.0);
        (t.layout(a).pref_w, t.layout(a).fill_w) = (80.0, 1);
        t.n(a).min_w = 40.0;
        (t.layout(b).pref_w, t.layout(b).fill_w) = (60.0, 1);
        t.add(row, &[a, b, d]);
        t.lay_out(row, 0.0, 0.0, 100.0, 10.0);
        t.check_rect(a, 0.0, 0.0, 56.0, 10.0, "shrunk 60% of the way to its minimum of 40");
        t.check_rect(b, 56.0, 0.0, 24.0, 10.0, "shrunk 60% of the way to 0");
        t.check_rect(d, 80.0, 0.0, 20.0, 10.0, "no Layout.*, no shrinking");
    }

    // Across: fillHeight false keeps the preferred height, placed by alignment.
    {
        let mut t = T::new();
        let row = t.hlayout();
        let a = t.fixed_rect(10.0, 30.0);
        (t.layout(a).fill_h, t.layout(a).pref_h) = (0, 10.0);
        t.n(a).align = Align::Center;
        t.add(row, &[a]);
        t.lay_out(row, 0.0, 0.0, 100.0, 40.0);
        t.check_rect(a, 0.0, 15.0, 10.0, 10.0, "preferred height, centred across the row");
    }

    // Margins along a column count as room taken.
    {
        let mut t = T::new();
        let col = t.vlayout();
        let (a, b) = (t.fixed_rect(10.0, 10.0), t.fixed_rect(10.0, 10.0));
        t.boxl(col).spacing = 2.0;
        (t.layout(a).top_margin, t.layout(a).bottom_margin) = (3.0, 5.0);
        t.add(col, &[a, b]);
        t.n(col).w_mode = SizeMode::Content;
        check_size(t.measure(col, unbounded()), 10.0, 30.0, "a column's height counts the margins");
        t.lay_out(col, 0.0, 0.0, 10.0, 30.0);
        t.check_rect(a, 0.0, 3.0, 10.0, 10.0, "after its top margin");
        t.check_rect(b, 0.0, 20.0, 10.0, 10.0, "after the bottom margin and the spacing");
    }

    // GridLayout: a child given its cell, and the flow going on from it, as usual
    // GridLayout places them (a 0 0, b in row 1 column 1, d at row 2 column 0); fill false
    // and a vertical alignment inside the cell.
    {
        let mut t = T::new();
        let grid = t.tree.create(Kind::GridLayout(GridLayout::default()));
        t.grid_layout(grid).columns = 2;
        let (a, b, d) = (t.fixed_rect(30.0, 20.0), t.fixed_rect(20.0, 10.0), t.fixed_rect(25.0, 15.0));
        let lb = t.layout(b);
        (lb.row, lb.column, lb.fill_w, lb.fill_h, lb.v_align) = (1, 1, 0, 0, Align::End);
        t.add(grid, &[a, b, d]);
        t.lay_out(grid, 0.0, 0.0, 50.0, 45.0);
        t.check_rect(a, 0.0, 0.0, 30.0, 20.0, "first child flows into the first cell");
        t.check_rect(b, 30.0, 20.0, 20.0, 10.0, "the second is in the cell it asked for, at its own width");
        t.check_rect(d, 0.0, 30.0, 30.0, 15.0, "the third flows on from the second's cell, to the next row");
    }

    // A vertical alignment flag, with fillHeight not written: the child keeps its own
    // height and is centred in a taller row, as a label is.
    {
        let mut t = T::new();
        let grid = t.tree.create(Kind::GridLayout(GridLayout::default()));
        t.grid_layout(grid).columns = 2;
        let (label, field) = (t.fixed_rect(30.0, 10.0), t.fixed_rect(50.0, 30.0));
        t.layout(label).v_align = Align::Center;
        t.add(grid, &[label, field]);
        t.lay_out(grid, 0.0, 0.0, 80.0, 30.0);
        t.check_rect(label, 0.0, 10.0, 30.0, 10.0, "centred on a row the field makes taller");
        t.check_rect(field, 30.0, 0.0, 50.0, 30.0, "the field fills its cell");
    }

    // StackLayout: as big as its largest child, only the current page laid out -- another
    // when it is shown.
    {
        let mut t = T::new();
        let st = t.tree.create(Kind::StackLayout(StackLayout { clip: false, ..StackLayout::default() }));
        let (p0, p1) = (t.mark(1, 30.0, 10.0), t.mark(2, 20.0, 40.0));
        t.add(st, &[p0, p1]);
        t.n(st).w_mode = SizeMode::Content;
        t.tree.set_stack_index(st, 1);
        check_size(t.measure(st, unbounded()), 30.0, 40.0, "as big as the largest child");
        t.lay_out(st, 0.0, 0.0, 30.0, 40.0);
        t.check_rect(p1, 0.0, 0.0, 30.0, 40.0, "the current page gets the whole rect");
        t.check_rect(p0, 0.0, 0.0, 0.0, 0.0, "a hidden page is not laid out");
        t.tree.set_stack_index(st, 0);
        t.lay_out(st, 0.0, 0.0, 30.0, 40.0);
        t.check_rect(p0, 0.0, 0.0, 30.0, 40.0, "shown, it is");
        t.tree.set_stack_index(st, 1);
        expect!(t.tree.shows(st, p1) && !t.tree.shows(st, p0));
        expect!(t.tree.effective_visible(p1) && !t.tree.effective_visible(p0));
        compare!(t.tree.stack_count(st), 2);

        expect2!(t.painted(st) == [2], "only the current page paints");
        // (only the current page takes a tap -- with hit-testing)

        t.tree.set_stack_index(st, 5);
        expect2!(t.painted(st).is_empty(), "an index past the pages shows nothing");
    }
});

//-----------------------------------------------------------------------------
// Stage 5: mirroring and right-to-left layout. lay_out() hands the root nothing to
// inherit, as the generated layout() does.
//-----------------------------------------------------------------------------

rdil_test!(Layout, stage5, {
    // An anchor on a mirrored item swaps sides, margin and all; one whose parent mirrors
    // without handing it down stays as written; x is never mirrored.
    {
        let mut t = T::new();
        let parent = t.item();
        let (pinned, placed) = (t.fixed_rect(20.0, 10.0), t.fixed_rect(10.0, 10.0));
        t.n(placed).x = 5.0;
        t.anchors(pinned).left = line(parent, AnchorLine::Left);
        t.anchors(pinned).left_margin = 10.0;
        t.add(parent, &[pinned, placed]);

        t.n(parent).mirror = 1;
        t.lay_out(parent, 0.0, 0.0, 100.0, 50.0);
        t.check_rect(pinned, 10.0, 0.0, 20.0, 10.0, "mirrored without childrenInherit: the child is not");

        t.n(parent).mirror_children = true;
        t.lay_out(parent, 0.0, 0.0, 100.0, 50.0);
        t.check_rect(pinned, 70.0, 0.0, 20.0, 10.0, "inherited: left 10 becomes right 10");
        t.check_rect(placed, 5.0, 0.0, 10.0, 10.0, "x stays where it was written");
    }

    // A centre offset changes sign, and a line on a sibling swaps too.
    {
        let mut t = T::new();
        let parent = t.item();
        let (centred, leader, follower) = (t.fixed_rect(20.0, 10.0), t.fixed_rect(20.0, 10.0), t.fixed_rect(10.0, 10.0));
        t.n(leader).x = 60.0;
        t.anchors(centred).hcenter = line(parent, AnchorLine::HCenter);
        t.anchors(centred).hcenter_offset = 10.0;
        t.anchors(follower).left = line(leader, AnchorLine::Right);
        t.anchors(follower).left_margin = 5.0;
        t.add(parent, &[centred, leader, follower]);

        t.lay_out(parent, 0.0, 0.0, 100.0, 50.0);
        t.check_rect(centred, 50.0, 0.0, 20.0, 10.0, "centre plus 10, unmirrored");
        t.check_rect(follower, 85.0, 0.0, 10.0, 10.0, "5 right of the leader, unmirrored");

        (t.n(parent).mirror, t.n(parent).mirror_children) = (1, true);
        t.lay_out(parent, 0.0, 0.0, 100.0, 50.0);
        t.check_rect(centred, 30.0, 0.0, 20.0, 10.0, "mirrored: centre minus 10");
        t.check_rect(follower, 45.0, 0.0, 10.0, 10.0, "mirrored: 5 left of the leader");
    }

    // A mirrored row runs from its right edge; layoutDirection right to left and mirrored
    // cancel out.
    {
        let mut t = T::new();
        let row = t.hlayout();
        let (a, b) = (t.fixed_rect(20.0, 10.0), t.fixed_rect(30.0, 10.0));
        t.add(row, &[a, b]);
        t.n(row).mirror = 1;
        t.lay_out(row, 0.0, 0.0, 100.0, 10.0);
        t.check_rect(a, 80.0, 0.0, 20.0, 10.0, "mirrored row: first at the right");
        t.check_rect(b, 50.0, 0.0, 30.0, 10.0, "second to its left");

        t.boxl(row).right_to_left = true;
        t.lay_out(row, 0.0, 0.0, 100.0, 10.0);
        t.check_rect(a, 0.0, 0.0, 20.0, 10.0, "right to left, mirrored: left to right again");
    }

    // A mirrored column turns its children's alignment across it over.
    {
        let mut t = T::new();
        let col = t.vlayout();
        let a = t.fixed_rect(20.0, 10.0);
        t.n(a).align = Align::Start;
        t.add(col, &[a]);
        t.n(col).mirror = 1;
        t.lay_out(col, 0.0, 0.0, 100.0, 10.0);
        t.check_rect(a, 80.0, 0.0, 20.0, 10.0, "start is at the right");
    }

    // GridLayout right to left: the first column is the rightmost.
    {
        let mut t = T::new();
        let grid = t.tree.create(Kind::GridLayout(GridLayout::default()));
        (t.grid_layout(grid).columns, t.grid_layout(grid).right_to_left) = (2, true);
        let (a, b) = (t.fixed_rect(30.0, 10.0), t.fixed_rect(40.0, 10.0));
        t.add(grid, &[a, b]);
        t.lay_out(grid, 0.0, 0.0, 70.0, 10.0);
        t.check_rect(a, 40.0, 0.0, 30.0, 10.0, "first column at the right");
        t.check_rect(b, 0.0, 0.0, 40.0, 10.0, "second at the left");
    }

    // Positioners: a mirrored Row, a mirrored Column, a mirrored Grid.
    {
        let mut t = T::new();
        let row = t.tree.create(Kind::Row(Positioner::default()));
        let (a, b) = (t.fixed_rect(10.0, 10.0), t.fixed_rect(20.0, 10.0));
        t.add(row, &[a, b]);
        t.n(row).mirror = 1;
        t.lay_out(row, 0.0, 0.0, 30.0, 10.0);
        t.check_rect(a, 20.0, 0.0, 10.0, 10.0, "mirrored Row: first at the right");

        let col = t.tree.create(Kind::Column(Positioner::default()));
        let d = t.fixed_rect(10.0, 10.0);
        t.add(col, &[d]);
        t.n(col).mirror = 1;
        t.lay_out(col, 0.0, 0.0, 40.0, 10.0);
        // A Column ignores mirroring: the child stays at the left.
        t.check_rect(d, 0.0, 0.0, 10.0, 10.0, "mirrored Column: as written, as usual");

        let grid = t.tree.create(Kind::Grid(Grid::default()));
        t.grid(grid).columns = 2;
        let (g0, g1) = (t.fixed_rect(10.0, 10.0), t.fixed_rect(20.0, 10.0));
        t.add(grid, &[g0, g1]);
        t.n(grid).mirror = 1;
        t.lay_out(grid, 0.0, 0.0, 30.0, 10.0);
        t.check_rect(g0, 20.0, 0.0, 10.0, 10.0, "mirrored Grid: first column at the right");
        t.check_rect(g1, 0.0, 0.0, 20.0, 10.0, "and the second at the left");
    }

    // Inheritance: an item that turns mirroring off is not mirrored itself, but
    // still hands down what was handed to it.
    {
        let mut t = T::new();
        let top = t.vlayout();
        let (mid, inner) = (t.hlayout(), t.hlayout());
        let (e, c1, d1) = (t.fixed_rect(20.0, 10.0), t.fixed_rect(20.0, 10.0), t.fixed_rect(30.0, 10.0));
        (t.n(top).mirror, t.n(top).mirror_children) = (1, true);
        let m = t.n(mid);
        (m.mirror, m.h_mode, m.h_off) = (0, SizeMode::Affine, 10.0);
        t.fixed(inner, 60.0, 10.0);
        t.add(inner, &[c1, d1]);
        t.add(mid, &[inner, e]);
        t.add(top, &[mid]);
        t.lay_out(top, 0.0, 0.0, 100.0, 10.0);
        t.check_rect(inner, 0.0, 0.0, 60.0, 10.0, "the unmirrored row places left to right");
        t.check_rect(e, 60.0, 0.0, 20.0, 10.0, "its second child after the first");
        t.check_rect(c1, 40.0, 0.0, 20.0, 10.0, "the row inside it still inherits the mirroring");
        t.check_rect(d1, 10.0, 0.0, 30.0, 10.0, "and runs from its right edge");
    }
});

rdil_test_main!();
