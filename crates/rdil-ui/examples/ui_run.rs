//! rdil's side of the layout parity check (tools/ui-parity/run.ps1): the same scripts
//! through rdil-ui's tree, the same line a script as ui_run.cpp prints with DIL's items.

use rdil_ui::flick::{Bounds, Direction, Flickable};
use rdil_ui::scrollbar::{BarPolicy, ScrollBar};
use rdil_ui::drop::DropArea;
use rdil_ui::Tree;
use rdil_ui::{Align, AnchorLine, AnchorMotion, AnchorRef, AnchorTarget, Anchors, Axis, BoxLayout, Constraints, Container, Ctx, Color, Flow, GradientDef, GradientStopDef, Grid, GridLayout, ItemId, Kind, LayoutAttached, Panel, Capitalization, Markup, Positioner, Rect, SizeMode, StackLayout, Text, TextStyle, TransformOrigin, TransformStep};
use rdil_render::font::{self, Elide, Wrap};
use rdil_ui::pictures;
use rdil_ui::{Animated, Border, Cx, FillMode, DragHandler, Fire, Handler, HandlerId, HoverHandler, Image, ImageStatus, InputEvent, InputKind, MouseArea, PinchHandler, PointerDevice, Shortcut, TapHandler, TapPolicy, TileMode, WheelHandler, route_input};
use rdil_render::draw::{ClipRect, DrawList};
use std::io::{BufRead, Write};

/// What the animations of a script write to and read from, and what they said.
struct AniState {
    fired: Vec<i32>,
    fired_args: Vec<f32>,
    slots: [[f32; 4]; 8],
    aims: [[f32; 4]; 8],
    says: Vec<(rdil_ui::animation::AnimId, u32)>,
    trees: Vec<(rdil_ui::anim::AnimTree, usize)>,
}

/// An animation telling its component something: owner 7 its own signals, 8 to 10 a slot
/// written, read, asked where it is going, 11 to 15 a Behavior's property the same ways
/// (14 a transition's write, 15 a PropertyAction's jump).
fn ani_dispatch(cx: &mut Cx, f: Fire, args: &mut rdil_ui::Args, st: &mut AniState) {
    let slot = (f.index & 7) as usize;
    match (f.owner, args) {
        (7, _) => {
            st.fired.push(600000 + f.index as i32);
            let (id, say) = st.says[(f.index / 4) as usize];
            if f.index % 4 == 0 && say & 1 != 0 {
                cx.tree.anim_stop(id);
            }
        }
        (8, rdil_ui::Args::Values { v, .. }) => {
            // (only as many floats as the slot is: see the C++ runner)
            let w = [1, 1, 1, 2, 4, 4, 1, 2][slot];
            st.fired.push(700000 + f.index as i32);
            st.fired_args.extend(&v[..w]);
            st.slots[slot][..w].copy_from_slice(&v[..w]);
        }
        (9, rdil_ui::Args::Values { v, ok }) => (*v, *ok) = (st.slots[slot], true),
        (10, rdil_ui::Args::Values { v, ok }) => (*v, *ok) = (st.aims[slot], true),
        (15, _) => {
            if let Some(t) = st.trees.get_mut(f.index as usize) {
                t.0.held_jump();
            }
        }
        (o, rdil_ui::Args::Values { v, ok }) => {
            let Some(t) = st.trees.get_mut(f.index as usize) else { return };
            match o {
                11 => t.0.write(v),
                12 => (*v, *ok) = (t.0.read(), true),
                13 => (*v, *ok) = (t.0.target(), true),
                14 => t.0.held_write(v),
                _ => {}
            }
        }
        _ => {}
    }
}

fn csv(s: &str) -> Vec<String> {
    if s == "-" { Vec::new() } else { s.split(',').map(str::to_string).collect() }
}

/// A DropArea's callback (owner 4: 300000 + 16 * area + which) or a drag's end (owner 5:
/// 400000 + drag, its action), written down; what the area's handler says, said.
fn drop_fire(cx: &mut Cx, f: Fire, args: &rdil_ui::Args, drops: &[(ItemId, u32)], fired: &mut Vec<i32>, fired_args: &mut Vec<f32>) -> bool {
    match f.owner {
        4 => {
            fired.push(300000 + f.index as i32);
            match args {
                rdil_ui::Args::Drag { x, y } => {
                    fired_args.extend([*x, *y]);
                    let (it, say) = drops[(f.index / 16) as usize];
                    if let Some(a) = cx.tree.drop_area_mut(it) {
                        match (say >> ((f.index % 16) * 2)) & 3 {
                            1 => a.drop_accepted = false,
                            2 => a.accept_action(1),
                            3 => a.accept_proposed(),
                            _ => {}
                        }
                    }
                }
                rdil_ui::Args::Files(v) => fired.push(v.len() as i32),
                rdil_ui::Args::Text(t) => fired.push(t.len() as i32),
                _ => {}
            }
            true
        }
        6 => {
            fired.push(500000 + f.index as i32);
            if let rdil_ui::Args::Touch(pts) = args {
                fired.push(pts.len() as i32);
                for t in pts {
                    fired.push(t.point_id * 2 + t.pressed as i32);
                    fired_args.extend([t.x, t.y, t.start_x, t.start_y, t.previous_x, t.previous_y]);
                }
            }
            true
        }
        5 => {
            fired.push(400000 + f.index as i32);
            if let rdil_ui::Args::Action(a) = args {
                fired.push(*a);
            }
            true
        }
        _ => false,
    }
}

struct Hash {
    h: u64,
    n: u64,
}

impl Hash {
    fn bytes(&mut self, b: &[u8]) {
        for &c in b {
            self.h ^= c as u64;
            self.h = self.h.wrapping_mul(1099511628211);
        }
        self.n += b.len() as u64;
    }
    fn u32(&mut self, v: u32) {
        self.bytes(&v.to_le_bytes());
    }
    fn i(&mut self, v: i32) {
        self.u32(v as u32);
    }
    fn f(&mut self, v: f32) {
        self.u32(if v.is_nan() { 0x7FC0_0000 } else { v.to_bits() });
    }
}

struct Args<'a> {
    it: std::str::SplitWhitespace<'a>,
}

impl Args<'_> {
    fn n(&mut self) -> i64 {
        self.it.next().and_then(|s| s.parse().ok()).unwrap_or(0)
    }
    fn f(&mut self) -> f32 {
        self.it.next().and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0) as f32
    }
    fn s(&mut self) -> &str {
        self.it.next().unwrap_or("")
    }
}

static FRAMES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

struct Run {
    cx: Cx,
    /// (the kind, the handler, a drag's target)
    handlers: Vec<(char, HandlerId, Option<ItemId>)>,
    flicks: Vec<ItemId>,
    bars: Vec<ItemId>,
    /// DropAreas and what their handlers say; the items with a Drag, in order; what the
    /// last tick fired
    drops: Vec<(ItemId, u32)>,
    drags: Vec<ItemId>,
    anims: Vec<(rdil_ui::anim::Anim, usize)>,
    atime: f64,
    /// animation elements: (the animation, its properties, what it says, in a group)
    anis: Vec<(rdil_ui::animation::AnimId, Vec<rdil_ui::animation::AnimProp>, u32, bool)>,
    slots: [[f32; 4]; 8],
    slot_aims: [[f32; 4]; 8],
    /// properties a Behavior moves, each with how many floats it is
    trees: Vec<(rdil_ui::anim::AnimTree, usize)>,
    touches: Vec<ItemId>,
    tfired: Vec<i32>,
    tfired_args: Vec<f32>,
    pull_mode: i32,
    /// Keys: (the item, which handlers turn `accepted` round, the next Keys.on<Key>Pressed)
    keysets: Vec<(ItemId, u32, u32)>,
    shortcuts: Vec<ItemId>,
    /// a MouseArea's: (its number among the handlers, the item, the handlers that refuse)
    areas: Vec<(usize, ItemId, u32)>,
    items: Vec<ItemId>,
    stamps: Vec<u32>,
    dl: DrawList,
    r: Hash,
    trace: bool,
}

fn line_of(n: i64) -> AnchorLine {
    match n {
        1 => AnchorLine::Left,
        2 => AnchorLine::Right,
        3 => AnchorLine::HCenter,
        4 => AnchorLine::Top,
        5 => AnchorLine::Bottom,
        6 => AnchorLine::VCenter,
        7 => AnchorLine::Baseline,
        _ => AnchorLine::None,
    }
}

/// Bytes written as hex, so a script line stays one of words.
fn unhex(h: &str) -> Vec<u8> {
    h.as_bytes().chunks(2).filter(|p| p.len() == 2).map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap_or("0"), 16).unwrap_or(0)).collect()
}

/// What `image://probe/<w>x<h>x<seed>` is: a pattern worked out from its id, the same in
/// the C++ runner.
fn probe_fill(w: i32, h: i32, seed: u32) -> Vec<u8> {
    let mut rgba = vec![0u8; w as usize * h as usize * 4];
    for y in 0..h {
        for x in 0..w {
            let p = &mut rgba[(y as usize * w as usize + x as usize) * 4..][..4];
            p[0] = (x as u32).wrapping_mul(7).wrapping_add(seed) as u8;
            p[1] = (y as u32).wrapping_mul(5).wrapping_add(seed.wrapping_mul(3)) as u8;
            p[2] = ((x ^ y) as u32).wrapping_add(seed) as u8;
            p[3] = if seed & 1 != 0 { 255 } else { (128 + ((x + y) & 127)) as u8 };
        }
    }
    rgba
}

fn probe_pixels(id: &str) -> Option<(Vec<u8>, i32, i32)> {
    let mut it = id.split('x');
    let (w, h, seed): (i32, i32, u32) = (it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next()?.parse().ok()?);
    if it.next().is_some() || w <= 0 || h <= 0 || w > 512 || h > 512 {
        return None;
    }
    Some((probe_fill(w, h, seed), w, h))
}

/// ...and `image://sized/<seed>`: made at the size asked for (16 where none is).
fn probe_sized(id: &str, want_w: i32, want_h: i32) -> Option<(Vec<u8>, i32, i32)> {
    let seed: u32 = id.parse().ok().filter(|&s| s != 0)?;
    let w = if want_w > 0 { want_w.min(256) } else { 16 };
    let h = if want_h > 0 { want_h.min(256) } else { 16 };
    Some((probe_fill(w, h, seed), w, h))
}

fn align_of(v: f32) -> Align {
    match v as i32 {
        0 => Align::Start,
        1 => Align::Center,
        2 => Align::End,
        4 => Align::Implicit,
        5 => Align::Justify,
        _ => Align::Stretch,
    }
}

fn positioner_prop(p: &mut Positioner, name: &str, v: f32) -> bool {
    match name {
        "spacing" => p.spacing = v,
        "padding" => p.padding = v,
        "left_padding" => p.left_padding = v,
        "right_padding" => p.right_padding = v,
        "top_padding" => p.top_padding = v,
        "bottom_padding" => p.bottom_padding = v,
        "rtl" => p.right_to_left = v != 0.0,
        "clip" => p.clip = v != 0.0,
        _ => return false,
    }
    true
}

impl Run {
    /// A property of the container itself, by name.
    fn prop(&mut self, it: ItemId, name: &str, v: f32) {
        let on = v != 0.0;
        if name == "current" {
            self.cx.tree.set_stack_index(it, v as i32);
            return;
        }
        let Some(n) = self.cx.tree.get_mut(it) else { return };
        match &mut n.kind {
            Kind::VerticalLayout(b) | Kind::HorizontalLayout(b) => match name {
                "spacing" => b.spacing = v,
                "padding" => b.padding = v,
                "left_padding" => b.left_padding = v,
                "right_padding" => b.right_padding = v,
                "top_padding" => b.top_padding = v,
                "bottom_padding" => b.bottom_padding = v,
                "rtl" => b.right_to_left = on,
                "clip" => b.clip = on,
                "page_len" => b.page_len = v,
                _ => {}
            },
            Kind::GridLayout(g) => match name {
                "spacing" => g.spacing = v,
                "padding" => g.padding = v,
                "row_spacing" => g.row_spacing = v,
                "columns" => g.columns = v as i32,
                "rtl" => g.right_to_left = on,
                "uniform" => g.uniform = on,
                "clip" => g.clip = on,
                _ => {}
            },
            Kind::Row(p) | Kind::Column(p) => {
                positioner_prop(p, name, v);
            }
            Kind::Flow(f) => {
                if !positioner_prop(&mut f.pos, name, v) && name == "ttb" {
                    f.top_to_bottom = on;
                }
            }
            Kind::Grid(g) => {
                if !positioner_prop(&mut g.pos, name, v) {
                    match name {
                        "ttb" => g.top_to_bottom = on,
                        "columns" => g.columns = v as i32,
                        "rows" => g.rows = v as i32,
                        "row_spacing" => g.row_spacing = v,
                        "column_spacing" => g.column_spacing = v,
                        "h_item_align" => g.h_item_align = align_of(v),
                        "v_item_align" => g.v_item_align = align_of(v),
                        _ => {}
                    }
                }
            }
            Kind::StackLayout(s) if name == "clip" => s.clip = on,
            _ => {}
        }
    }

    fn panel(&mut self, it: ItemId) -> Option<&mut Panel> {
        Some(match &mut self.cx.tree.get_mut(it)?.kind {
            Kind::Item(k) | Kind::Rectangle(k) | Kind::Image(k, _) | Kind::Flickable(k, _) => &mut k.panel,
            Kind::VerticalLayout(b) | Kind::HorizontalLayout(b) => &mut b.panel,
            Kind::GridLayout(g) => &mut g.panel,
            Kind::Row(p) | Kind::Column(p) => &mut p.panel,
            Kind::Flow(f) => &mut f.pos.panel,
            Kind::Grid(g) => &mut g.pos.panel,
            Kind::StackLayout(s) => &mut s.panel,
            _ => return None,
        })
    }

    /// One tick of the tree; what it fired is kept for `ftick` to write down.
    fn tick(&mut self, root: ItemId, c: &Ctx) {
        let drops = self.drops.clone();
        let (mut fired, mut fired_args) = (Vec::new(), Vec::new());
        rdil_ui::item::tick(&mut self.cx, root, c, &mut |cx, f, args| {
            drop_fire(cx, f, args, &drops, &mut fired, &mut fired_args);
        });
        (self.tfired, self.tfired_args) = (fired, fired_args);
    }

    /// Where an `ext` or `daim` op points: `d` from the corner of a DropArea, or as it is.
    fn aimed(&self, area: i64, dx: f32, dy: f32) -> rdil_ui::Vec2 {
        match usize::try_from(area).ok().and_then(|i| self.drops.get(i)) {
            Some(&(it, _)) => {
                let f = self.cx.tree.frame(it);
                rdil_ui::Vec2 { x: f.x + dx, y: f.y + dy }
            }
            None => rdil_ui::Vec2 { x: dx, y: dy },
        }
    }

    fn at(&self, i: i64) -> Option<ItemId> {
        if i >= 0 { self.items.get(i as usize).copied() } else { None }
    }

    fn anchors_of(&mut self, it: ItemId) -> Option<&mut Anchors> {
        let n = self.cx.tree.get_mut(it)?;
        Some(n.anchors.get_or_insert_with(|| Box::new(Anchors::default())))
    }

    fn pass(&mut self, root: ItemId, w: f32, h: f32, scale: f32, whole: bool) {
        let c = Ctx { scale, bounds: Rect::new(0.0, 0.0, w, h), ..Ctx::default() };
        self.cx.tree.measure(root, &c, Constraints { max_w: w, max_h: h, ..Constraints::default() });
        if let Some(n) = self.cx.tree.get_mut(root) {
            n.resolve_mirror(false, false);
        }
        if whole {
            Tree::arrange_whole(&mut self.cx, root, &c, Rect::new(0.0, 0.0, w, h), &mut |_, _, _| {});
        } else {
            Tree::arrange_to(&mut self.cx, root, &c, Rect::new(0.0, 0.0, w, h), &mut |_, _, _| {});
        }
    }

    fn op(&mut self, name: &str, a: &mut Args) {
        match name {
            "new" => {
                let word = a.s().to_string();
                let markup = match word.as_str() {
                    "text" => Some(Markup::Plain),
                    "richtext" => Some(Markup::Rich),
                    "mdtext" => Some(Markup::Markdown),
                    _ => None,
                };
                if word == "image" || word == "borderimage" || word == "animatedimage" {
                    let mut im = Image::default();
                    if word == "borderimage" {
                        im.border = Some(Border::default());
                    }
                    if word == "animatedimage" {
                        im.animated = Some(Animated::default());
                    }
                    self.items.push(self.cx.tree.create_image(im));
                    self.stamps.push(0);
                    return;
                }
                if let Some(markup) = markup {
                    let mut t = Text::default();
                    t.markup = markup;
                    self.items.push(self.cx.tree.create_text(t));
                    self.stamps.push(0);
                    return;
                }
                if word == "flickable" || word == "scrollv" || word == "scrollh" {
                    let mut f = Flickable::default();
                    f.pull_look.mode = self.pull_mode;
                    if word != "flickable" {
                        f.scroll = Some(rdil_ui::flick::ScrollViewOptions { axis: if word == "scrollv" { Axis::Vertical } else { Axis::Horizontal }, padding: 0.0 });
                    }
                    let it = self.cx.tree.create_flickable(f);
                    self.flicks.push(it);
                    self.items.push(it);
                    self.stamps.push(0);
                    return;
                }
                if word == "toucharea" {
                    let base = self.touches.len() as u32 * 16;
                    let fire = |k: u32| Some(Fire { owner: 6, index: base + k });
                    let mut m = rdil_ui::touch::MultiPointTouchArea::default();
                    (m.on_pressed, m.on_touch_updated, m.on_released, m.on_canceled) = (fire(0), fire(1), fire(2), fire(3));
                    let it = self.cx.tree.create_touch_area(m);
                    self.touches.push(it);
                    self.items.push(it);
                    self.stamps.push(0);
                    return;
                }
                if word == "droparea" {
                    let base = self.drops.len() as u32 * 16;
                    let fire = |k: u32| Some(Fire { owner: 4, index: base + k });
                    let mut a = DropArea::default();
                    (a.on_entered, a.on_exited, a.on_position_changed) = (fire(0), fire(1), fire(2));
                    (a.on_dropped, a.on_dropped_files, a.on_dropped_text) = (fire(3), fire(4), fire(5));
                    let it = self.cx.tree.create_drop_area(a);
                    self.drops.push((it, 0));
                    self.items.push(it);
                    self.stamps.push(0);
                    return;
                }
                if word == "mousearea" {
                    // an Item that is a MouseArea: its handlers fire as 16 * its number + which
                    let base = self.handlers.len() as u32 * 16;
                    let fire = |k: u32| Some(Fire { owner: 1, index: base + k });
                    let mut m = MouseArea::default();
                    (m.on_pressed, m.on_released, m.on_clicked, m.on_double_clicked, m.on_press_and_hold, m.on_position_changed) = (fire(0), fire(1), fire(2), fire(3), fire(4), fire(5));
                    (m.on_entered, m.on_exited, m.on_canceled, m.on_wheel, m.on_target_moved) = (fire(6), fire(7), fire(8), fire(9), fire(10));
                    let it = self.cx.tree.create_mouse_area(m);
                    if let Some(h) = self.cx.tree.area_handler(it) {
                        self.areas.push((self.handlers.len(), it, 0));
                        self.handlers.push(('a', h, None));
                    }
                    self.items.push(it);
                    self.stamps.push(0);
                    return;
                }
                let kind = match word.as_str() {
                    "rect" => Kind::Rectangle(Container::default()),
                    "vlayout" => Kind::VerticalLayout(BoxLayout::new(Axis::Vertical)),
                    "hlayout" => Kind::HorizontalLayout(BoxLayout::new(Axis::Horizontal)),
                    "gridlayout" => Kind::GridLayout(GridLayout::default()),
                    "row" => Kind::Row(Positioner::default()),
                    "column" => Kind::Column(Positioner::default()),
                    "flow" => Kind::Flow(Flow::default()),
                    "grid" => Kind::Grid(Grid::default()),
                    "stack" => Kind::StackLayout(StackLayout::default()),
                    _ => Kind::Item(Container::default()),
                };
                self.items.push(self.cx.tree.create(kind));
                self.stamps.push(0);
            }
            "add" => {
                let (p, k) = (self.at(a.n()), self.at(a.n()));
                if let (Some(p), Some(k)) = (p, k)
                    && p != k
                    && self.cx.tree.get(k).is_some_and(|n| n.parent.is_none())
                {
                    self.cx.tree.add(p, k);
                }
            }
            "move" => {
                let (it, to, at) = (self.at(a.n()), self.at(a.n()), a.n() as i32);
                let moved = match (it, to) {
                    (Some(it), Some(to)) => self.cx.tree.move_item(it, to, at),
                    _ => false,
                };
                self.r.i(moved as i32);
            }
            "p" => {
                let it = self.at(a.n());
                let field = a.s().to_string();
                let v = a.f();
                if let Some(it) = it {
                    self.prop(it, &field, v);
                }
            }
            "la" => {
                let it = self.at(a.n());
                let field = a.s().to_string();
                let v = a.f();
                if let Some(n) = it.and_then(|it| self.cx.tree.get_mut(it)) {
                    let l = n.layout.get_or_insert_with(|| Box::new(LayoutAttached::default()));
                    match field.as_str() {
                        "fill_w" => l.fill_w = v as i8,
                        "fill_h" => l.fill_h = v as i8,
                        "pref_w" => l.pref_w = v,
                        "pref_h" => l.pref_h = v,
                        "stretch_h" => l.stretch_h = v as i32,
                        "stretch_v" => l.stretch_v = v as i32,
                        "margins" => l.margins = v,
                        "left_margin" => l.left_margin = v,
                        "right_margin" => l.right_margin = v,
                        "top_margin" => l.top_margin = v,
                        "bottom_margin" => l.bottom_margin = v,
                        "row" => l.row = v as i32,
                        "column" => l.column = v as i32,
                        "v_align" => l.v_align = align_of(v),
                        "along" => l.along = align_of(v),
                        "center" => l.center = v != 0.0,
                        _ => {}
                    }
                }
            }
            "size" => {
                let it = self.at(a.n());
                let axis = a.s().to_string();
                let mode = match a.n() {
                    0 => SizeMode::Fill,
                    1 => SizeMode::Content,
                    _ => SizeMode::Affine,
                };
                let (frac, off) = (a.f(), a.f());
                if let Some(n) = it.and_then(|it| self.cx.tree.get_mut(it)) {
                    if axis == "w" {
                        (n.w_mode, n.w_frac, n.w_off) = (mode, frac, off);
                    } else {
                        (n.h_mode, n.h_frac, n.h_off) = (mode, frac, off);
                    }
                }
            }
            "f" => {
                let it = self.at(a.n());
                let field = a.s().to_string();
                let v = a.f();
                if let Some(n) = it.and_then(|it| self.cx.tree.get_mut(it)) {
                    match field.as_str() {
                        "x" => n.x = v,
                        "y" => n.y = v,
                        "z" => n.z = v,
                        "min_w" => n.min_w = v,
                        "max_w" => n.max_w = v,
                        "min_h" => n.min_h = v,
                        "max_h" => n.max_h = v,
                        "implicit_w" => n.implicit_w = v,
                        "implicit_h" => n.implicit_h = v,
                        "stretch" => n.stretch = v,
                        "opacity" => n.opacity = v,
                        "rotation" => n.rotation = v,
                        "scale" => n.scale = v,
                        "align" => n.align = align_of(v),
                        "column_span" => n.column_span = v as i32,
                        "row_span" => n.row_span = v as i32,
                        _ => {}
                    }
                }
            }
            "b" => {
                let it = self.at(a.n());
                let field = a.s().to_string();
                let v = a.n() != 0;
                if let Some(n) = it.and_then(|it| self.cx.tree.get_mut(it)) {
                    match field.as_str() {
                        "visible" => n.visible = v,
                        "no_layout" => n.no_layout = v,
                        "mirror_children" => n.mirror_children = v,
                        "clip" | "popup_content" => {
                            if let Kind::Item(c) | Kind::Rectangle(c) | Kind::Image(c, _) | Kind::Flickable(c, _) = &mut n.kind {
                                if field == "clip" {
                                    c.clip = v;
                                } else {
                                    c.popup_content = v;
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            "mirror" => {
                let it = self.at(a.n());
                let v = a.n() as i8;
                if let Some(n) = it.and_then(|it| self.cx.tree.get_mut(it)) {
                    n.mirror = v;
                }
            }
            "anchor" => {
                let it = self.at(a.n());
                let edge = a.n();
                let target = a.n();
                let line = line_of(a.n());
                let t = if target == -2 { AnchorTarget::Parent } else { self.at(target).map_or(AnchorTarget::None, AnchorTarget::Item) };
                if let Some(an) = it.and_then(|it| self.anchors_of(it)) {
                    let e = match edge {
                        0 => &mut an.left,
                        1 => &mut an.right,
                        2 => &mut an.hcenter,
                        3 => &mut an.top,
                        4 => &mut an.bottom,
                        5 => &mut an.vcenter,
                        _ => &mut an.baseline,
                    };
                    *e = if t == AnchorTarget::None { AnchorRef::default() } else { AnchorRef { item: t, line } };
                }
            }
            "am" => {
                let it = self.at(a.n());
                let which = a.n();
                let v = a.f();
                if let Some(an) = it.and_then(|it| self.anchors_of(it)) {
                    match which {
                        0 => an.margins = v,
                        1 => an.left_margin = v,
                        2 => an.right_margin = v,
                        3 => an.top_margin = v,
                        4 => an.bottom_margin = v,
                        5 => an.hcenter_offset = v,
                        6 => an.vcenter_offset = v,
                        7 => an.baseline_offset = v,
                        _ => an.align_centered = v != 0.0,
                    }
                }
            }
            "motion" => {
                let it = self.at(a.n());
                let m = AnchorMotion { live: a.n() != 0, k: a.f(), from: Rect::new(a.f(), a.f(), a.f(), a.f()) };
                if let Some(an) = it.and_then(|it| self.anchors_of(it)) {
                    an.motion = Some(m);
                }
            }
            "t" => {
                let it = self.at(a.n());
                let field = a.s().to_string();
                let Some(t) = it.and_then(|it| self.cx.tree.text_mut(it)) else { return };
                match field.as_str() {
                    "text" => {
                        t.text = String::from_utf8_lossy(&unhex(a.s())).into_owned();
                        return;
                    }
                    "family" => {
                        let w = a.s();
                        t.font_family = if w == "-" { String::new() } else { w.to_string() };
                        return;
                    }
                    "color" => {
                        t.color = Color::new(a.n() as u32);
                        return;
                    }
                    "style_color" => {
                        t.style_color = Color::new(a.n() as u32);
                        return;
                    }
                    "link_color" => {
                        t.link_color = Color::new(a.n() as u32);
                        return;
                    }
                    _ => {}
                }
                let v = a.f();
                let on = v != 0.0;
                match field.as_str() {
                    "pixel_size" => t.pixel_size = v,
                    "wrap" => t.wrap = on,
                    "h_align" => t.h_align = align_of(v),
                    "v_align" => t.v_align = align_of(v),
                    "clip" => t.clip = on,
                    "font_weight" => t.font_weight = v as i32,
                    "font_italic" => t.font_italic = on,
                    "font_bold" => t.font_bold = on,
                    "font_strikeout" => t.font_strikeout = on,
                    "font_underline" => t.font_underline = on,
                    "capitalization" => {
                        t.capitalization = match v as i32 {
                            1 => Capitalization::AllUppercase,
                            2 => Capitalization::AllLowercase,
                            3 => Capitalization::Capitalize,
                            4 => Capitalization::SmallCaps,
                            _ => Capitalization::MixedCase,
                        }
                    }
                    "letter_spacing" => t.letter_spacing = v,
                    "word_spacing" => t.word_spacing = v,
                    "font_size_mode" => t.font_size_mode = v as i32,
                    "minimum_pixel_size" => t.minimum_pixel_size = v,
                    "padding" => t.padding = v,
                    "left_padding" => t.left_padding = v,
                    "right_padding" => t.right_padding = v,
                    "top_padding" => t.top_padding = v,
                    "bottom_padding" => t.bottom_padding = v,
                    "text_style" => {
                        t.text_style = match v as i32 {
                            1 => TextStyle::Outline,
                            2 => TextStyle::Raised,
                            3 => TextStyle::Sunken,
                            _ => TextStyle::Normal,
                        }
                    }
                    "wrap_mode" => {
                        t.wrap_mode = match v as i32 {
                            1 => Wrap::Word,
                            2 => Wrap::Anywhere,
                            3 => Wrap::WordOrAny,
                            _ => Wrap::None,
                        }
                    }
                    "elide" => {
                        t.elide = match v as i32 {
                            1 => Elide::Left,
                            2 => Elide::Right,
                            3 => Elide::Middle,
                            4 => Elide::MiddleStart,
                            5 => Elide::MiddleEnd,
                            _ => Elide::None,
                        }
                    }
                    "maximum_line_count" => t.maximum_line_count = v as i32,
                    "line_height" => t.line_height = v,
                    "line_height_fixed" => t.line_height_fixed = on,
                    _ => {}
                }
            }
            "i" => {
                let it = self.at(a.n());
                let field = a.s().to_string();
                let Some(it) = it.filter(|&it| self.cx.tree.image(it).is_some()) else { return };
                if field == "source" {
                    let w = a.s();
                    let path = if w == "-" { String::new() } else { String::from_utf8_lossy(&unhex(w)).into_owned() };
                    self.cx.tree.set_image_source(it, &path);
                    return;
                }
                if field == "frame" {
                    let v = a.f() as i32;
                    if self.cx.tree.image(it).is_some_and(|im| im.animated.is_some()) {
                        self.cx.tree.set_image_current_frame(it, v);
                    }
                    return;
                }
                let Some(im) = self.cx.tree.image_mut(it) else { return };
                if field == "tint" {
                    im.tint = Color::new(a.n() as u32);
                    return;
                }
                let v = a.f();
                let on = v != 0.0;
                let tile = |v: f32| match v as i32 {
                    1 => TileMode::Repeat,
                    2 => TileMode::Round,
                    _ => TileMode::Stretch,
                };
                match field.as_str() {
                    "fill_mode" => {
                        im.fill_mode = match v as i32 {
                            1 => FillMode::PreserveAspectFit,
                            2 => FillMode::PreserveAspectCrop,
                            3 => FillMode::Tile,
                            4 => FillMode::TileVertically,
                            5 => FillMode::TileHorizontally,
                            6 => FillMode::Pad,
                            _ => FillMode::Stretch,
                        }
                    }
                    "h_align" => im.h_align = align_of(v),
                    "v_align" => im.v_align = align_of(v),
                    "mirror_h" => im.mirror_h = on,
                    "mirror_v" => im.mirror_v = on,
                    "clip_x" => im.source_clip.x = v,
                    "clip_y" => im.source_clip.y = v,
                    "clip_w" => im.source_clip.w = v,
                    "clip_h" => im.source_clip.h = v,
                    "source_w" => im.source_w = v,
                    "source_h" => im.source_h = v,
                    "asynchronous" => im.asynchronous = on,
                    "smooth" => im.smooth = on,
                    "mipmap" => im.mipmap = on,
                    "playing" | "paused" => {
                        if let Some(an) = im.animated.as_mut() {
                            if field == "playing" {
                                an.playing = on;
                            } else {
                                an.paused = on;
                            }
                        }
                    }
                    _ => {
                        if let Some(b) = im.border.as_mut() {
                            match field.as_str() {
                                "border_l" => b.left = v,
                                "border_t" => b.top = v,
                                "border_r" => b.right = v,
                                "border_b" => b.bottom = v,
                                "h_tile" => b.h_tile = tile(v),
                                "v_tile" => b.v_tile = tile(v),
                                _ => {}
                            }
                        }
                    }
                }
            }
            "tick" | "settle" => {
                // settle: ticked until no picture is still loading (the workers' own time)
                let Some(root) = self.at(a.n()) else { return };
                let c = Ctx::default();
                for _ in 0..20000 {
                    self.tick(root, &c);
                    let mut loading = false;
                    for i in 0..self.items.len() {
                        let it = self.items[i];
                        if self.cx.tree.image(it).is_some() && self.cx.tree.image_status(it) == ImageStatus::Loading {
                            loading = true;
                        }
                    }
                    if name == "tick" || !loading {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            }
            "atick" => {
                // One tick at a time on the frame clock, then long enough for a worker to
                // have moved an animation's reader on.
                let Some(root) = self.at(a.n()) else { return };
                let c = Ctx { time: a.f() as f64, ..Ctx::default() };
                self.tick(root, &c);
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            "wait" => std::thread::sleep(std::time::Duration::from_millis(25)),
            "tap" => {
                // a TapHandler on an item: its policy, whether onClicked wrote it, its long press
                let it = self.at(a.n());
                let policy = match a.n() {
                    1 => TapPolicy::WithinBounds,
                    2 => TapPolicy::ReleaseWithinBounds,
                    3 => TapPolicy::DragWithinBounds,
                    _ => TapPolicy::DragThreshold,
                };
                let accept_press = a.n() != 0;
                let long_press_threshold = a.f();
                let base = self.handlers.len() as u32 * 16;
                let fire = |k: u32| Some(Fire { owner: 1, index: base + k });
                let mut t = TapHandler::default();
                (t.policy, t.accept_press, t.long_press_threshold) = (policy, accept_press, long_press_threshold);
                (t.on_tapped, t.on_double_tapped, t.on_long_pressed, t.on_pressed_changed) = (fire(0), fire(1), fire(2), fire(3));
                if let Some(it) = it {
                    let h = self.cx.tree.attach_handler(it, Handler::tap(t));
                    self.handlers.push(('t', h, None));
                }
            }
            "hoverh" => {
                let it = self.at(a.n());
                let base = self.handlers.len() as u32 * 16;
                let mut hh = HoverHandler::default();
                hh.on_hovered_changed = Some(Fire { owner: 1, index: base });
                if let Some(it) = it {
                    let h = self.cx.tree.attach_handler(it, Handler::hover(hh));
                    self.handlers.push(('h', h, None));
                }
            }
            "wheelh" => {
                // a WheelHandler: vertical, whether it takes the turn, the keys it wants held
                let it = self.at(a.n());
                let base = self.handlers.len() as u32 * 16;
                let mut w = WheelHandler::default();
                (w.vertical, w.accepts, w.accepted_modifiers) = (a.n() != 0, a.n() != 0, a.n() as i32);
                w.on_wheel = Some(Fire { owner: 1, index: base });
                if let Some(it) = it {
                    let h = self.cx.tree.attach_handler(it, Handler::wheel(w));
                    self.handlers.push(('w', h, None));
                }
            }
            "dragh" => {
                // a DragHandler: its axes, its threshold (px, -1 the usual), its target (-1 none)
                let it = self.at(a.n());
                let base = self.handlers.len() as u32 * 16;
                let fire = |k: u32| Some(Fire { owner: 1, index: base + k });
                let mut d = DragHandler::default();
                (d.x_axis, d.y_axis, d.threshold) = (a.n() != 0, a.n() != 0, a.f());
                let target = a.n();
                d.target = if target >= 0 { self.at(target) } else { None };
                (d.x_min, d.x_max) = (a.f(), a.f());
                (d.on_active_changed, d.on_translation_changed, d.on_target_moved) = (fire(0), fire(1), fire(2));
                let target = d.target;
                if let Some(it) = it {
                    let h = self.cx.tree.attach_handler(it, Handler::drag(d));
                    self.handlers.push(('d', h, target));
                }
            }
            "focus" => {
                let (it, on) = (self.at(a.n()), a.n() != 0);
                if let Some(it) = it {
                    self.cx.tree.set_focus(it, on);
                }
            }
            "force" => {
                if let Some(it) = self.at(a.n()) {
                    self.cx.tree.force_active_focus(it);
                }
            }
            "fset" => {
                let it = self.at(a.n());
                let field = a.s().to_string();
                let on = a.n() != 0;
                if let Some(n) = it.and_then(|it| self.cx.tree.get_mut(it)) {
                    match field.as_str() {
                        "scope" => n.focus_scope = on,
                        "tab" => n.active_focus_on_tab = on,
                        "within" => n.focus_within = on,
                        _ => {}
                    }
                }
            }
            "keys" => {
                // Keys on an item: after_item, and which of its handlers turn `accepted` round
                let it = self.at(a.n());
                let (after, flip) = (a.n() != 0, a.n() as u32);
                let Some(it) = it else { return };
                if self.keysets.iter().any(|k| k.0 == it) {
                    return;
                }
                let base = self.keysets.len() as u32 * 16;
                let fire = |k: u32| Some(Fire { owner: 2, index: base + k });
                if let Some(k) = self.cx.tree.keys(it) {
                    k.after_item = after;
                    (k.on_pressed, k.on_released) = (fire(0), fire(1));
                    if flip & 0x8000 != 0 {
                        k.on_override = fire(2);
                    }
                }
                self.keysets.push((it, flip, 3));
            }
            "keyfor" => {
                let (it, key) = (self.at(a.n()), a.n() as i32);
                let Some(idx) = it.and_then(|it| self.keysets.iter().position(|k| k.0 == it)) else { return };
                let next = self.keysets[idx].2;
                if next < 15 {
                    let f = Fire { owner: 2, index: idx as u32 * 16 + next };
                    if let Some(k) = self.cx.tree.keys(self.keysets[idx].0) {
                        k.for_key.push((key, f));
                    }
                    self.keysets[idx].2 += 1;
                }
            }
            "kset" => {
                let it = self.at(a.n());
                let field = a.s().to_string();
                let v = a.n();
                let Some(it) = it.filter(|it| self.keysets.iter().any(|k| k.0 == *it)) else { return };
                let to = self.at(v);
                if let Some(k) = self.cx.tree.keys(it) {
                    match field.as_str() {
                        "enabled" => k.enabled = v != 0,
                        "forward" => k.forward_to.extend(to),
                        _ => {}
                    }
                }
            }
            "keynav" => {
                // KeyNavigation: 0 left 1 right 2 up 3 down 4 tab 5 backtab 6 before_keys
                let (it, which, v) = (self.at(a.n()), a.n(), a.n());
                let to = self.at(v);
                if let Some(k) = it.and_then(|it| self.cx.tree.keynav(it)) {
                    match which {
                        0 => k.left = to,
                        1 => k.right = to,
                        2 => k.up = to,
                        3 => k.down = to,
                        4 => k.tab = to,
                        5 => k.backtab = to,
                        _ => k.before_keys = v != 0,
                    }
                }
            }
            "shortcut" => {
                // a Shortcut under an item: its sequence, application-wide or not, auto-repeat
                let parent = self.at(a.n());
                let seq = a.s().replace('_', " ");
                let mut s = Shortcut::default();
                s.set_sequence_text(&seq);
                (s.application, s.auto_repeat) = (a.n() != 0, a.n() != 0);
                let base = self.shortcuts.len() as u32 * 2;
                (s.on_activated, s.on_activated_ambiguously) = (Some(Fire { owner: 3, index: base }), Some(Fire { owner: 3, index: base + 1 }));
                let it = self.cx.tree.create_shortcut(s);
                self.shortcuts.push(it);
                self.items.push(it);
                self.stamps.push(0);
                if let Some(p) = parent.filter(|&p| matches!(self.cx.tree.get(p).map(|n| &n.kind), Some(Kind::Item(_) | Kind::Rectangle(_)))) {
                    self.cx.tree.add(p, it);
                }
            }
            "sset" => {
                let (i, on) = (a.n() as usize, a.n() != 0);
                if let Some(s) = self.shortcuts.get(i).and_then(|&it| self.cx.tree.shortcut_mut(it)) {
                    s.enabled = on;
                }
            }
            "key" => {
                // a key: down, its code, the keys held, what it types ("-" nothing), a repeat
                let (down, code, mods) = (a.n() != 0, a.n() as i32, a.n() as i32);
                let text = a.s().to_string();
                let rep = a.n() != 0;
                self.cx.tree.key(down, code, mods, if text == "-" { "" } else { &text }, rep);
            }
            "flset" => {
                // a Flickable's own: the item, the field, the value
                let it = self.at(a.n());
                let field = a.s().to_string();
                let v = a.f();
                let Some(it) = it.filter(|&it| self.cx.tree.flickable(it).is_some()) else { return };
                match field.as_str() {
                    "x" => return self.cx.tree.set_content_x(it, v),
                    "y" => return self.cx.tree.set_content_y(it, v),
                    "shift" => return self.cx.tree.flick_shift_y(it, v),
                    "offset" => {
                        if self.cx.tree.flickable(it).is_some_and(|f| f.scroll.is_some()) {
                            self.cx.tree.set_scroll_offset(it, v);
                        }
                        return;
                    }
                    _ => {}
                }
                let Some(f) = self.cx.tree.flickable_mut(it) else { return };
                match field.as_str() {
                    "cw" => f.content_width = v,
                    "ch" => f.content_height = v,
                    "bounds" => {
                        f.bounds_behavior = match v as i32 {
                            0 => Bounds::StopAtBounds,
                            1 => Bounds::DragOverBounds,
                            2 => Bounds::OvershootBounds,
                            _ => Bounds::DragAndOvershootBounds,
                        }
                    }
                    "direction" => {
                        f.flickable_direction = match v as i32 {
                            1 => Direction::Horizontal,
                            2 => Direction::Vertical,
                            3 => Direction::HorizontalAndVertical,
                            _ => Direction::Auto,
                        }
                    }
                    "interactive" => f.interactive = v != 0.0,
                    "friction" => f.friction = v,
                    "flip" => f.flip_x = v != 0.0,
                    "pull" => f.pull_refresh = v != 0.0,
                    "refreshing" => f.refreshing = v != 0.0,
                    "handoff" => f.nested_hand_off = v != 0.0,
                    "pulltop" => f.nested_pull_top = v as i32,
                    "decel" => f.flick_deceleration = v,
                    "buttons" => f.accepted_buttons = v as i32,
                    "padding" => {
                        if let Some(s) = f.scroll.as_mut() {
                            s.padding = v;
                        }
                    }
                    _ => {}
                }
            }
            "bar" => {
                // a ScrollBar on a view: vertical, an indicator or not, its policy, and the
                // plain box it is written in when it is an element of its own (-1: attached)
                let flick = self.at(a.n()).filter(|&it| self.cx.tree.flickable(it).is_some());
                let (vertical, indicator, policy) = (a.n() != 0, a.n() != 0, a.n());
                let holder = self.at(a.n()).filter(|&p| matches!(self.cx.tree.get(p).map(|n| &n.kind), Some(Kind::Item(_) | Kind::Rectangle(_) | Kind::Flickable(..))));
                let mut b = if indicator { ScrollBar::indicator() } else { ScrollBar::default() };
                b.policy = match policy {
                    1 => BarPolicy::AlwaysOff,
                    2 => BarPolicy::AlwaysOn,
                    _ => BarPolicy::AsNeeded,
                };
                let bar = self.cx.tree.create_scroll_bar(b);
                self.bars.push(bar);
                self.items.push(bar);
                self.stamps.push(0);
                if let Some(flick) = flick {
                    match holder {
                        Some(holder) => {
                            self.cx.tree.bar_attach_standalone(bar, flick, vertical);
                            self.cx.tree.add(holder, bar);
                        }
                        None => self.cx.tree.bar_attach_to(bar, flick, vertical),
                    }
                }
            }
            "bset" => {
                let i = a.n() as usize;
                let field = a.s().to_string();
                let v = a.f();
                if let Some(b) = self.bars.get(i).and_then(|&it| self.cx.tree.scroll_bar_mut(it)) {
                    match field.as_str() {
                        "policy" => {
                            b.policy = match v as i32 {
                                1 => BarPolicy::AlwaysOff,
                                2 => BarPolicy::AlwaysOn,
                                _ => BarPolicy::AsNeeded,
                            }
                        }
                        "interactive" => b.interactive = v != 0.0,
                        "min" => b.minimum_size = v,
                        "padding" => b.padding = v,
                        "linger" => b.linger_ms = v,
                        "fade" => b.fade_ms = v,
                        "hover" => b.hover_enabled = v != 0.0,
                        "active" => b.active_override = v != 0.0,
                        "track" => b.track_color = Color::rgba(40, 80, 120, v as u8),
                        _ => {}
                    }
                }
            }
            "tr" => {
                // a Behavior's property: see the C++ runner
                use rdil_ui::anim::{AnimSpec, AnimTree, TreeStep};
                use rdil_ui::animation::{AnimProp, AnimWhat};
                let what = a.s().to_string();
                match what.as_str() {
                    "new" => {
                        let (w, at) = (a.n() as usize, a.n());
                        let mut t = AnimTree::default();
                        if let Some(x) = usize::try_from(at).ok().and_then(|i| self.anis.get_mut(i)).filter(|x| !x.3) {
                            t.bind(x.0);
                            x.3 = true; // ticked by its property, not on its own
                        }
                        self.trees.push((t, w));
                    }
                    "bind" => {
                        let (i, j, mode) = (a.n() as usize, a.n() as usize, a.n());
                        if i >= self.anis.len() || j >= self.trees.len() {
                            return;
                        }
                        let (id, j32) = (self.anis[i].0, j as u32);
                        let pr = AnimProp { write: Fire { owner: if mode == 1 { 14 } else { 11 }, index: j32 }, read: Fire { owner: 12, index: j32 }, target: Some(Fire { owner: 13, index: j32 }), channels: self.trees[j].1 as i32, fast_write: None };
                        match self.cx.tree.animation_mut(id).map(|x| &mut x.what) {
                            Some(AnimWhat::Property(p)) => {
                                p.set_props(&[pr]);
                                self.anis[i].1 = vec![pr];
                            }
                            Some(AnimWhat::Action { fire, .. }) if mode == 2 => *fire = Some(Fire { owner: 15, index: j32 }),
                            _ => {}
                        }
                    }
                    "step" => {
                        let c = Ctx { dt: a.f(), time: self.atime, ..Ctx::default() };
                        let mut state = String::new();
                        for q in 0..self.trees.len() {
                            let moved = match self.trees[q].0.begin_step() {
                                TreeStep::Done(m) => m,
                                TreeStep::Curve => self.trees[q].0.step_curve(&mut self.cx.tree, &c),
                                TreeStep::Tree(root) => {
                                    let mut st = AniState { fired: Vec::new(), fired_args: Vec::new(), slots: self.slots, aims: self.slot_aims, says: self.anis.iter().map(|x| (x.0, x.2)).collect(), trees: std::mem::take(&mut self.trees) };
                                    let m = rdil_ui::animation::tick(&mut self.cx, &mut |cx, f, args| ani_dispatch(cx, f, args, &mut st), root, &c, true);
                                    (self.slots, self.trees) = (st.slots, st.trees);
                                    self.trees[q].0.end_tree_step(&self.cx.tree);
                                    m
                                }
                            };
                            let (t, w) = (&self.trees[q].0, self.trees[q].1);
                            let flags = moved as i32 | (t.running(&self.cx.tree) as i32) << 1;
                            let v = t.read();
                            self.r.i(flags);
                            for k in 0..w.min(4) {
                                self.r.f(v[k]);
                            }
                            state.push_str(&format!(" {flags}:{:08x},{:08x}", v[0].to_bits(), v[1].to_bits()));
                        }
                        if self.trace {
                            eprintln!("check: flick tr |{state}");
                        }
                    }
                    _ => {
                        let i = a.n() as usize;
                        let mut spec = AnimSpec::default();
                        if what == "to" {
                            spec.ms = a.f();
                            spec.easing = rdil_ui::easing::EasingCurve::of(rdil_ui::easing::Easing::from_number(a.n() as i32));
                            spec.delay = a.f();
                            spec.iterations = a.n() as i32;
                            spec.direction = a.n() as u8;
                            let holder = a.n();
                            if holder != -2 {
                                spec = AnimSpec::hold(usize::try_from(holder).ok().and_then(|h| self.anis.get(h)).map(|x| x.0));
                            }
                        }
                        let w = self.trees.get(i).map_or(0, |x| x.1);
                        let v: Vec<f32> = (0..w).map(|_| a.f()).collect();
                        let c = Ctx { time: self.atime, ..Ctx::default() };
                        if let Some(t) = self.trees.get_mut(i) {
                            if what == "set" {
                                t.0.set(&mut self.cx.tree, &v);
                            } else {
                                t.0.to(&mut self.cx.tree, &c, &v, spec);
                            }
                        }
                    }
                }
            }
            "an" => {
                use rdil_ui::animation::{AnimProp, AnimWhat, Animation, PropHow, PropertyAnimation, RotationDirection};
                let what = a.s().to_string();
                match what.as_str() {
                    "new" => {
                        let kind = a.s().to_string();
                        let base = 4 * self.anis.len() as u32;
                        let fire = |k: u32| Some(Fire { owner: 7, index: base + k });
                        let mut an = match kind.as_str() {
                            "seq" => Animation::sequential(),
                            "par" => Animation::parallel(),
                            "pause" => Animation::pause(a.f()),
                            "action" => Animation::action(fire(3)),
                            "color" => Animation::property(PropertyAnimation::color()),
                            "rotation" => Animation::property(PropertyAnimation::rotation()),
                            "spring" => Animation::property(PropertyAnimation::spring()),
                            "smoothed" => Animation::property(PropertyAnimation::smoothed()),
                            _ => Animation::property(PropertyAnimation::number()),
                        };
                        (an.on_started, an.on_stopped, an.on_finished) = (fire(0), fire(1), fire(2));
                        let id = self.cx.tree.create_animation(an);
                        self.anis.push((id, Vec::new(), 0, false));
                    }
                    "slot" => {
                        // a slot's value, and where a change of it would be going
                        let s = (a.n() & 7) as usize;
                        for q in 0..4 {
                            self.slots[s][q] = a.f();
                        }
                        for q in 0..4 {
                            self.slot_aims[s][q] = a.f();
                        }
                    }
                    "tick" => {
                        let c = Ctx { dt: a.f(), time: self.atime, ..Ctx::default() };
                        let settled = a.n() != 0;
                        let (mut fired, mut fired_args) = (Vec::<i32>::new(), Vec::<f32>::new());
                        let mut state = String::new();
                        for q in 0..self.anis.len() {
                            if self.anis[q].3 {
                                continue;
                            }
                            let id = self.anis[q].0;
                            let mut st = AniState { fired: std::mem::take(&mut fired), fired_args: std::mem::take(&mut fired_args), slots: self.slots, aims: self.slot_aims, says: self.anis.iter().map(|x| (x.0, x.2)).collect(), trees: std::mem::take(&mut self.trees) };
                            let wrote = rdil_ui::animation::tick(&mut self.cx, &mut |cx, f, args| ani_dispatch(cx, f, args, &mut st), id, &c, settled);
                            (fired, fired_args, self.slots, self.trees) = (st.fired, st.fired_args, st.slots, st.trees);
                            let t = &self.cx.tree;
                            let an = t.animation(id);
                            let flags = wrote as i32 | (t.anim_running(id) as i32) << 1 | (t.anim_paused(id) as i32) << 2 | (an.is_some_and(|x| x.wants_frames()) as i32) << 3;
                            self.r.i(flags);
                            self.r.f(t.anim_duration(id));
                            self.r.f(t.anim_total(id));
                            state.push_str(&format!(" {flags:x}/{:08x},{:08x}", t.anim_duration(id).to_bits(), t.anim_total(id).to_bits()));
                        }
                        state.push_str(" |");
                        self.r.i(fired.len() as i32);
                        for v in &fired {
                            self.r.i(*v);
                            state.push_str(&format!(" {v}"));
                        }
                        for v in &fired_args {
                            self.r.f(*v);
                        }
                        state.push_str(" |");
                        for s in 0..8 {
                            for q in 0..4 {
                                self.r.f(self.slots[s][q]);
                                state.push_str(&format!(" {:08x}", self.slots[s][q].to_bits()));
                            }
                        }
                        if self.trace {
                            eprintln!("check: flick an |{state}");
                        }
                    }
                    _ => {
                        let i = a.n() as usize;
                        let Some(&(id, _, _, _)) = self.anis.get(i) else { return };
                        match what.as_str() {
                            "add" => {
                                let k = a.n() as usize;
                                let group = matches!(self.cx.tree.animation(id).map(|x| &x.what), Some(AnimWhat::Sequential { .. } | AnimWhat::Parallel { .. }));
                                if group && k < self.anis.len() && k != i && !self.anis[k].3 {
                                    self.cx.tree.anim_add(id, self.anis[k].0);
                                    self.anis[k].3 = true;
                                }
                            }
                            "prop" => {
                                // one more property it moves: the slot, whether it says where it is going, its floats
                                let (s, aimed, channels) = (a.n() as u32 & 7, a.n() != 0, a.n() as i32);
                                let p = AnimProp { write: Fire { owner: 8, index: s }, read: Fire { owner: 9, index: s }, target: aimed.then_some(Fire { owner: 10, index: s }), channels, fast_write: None };
                                self.anis[i].1.push(p);
                                let props = self.anis[i].1.clone();
                                if let Some(AnimWhat::Property(pa)) = self.cx.tree.animation_mut(id).map(|x| &mut x.what) {
                                    pa.set_props(&props);
                                } else {
                                    self.anis[i].1.pop();
                                }
                            }
                            "set" => {
                                let field = a.s().to_string();
                                let v = a.f();
                                if field == "say" {
                                    self.anis[i].2 = v as u32;
                                    return;
                                }
                                let Some(an) = self.cx.tree.animation_mut(id) else { return };
                                match field.as_str() {
                                    "loops" => an.loops = v as i32,
                                    "always" => an.always_run_to_end = v != 0.0,
                                    "backward" => an.start_backward = v != 0.0,
                                    _ => {
                                        let AnimWhat::Property(p) = &mut an.what else { return };
                                        match (field.as_str(), &mut p.how) {
                                            (f, PropHow::Spring(sp)) => match f {
                                                "from" => (sp.from, sp.has_from) = (v, true),
                                                "to" => (sp.to, sp.has_to) = (v, true),
                                                "spring" => sp.spring = v,
                                                "damping" => sp.damping = v,
                                                "mass" => sp.mass = v,
                                                "epsilon" => sp.epsilon = v,
                                                "modulus" => sp.modulus = v,
                                                "velocity" => sp.max_velocity = v,
                                                _ => {}
                                            },
                                            (f, PropHow::Smoothed(sm)) => match f {
                                                "from" => (sm.from, sm.has_from) = (v, true),
                                                "to" => (sm.to, sm.has_to) = (v, true),
                                                "velocity" => sm.velocity = v,
                                                "duration" => sm.max_ms = v,
                                                "maxeasing" => sm.max_easing_ms = v,
                                                "reversing" => {
                                                    sm.reversing = match v as i32 {
                                                        1 => rdil_ui::spring::Reversing::Immediate,
                                                        2 => rdil_ui::spring::Reversing::Sync,
                                                        _ => rdil_ui::spring::Reversing::Eased,
                                                    }
                                                }
                                                _ => {}
                                            },
                                            ("ms", _) => p.ms = v,
                                            ("easing", _) => p.easing = rdil_ui::easing::EasingCurve::of(rdil_ui::easing::Easing::from_number(v as i32)),
                                            ("from", PropHow::Number { from, has_from, .. } | PropHow::Rotation { from, has_from, .. }) => (*from, *has_from) = (v, true),
                                            ("to", PropHow::Number { to, has_to, .. } | PropHow::Rotation { to, has_to, .. }) => (*to, *has_to) = (v, true),
                                            ("from", PropHow::Color { from, has_from, .. }) => (*from, *has_from) = (Color::new(v as i64 as u32), true),
                                            ("to", PropHow::Color { to, has_to, .. }) => (*to, *has_to) = (Color::new(v as i64 as u32), true),
                                            ("dir", PropHow::Rotation { direction, .. }) => {
                                                *direction = match v as i32 {
                                                    1 => RotationDirection::Clockwise,
                                                    2 => RotationDirection::Counterclockwise,
                                                    3 => RotationDirection::Shortest,
                                                    _ => RotationDirection::Numerical,
                                                }
                                            }
                                            _ => {}
                                        }
                                    }
                                }
                            }
                            "start" => self.cx.tree.anim_start(id),
                            "stop" => self.cx.tree.anim_stop(id),
                            "restart" => self.cx.tree.anim_restart(id),
                            "pause" => self.cx.tree.anim_pause(id),
                            "resume" => self.cx.tree.anim_resume(id),
                            "complete" => self.cx.tree.anim_complete(id),
                            _ => {}
                        }
                    }
                }
            }
            "anim" => {
                // values on their way: new <n floats> | set <i> v.. | to <i> <ms> <curve> <delay>
                // <iterations> <direction> v.. | frame <time> | step <dt>
                let what = a.s().to_string();
                match what.as_str() {
                    "new" => self.anims.push((rdil_ui::anim::Anim::default(), a.n() as usize)),
                    "frame" => {
                        self.atime = a.f() as f64;
                        self.cx.begin_frame();
                    }
                    "step" => {
                        let c = Ctx { dt: a.f(), time: self.atime, ..Ctx::default() };
                        let mut state = String::new();
                        for q in 0..self.anims.len() {
                            let moved = self.anims[q].0.step(&mut self.cx.tree, &c);
                            let flags = moved as i32 | (self.anims[q].0.running() as i32) << 1;
                            self.r.i(flags);
                            self.r.f(self.anims[q].0.current());
                            state.push_str(&format!(" {flags}:{:08x}", self.anims[q].0.current().to_bits()));
                        }
                        if self.trace {
                            eprintln!("check: flick anim |{state}");
                        }
                    }
                    _ => {
                        let i = a.n() as usize;
                        let mut spec = rdil_ui::anim::AnimSpec::default();
                        if what == "to" {
                            spec.ms = a.f();
                            spec.easing = rdil_ui::easing::EasingCurve::of(rdil_ui::easing::Easing::from_number(a.n() as i32));
                            spec.delay = a.f();
                            spec.iterations = a.n() as i32;
                            spec.direction = a.n() as u8;
                        }
                        let w = self.anims.get(i).map_or(0, |x| x.1);
                        let v: Vec<f32> = (0..w).map(|_| a.f()).collect();
                        let c = Ctx { time: self.atime, ..Ctx::default() };
                        if let Some(an) = self.anims.get_mut(i) {
                            if what == "set" {
                                an.0.set(&v);
                            } else {
                                an.0.to(&mut self.cx.tree, &c, &v, spec);
                            }
                        }
                    }
                }
            }
            "bi" => {
                // a builtin: what it gives back, hashed
                use rdil_ui::builtins as b;
                fn st(a: &mut Args) -> String {
                    let w = a.s();
                    if w == "-" { String::new() } else { String::from_utf8_lossy(&unhex(w)).into_owned() }
                }
                fn d(a: &mut Args) -> f64 {
                    a.s().parse::<f64>().unwrap_or(0.0)
                }
                let name = a.s().to_string();
                enum Out {
                    S(String),
                    I(i32),
                    D(f64),
                    L(Vec<String>),
                }
                let col = |a: &mut Args| rdil_ui::Color::new(a.n() as u32);
                let out = match name.as_str() {
                    "length" => Out::I(b::str_length(&st(a))),
                    "chars" => Out::I(b::str_character_count(&st(a))),
                    "upper" => Out::S(b::str_upper(&st(a))),
                    "lower" => Out::S(b::str_lower(&st(a))),
                    "trim" => Out::S(b::str_trim(&st(a))),
                    "trimStart" => Out::S(b::str_trim_start(&st(a))),
                    "trimEnd" => Out::S(b::str_trim_end(&st(a))),
                    "slice" => {
                        let (s, x, y) = (st(a), a.n() as i32, a.n() as i32);
                        Out::S(b::str_slice_to(&s, x, y))
                    }
                    "substring" => {
                        let (s, x, y) = (st(a), a.n() as i32, a.n() as i32);
                        Out::S(b::str_substring_to(&s, x, y))
                    }
                    "charAt" => {
                        let (s, x) = (st(a), a.n() as i32);
                        Out::S(b::str_char_at(&s, x))
                    }
                    "at" => {
                        let (s, x) = (st(a), a.n() as i32);
                        Out::S(b::str_at(&s, x))
                    }
                    "cpat" => {
                        let (s, x) = (st(a), a.n() as i32);
                        Out::I(b::str_code_point_at(&s, x))
                    }
                    "fromcp" => Out::S(b::str_from_code_points(&[a.n() as i32, a.n() as i32, a.n() as i32])),
                    "starts" => {
                        let (s, w) = (st(a), st(a));
                        Out::I(b::str_starts_with(&s, &w) as i32)
                    }
                    "ends" => {
                        let (s, w) = (st(a), st(a));
                        Out::I(b::str_ends_with(&s, &w) as i32)
                    }
                    "includes" => {
                        let (s, w) = (st(a), st(a));
                        Out::I(b::str_includes(&s, &w) as i32)
                    }
                    "eqic" => {
                        let (s, w) = (st(a), st(a));
                        Out::I(b::str_equals_ignore_case(&s, &w) as i32)
                    }
                    "cmpic" => {
                        let (s, w) = (st(a), st(a));
                        Out::I(b::str_compare_ignore_case(&s, &w))
                    }
                    "arg" => {
                        let (s, w) = (st(a), st(a));
                        Out::S(b::str_arg(&s, &w))
                    }
                    "indexOf" => {
                        let (s, w, x) = (st(a), st(a), a.n() as i32);
                        Out::I(b::str_index_of(&s, &w, x))
                    }
                    "lastIndexOf" => {
                        let (s, w, x) = (st(a), st(a), a.n() as i32);
                        Out::I(b::str_last_index_of(&s, &w, x))
                    }
                    "split" => {
                        let (s, w, x) = (st(a), st(a), a.n() as i32);
                        Out::L(b::str_split(&s, &w, x))
                    }
                    "replace" => {
                        let (s, w, x) = (st(a), st(a), st(a));
                        Out::S(b::str_replace(&s, &w, &x))
                    }
                    "replaceAll" => {
                        let (s, w, x) = (st(a), st(a), st(a));
                        Out::S(b::str_replace_all(&s, &w, &x))
                    }
                    "padStart" => {
                        let (s, n, w) = (st(a), a.n() as i32, st(a));
                        Out::S(b::str_pad_start(&s, n, &w))
                    }
                    "padEnd" => {
                        let (s, n, w) = (st(a), a.n() as i32, st(a));
                        Out::S(b::str_pad_end(&s, n, &w))
                    }
                    "repeat" => {
                        let (s, n) = (st(a), a.n() as i32);
                        Out::S(b::str_repeat(&s, n))
                    }
                    "toFloat" => {
                        let (s, dp) = (st(a), a.n() as u8 as char);
                        Out::D(b::str_to_float(&s, dp))
                    }
                    "isFloat" => {
                        let (s, dp) = (st(a), a.n() as u8 as char);
                        Out::I(b::str_is_float(&s, dp) as i32)
                    }
                    "toNumber" => {
                        let (s, dp) = (st(a), a.n() as u8 as char);
                        Out::D(b::str_to_number(&s, dp))
                    }
                    "toInt" => Out::I(b::str_to_int(&st(a))),
                    "isInt" => Out::I(b::str_is_int(&st(a)) as i32),
                    "parseInt" => {
                        let (s, r) = (st(a), a.n() as i32);
                        Out::I(b::js_parse_int(&s, r))
                    }
                    "parseFloat" => Out::D(b::js_parse_float(&st(a))),
                    "number" => Out::D(b::js_number(&st(a))),
                    "itos" => Out::S(b::int_to_string(a.n() as i32, a.n() as i32)),
                    "urlenc" => Out::S(b::url_encode(&st(a))),
                    "urldec" => Out::S(b::url_decode(&st(a))),
                    "b64enc" => Out::S(b::base64_encode(&st(a))),
                    "b64dec" => Out::S(b::base64_decode(&st(a))),
                    "argnum" => {
                        let (s, v) = (st(a), d(a));
                        Out::S(b::str_arg_num(&s, v))
                    }
                    "g6" => Out::S(b::format_g6(d(a))),
                    "fixed" => {
                        let (v, n) = (d(a), a.n() as i32);
                        Out::S(b::to_fixed(v, n))
                    }
                    "rgba" => Out::I(b::rgba(a.f(), a.f(), a.f(), a.f()).v as i32),
                    "hsla" => Out::I(b::hsla(a.f(), a.f(), a.f(), a.f()).v as i32),
                    "hsva" => Out::I(b::hsva(a.f(), a.f(), a.f(), a.f()).v as i32),
                    "darker" => {
                        let (c, f) = (col(a), a.f());
                        Out::I(b::darker(c, f).v as i32)
                    }
                    "lighter" => {
                        let (c, f) = (col(a), a.f());
                        Out::I(b::lighter(c, f).v as i32)
                    }
                    "tint" => {
                        let (c, o) = (col(a), col(a));
                        Out::I(b::tint(c, o).v as i32)
                    }
                    "alpha" => {
                        let (c, f) = (col(a), a.f());
                        Out::I(b::alpha(c, f).v as i32)
                    }
                    _ => {
                        let (c, w) = (col(a), a.n() as i32);
                        Out::D(b::color_channel(c, w) as f64)
                    }
                };
                match &out {
                    Out::S(s) => {
                        self.r.i(s.len() as i32);
                        self.r.bytes(s.as_bytes());
                    }
                    Out::I(v) => self.r.i(*v),
                    Out::D(v) => {
                        let bits = if v.is_nan() { 0x7FF8_0000_0000_0000u64 } else { v.to_bits() };
                        self.r.u32(bits as u32);
                        self.r.u32((bits >> 32) as u32);
                    }
                    Out::L(l) => {
                        self.r.i(l.len() as i32);
                        for s in l {
                            self.r.i(s.len() as i32);
                            self.r.bytes(s.as_bytes());
                        }
                    }
                }
                if self.trace {
                    let text = match &out {
                        Out::S(s) => format!("s {}", s.bytes().map(|b| format!("{b:02x}")).collect::<String>()),
                        Out::I(v) => format!("i {v}"),
                        Out::D(v) => format!("d {:016x}", if v.is_nan() { 0x7FF8_0000_0000_0000u64 } else { v.to_bits() }),
                        Out::L(l) => format!("l {}", l.iter().map(|s| s.bytes().map(|b| format!("{b:02x}")).collect::<String>()).collect::<Vec<_>>().join(",")),
                    };
                    eprintln!("check: bi {name} = {text}");
                }
            }
            "ease" => {
                // a curve walked from before 0 to past 1: its type, amplitude, period, overshoot,
                // how many steps, then its points
                let ty = a.n() as i32;
                let (amp, period, over) = (a.f(), a.f(), a.f());
                let (steps, count) = (a.n(), a.n());
                let pts: Vec<f32> = (0..count).map(|_| a.f()).collect();
                let curve = rdil_ui::easing::EasingCurve { kind: rdil_ui::easing::Easing::from_number(ty), amplitude: amp, period, overshoot: over, points: Box::leak(pts.into_boxed_slice()) };
                for q in -2..=steps + 2 {
                    self.r.f(rdil_ui::easing::ease(&curve, q as f32 / steps as f32));
                }
                if self.trace {
                    let e = |t: f32| rdil_ui::easing::ease(&curve, t).to_bits();
                    eprintln!("check: flick ease {ty} {:08x} {:08x} {:08x}", e(0.25), e(0.5), e(0.8125));
                }
            }
            "tset" => {
                let i = a.n() as usize;
                let field = a.s().to_string();
                let v = a.n() as i32;
                if let Some(m) = self.touches.get(i).and_then(|&it| self.cx.tree.touch_area_mut(it)) {
                    match field.as_str() {
                        "mouse" => m.mouse_enabled = v != 0,
                        "max" => m.maximum_touch_points = v,
                        _ => {}
                    }
                }
            }
            "dattach" => {
                let it = self.at(a.n());
                let (hx, hy) = (a.f(), a.f());
                let (ty, supported, proposed) = (a.n() as i32, a.n() as i32, a.n() as i32);
                let keys = csv(a.s());
                if let Some(it) = it.filter(|&it| self.cx.tree.drag_attached_of(it).is_none()) {
                    let d = self.cx.tree.drag_attached(it);
                    (d.hot_x, d.hot_y, d.drag_type, d.supported_actions, d.proposed_action, d.keys) = (hx, hy, ty, supported, proposed, keys);
                    d.on_drag_finished = Some(Fire { owner: 5, index: self.drags.len() as u32 });
                    if ty == 1 {
                        d.mime_data.push(("text/plain".to_string(), "hello".to_string()));
                        d.urls.push("file:///C:/a%20b.txt".to_string());
                    }
                    self.drags.push(it);
                }
            }
            "daim" => {
                // the hot spot put where it is held `d` from a DropArea's corner
                let it = self.at(a.n());
                let (area, dx, dy) = (a.n(), a.f(), a.f());
                if let Some(it) = it.filter(|&it| self.cx.tree.drag_attached_of(it).is_some()) {
                    let (to, f) = (self.aimed(area, dx, dy), self.cx.tree.frame(it));
                    let d = self.cx.tree.drag_attached(it);
                    (d.hot_x, d.hot_y) = (to.x - f.x, to.y - f.y);
                }
            }
            "dactive" | "ddrop" | "dcancel" => {
                let it = self.at(a.n());
                let on = a.n() != 0;
                if let Some(it) = it.filter(|&it| self.cx.tree.drag_attached_of(it).is_some()) {
                    match name {
                        "dactive" => self.cx.tree.drag_set_active(it, on),
                        "ddrop" => self.cx.tree.drag_drop(it),
                        _ => self.cx.tree.drag_cancel(it),
                    }
                }
            }
            "dropset" => {
                let i = a.n() as usize;
                let (field, v) = (a.s().to_string(), a.s().to_string());
                if let Some(&(it, _)) = self.drops.get(i) {
                    match field.as_str() {
                        "keys" => {
                            if let Some(area) = self.cx.tree.drop_area_mut(it) {
                                area.accept_keys = csv(&v);
                            }
                        }
                        "say" => self.drops[i].1 = v.parse().unwrap_or(0),
                        _ => {}
                    }
                }
            }
            "ext" => {
                let what = a.s().to_string();
                match what.as_str() {
                    "leave" => self.cx.tree.external_drag_leave(),
                    "actions" => {
                        let (supported, mods) = (a.n() as i32, a.n() as i32);
                        self.cx.tree.external_drag_actions(supported, mods);
                    }
                    _ => {
                        let (area, dx, dy) = (a.n(), a.f(), a.f());
                        let to = self.aimed(area, dx, dy);
                        match what.as_str() {
                            "enter" => self.cx.tree.external_drag_enter(to),
                            "move" => self.cx.tree.external_drag_move(to),
                            "over" => {
                                let takes = self.cx.tree.external_drag_over(to);
                                let action = self.cx.tree.external_drag_action();
                                self.r.i(takes as i32);
                                self.r.i(action);
                                if self.trace {
                                    eprintln!("check: flick over {} {}", takes as i32, action);
                                }
                            }
                            "drop" => {
                                let nfiles = a.n();
                                let text = a.s().to_string();
                                let files: Vec<String> = (0..nfiles).map(|q| format!("C:/file{q}")).collect();
                                let took = self.cx.tree.external_drag_drop(to, &files, if text == "-" { "" } else { &text });
                                let action = self.cx.tree.external_drag_action();
                                self.r.i(took as i32);
                                self.r.i(action);
                                if self.trace {
                                    eprintln!("check: flick drop {} {}", took as i32, action);
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            "pullmode" => {
                self.pull_mode = a.n() as i32;
                for i in 0..self.flicks.len() {
                    if let Some(f) = self.cx.tree.flickable_mut(self.flicks[i]) {
                        f.pull_look.mode = self.pull_mode;
                    }
                }
            }
            "ftick" => {
                // one tick of the tree on a frame's clock, then how every Flickable stands
                let Some(root) = self.at(a.n()) else { return };
                let (w, h, scale, dt, time) = (a.f(), a.f(), a.f(), a.f(), a.f() as f64);
                let c = Ctx { scale, dt, bounds: Rect::new(0.0, 0.0, w, h), time, ..Ctx::default() };
                self.tick(root, &c);
                let mut state = String::new();
                for i in 0..self.drops.len() {
                    let Some(d) = self.cx.tree.drop_area(self.drops[i].0) else { continue };
                    let flags = d.contains_drag() as i32 | (d.refused() as i32) << 1;
                    let v = [flags, d.verdict(), d.supported_actions(), d.proposed_action()];
                    for q in v {
                        self.r.i(q);
                    }
                    state.push_str(&format!(" d{flags:x}:{},{},{}", v[1], v[2], v[3]));
                }
                if !self.drops.is_empty() || !self.drags.is_empty() {
                    let t = &self.cx.tree;
                    let (held, flags) = (t.drag_position(), t.drag_active() as i32 | (t.external_drag_active() as i32) << 1);
                    self.r.i(flags);
                    self.r.f(held.x);
                    self.r.f(held.y);
                    self.r.i(self.tfired.len() as i32);
                    state.push_str(&format!(" D{flags}@{:08x},{:08x} |", held.x.to_bits(), held.y.to_bits()));
                    for i in 0..self.tfired.len() {
                        self.r.i(self.tfired[i]);
                        state.push_str(&format!(" {}", self.tfired[i]));
                    }
                    for i in 0..self.tfired_args.len() {
                        self.r.f(self.tfired_args[i]);
                        state.push_str(&format!(" {:08x}", self.tfired_args[i].to_bits()));
                    }
                }
                for i in 0..self.flicks.len() {
                    let Some(f) = self.cx.tree.flickable(self.flicks[i]) else { continue };
                    let flags = f.moving_h() as i32 | (f.moving_v() as i32) << 1 | (f.flicking_h() as i32) << 2 | (f.flicking_v() as i32) << 3 | (f.dragging_h() as i32) << 4 | (f.dragging_v() as i32) << 5 | (f.at_x_beginning() as i32) << 6 | (f.at_x_end() as i32) << 7 | (f.at_y_beginning() as i32) << 8 | (f.at_y_end() as i32) << 9 | (f.can_flick_h() as i32) << 10 | (f.can_flick_v() as i32) << 11;
                    let (cs, vp) = (f.content_size(), f.viewport());
                    let v = [f.content_x(), f.content_y(), f.horizontal_velocity(), f.vertical_velocity(), f.scroll_serial(), cs.w, cs.h, vp.x, vp.y, vp.w, vp.h, f.pull_px(), f.pull_spin(), f.visible_x_position(), f.visible_width_ratio(), f.visible_y_position(), f.visible_height_ratio()];
                    let count = f.refresh_count();
                    self.r.i(flags);
                    self.r.i(count);
                    for q in v {
                        self.r.f(q);
                    }
                    state.push_str(&format!(" f{flags:03x}/{count}@{:08x},{:08x} v{:08x},{:08x} s{:08x} c{:08x},{:08x} p{:08x}", v[0].to_bits(), v[1].to_bits(), v[2].to_bits(), v[3].to_bits(), v[4].to_bits(), v[5].to_bits(), v[6].to_bits(), v[11].to_bits()));
                }
                for i in 0..self.bars.len() {
                    let bar = self.bars[i];
                    let t = &self.cx.tree;
                    let Some(b) = t.scroll_bar(bar) else { continue };
                    let flags = t.bar_active(bar) as i32 | (t.bar_pressed(bar) as i32) << 1 | (b.hovered() as i32) << 2 | (b.vertical() as i32) << 3;
                    let fr = t.frame(bar);
                    let v = [b.shown(), t.bar_size(bar), t.bar_position(bar), fr.x, fr.y, fr.w, fr.h];
                    self.r.i(flags);
                    for q in v {
                        self.r.f(q);
                    }
                    state.push_str(&format!(" b{flags:x}:{:08x},{:08x},{:08x}@{:08x},{:08x},{:08x},{:08x}", v[0].to_bits(), v[1].to_bits(), v[2].to_bits(), v[3].to_bits(), v[4].to_bits(), v[5].to_bits(), v[6].to_bits()));
                }
                if self.trace {
                    eprintln!("check: flick |{state}");
                }
            }
            "awheel" => {
                // a wheel aimed at the middle of an item
                let it = self.at(a.n());
                let (dx, dy, time) = (a.f(), a.f(), a.f() as f64);
                if let Some(it) = it {
                    let fr = self.cx.tree.frame(it);
                    self.cx.tree.wheel(fr.x + fr.w * 0.5, fr.y + fr.h * 0.5, dx, dy, time);
                }
            }
            "pinchh" => {
                // a PinchHandler: its point counts, its target (-1 none), its scale limits
                let it = self.at(a.n());
                let base = self.handlers.len() as u32 * 16;
                let fire = |k: u32| Some(Fire { owner: 1, index: base + k });
                let mut p = PinchHandler::default();
                (p.minimum_point_count, p.maximum_point_count) = (a.n() as i32, a.n() as i32);
                let target = a.n();
                p.target = if target >= 0 { self.at(target) } else { None };
                (p.minimum_scale, p.maximum_scale, p.minimum_rotation, p.maximum_rotation) = (a.f(), a.f(), a.f(), a.f());
                (p.on_active_changed, p.on_updated, p.on_target_moved) = (fire(0), fire(1), fire(2));
                let target = p.target;
                if let Some(it) = it {
                    let h = self.cx.tree.attach_handler(it, Handler::pinch(p));
                    self.handlers.push(('p', h, target));
                }
            }
            "aset" => {
                // a MouseArea's own: the item, the field, the value
                let it = self.at(a.n());
                let field = a.s().to_string();
                let v = a.f();
                let Some(it) = it else { return };
                let target = if v >= 0.0 { self.at(v as i64) } else { None };
                let Some(ai) = self.areas.iter().position(|x| x.1 == it) else { return };
                if field == "refuse" {
                    self.areas[ai].2 = v as u32;
                    return;
                }
                if field == "filter" {
                    *self.cx.tree.drag_filter_children(it) = v != 0.0;
                    return;
                }
                if field == "target" {
                    let hi = self.areas[ai].0;
                    self.handlers[hi].2 = target;
                }
                let Some(m) = self.cx.tree.mouse_area_mut(it) else { return };
                match field.as_str() {
                    "hover" => m.hover_enabled = v != 0.0,
                    "buttons" => m.accepted_buttons = v as u8,
                    "prevent" => m.prevent_stealing = v != 0.0,
                    "keep" => m.keep_axis = v as i32,
                    "propagate" => m.propagate_composed_events = v != 0.0,
                    "hold" => m.press_and_hold_interval = v,
                    "target" => m.drag_target = target,
                    "axis" => m.drag_axis = v as i32,
                    "minx" => m.drag_min_x = v,
                    "maxx" => m.drag_max_x = v,
                    "threshold" => m.drag_threshold_px = v,
                    "smoothed" => m.drag_smoothed = v != 0.0,
                    "cursor" => m.cursor_shape = v as i32,
                    _ => {}
                }
            }
            "hset" => {
                let i = a.n() as usize;
                let field = a.s().to_string();
                let v = a.f();
                // (not a MouseArea's: its handler is its own business, in DIL a private member)
                if let Some(h) = self.handlers.get(i).filter(|x| x.0 != 'a').and_then(|&(_, h, _)| self.cx.tree.handler_mut(h)) {
                    match field.as_str() {
                        "enabled" => h.enabled = v != 0.0,
                        "margin" => h.margin = v,
                        "cursor" => h.cursor_shape = v as i32,
                        _ => {}
                    }
                }
            }
            "press" | "pmove" | "prelease" | "mpress" | "mmove" | "mrelease" => {
                let (id, x, y, time) = (a.n() as i32, a.f(), a.f(), a.f() as f64);
                let kind = match name {
                    "press" | "mpress" => InputKind::Press,
                    "pmove" | "mmove" => InputKind::Move,
                    _ => InputKind::Release,
                };
                let device = if name.starts_with('m') { PointerDevice::Mouse } else { PointerDevice::Touch };
                self.cx.tree.push_input(InputEvent { kind, device, id, x, y, time, ..InputEvent::default() });
            }
            "apress" | "amove" | "arelease" => {
                // the same, aimed: at the middle of an item's frame, plus an offset
                let id = a.n() as i32;
                let it = self.at(a.n());
                let (dx, dy, time) = (a.f(), a.f(), a.f() as f64);
                let fr = it.map_or(Rect::default(), |it| self.cx.tree.frame(it));
                let (x, y) = (if it.is_some() { fr.x + fr.w * 0.5 } else { 0.0 } + dx, if it.is_some() { fr.y + fr.h * 0.5 } else { 0.0 } + dy);
                let kind = match name {
                    "apress" => InputKind::Press,
                    "amove" => InputKind::Move,
                    _ => InputKind::Release,
                };
                let device = if id == 2 { PointerDevice::Mouse } else { PointerDevice::Touch };
                self.cx.tree.push_input(InputEvent { kind, device, id, x, y, time, ..InputEvent::default() });
            }
            "pcancel" => {
                let time = a.f() as f64;
                self.cx.tree.cancel_input(time);
            }
            "hover" => {
                let (x, y, time) = (a.f(), a.f(), a.f() as f64);
                self.cx.tree.hover(x, y, time);
            }
            "leave" => {
                let time = a.f() as f64;
                self.cx.tree.leave(time);
            }
            "mods" => {
                let m = a.n() as i32;
                self.cx.tree.set_held_modifiers(m);
            }
            "wheel" => {
                let (x, y, dx, dy, time) = (a.f(), a.f(), a.f(), a.f(), a.f() as f64);
                self.cx.tree.wheel(x, y, dx, dy, time);
            }
            "route" => {
                // the events pushed since the last one, through the tree: what fired, in
                // order, and how each handler stands
                let Some(root) = self.at(a.n()) else { return };
                let (w, h, scale, time) = (a.f(), a.f(), a.f(), a.f() as f64);
                let c = Ctx { scale, bounds: Rect::new(0.0, 0.0, w, h), time, ..Ctx::default() };
                let mut fired: Vec<i32> = Vec::new();
                let mut fired_args: Vec<f32> = Vec::new();
                let areas = self.areas.clone();
                let keysets = self.keysets.clone();
                let drops = self.drops.clone();
                route_input(&mut self.cx, &c, root, &mut |cx, f, args| {
                    if f.owner == 2 {
                        // a Keys handler: what it is, the key, and its say on `accepted`
                        fired.push(100000 + f.index as i32);
                        if let rdil_ui::Args::Key(ev) = args {
                            fired.push(ev.key);
                            if (keysets[(f.index / 16) as usize].1 >> (f.index % 16)) & 1 != 0 {
                                ev.accepted = !ev.accepted;
                            }
                        }
                        return;
                    }
                    if f.owner == 3 {
                        fired.push(200000 + f.index as i32);
                        return;
                    }
                    if drop_fire(cx, f, args, &drops, &mut fired, &mut fired_args) {
                        return;
                    }
                    fired.push(f.index as i32);
                    match *args {
                        rdil_ui::Args::Wheel { dx, dy, x, y } => fired_args.extend([dx, dy, x, y]),
                        rdil_ui::Args::Mouse { x, y, button } => {
                            fired_args.extend([x, y, button as f32]);
                            // a handler that says `accepted = false`
                            if let Some(&(_, it, refuse)) = areas.iter().find(|a| a.0 == (f.index / 16) as usize)
                                && (refuse >> (f.index % 16)) & 1 != 0
                                && let Some(m) = cx.tree.mouse_area_mut(it)
                            {
                                m.accepted = false;
                            }
                        }
                        _ => {}
                    }
                });
                // how the keys fared, and where the focus is
                let mut keys_said = String::new();
                let results = self.cx.tree.key_results().to_vec();
                for kr in results {
                    self.r.i(kr.key);
                    self.r.i(kr.press as i32 | (kr.accepted as i32) << 1);
                    keys_said.push_str(match (kr.accepted, kr.press) {
                        (true, true) => " K",
                        (true, false) => " k",
                        (false, true) => " N",
                        (false, false) => " n",
                    });
                }
                let active = self.cx.tree.active_focus_item(root);
                let mut active_at = -1;
                for q in 0..self.items.len() {
                    let it = self.items[q];
                    if Some(it) == active {
                        active_at = q as i32;
                    }
                    let v = self.cx.tree.has_focus(it) as i32 | (self.cx.tree.active_focus(it) as i32) << 1;
                    self.r.i(v);
                }
                let (wants, arrival) = (self.cx.tree.wants_keys(), self.cx.tree.focus_arrival());
                self.r.i(active_at);
                self.r.i(wants as i32);
                self.r.i(arrival);
                if self.trace {
                    eprintln!("check: keys{keys_said} | active {active_at} wants {} arrival {arrival}", wants as i32);
                }
                self.r.i(fired.len() as i32);
                for &v in &fired {
                    self.r.i(v);
                }
                for &v in &fired_args {
                    self.r.f(v);
                }
                let cursor = self.cx.tree.cursor_shape();
                self.r.i(cursor);
                let mut state = String::new();
                for &(kind, h, target) in &self.handlers {
                    let t = &self.cx.tree;
                    match kind {
                        't' => {
                            let (pressed, count) = t.tap_handler(h).map_or((false, 0), |x| (x.pressed(), x.tap_count()));
                            self.r.i(pressed as i32);
                            self.r.i(count);
                            state.push_str(&format!(" t{}/{count}", pressed as i32));
                        }
                        'h' => {
                            let (on, px, py) = t.hover_handler(h).map_or((false, 0.0, 0.0), |x| (x.hovered(), x.point_x(), x.point_y()));
                            self.r.i(on as i32);
                            self.r.f(px);
                            self.r.f(py);
                            state.push_str(&format!(" h{}@{:08x},{:08x}", on as i32, px.to_bits(), py.to_bits()));
                        }
                        'a' => {
                            let Some(it) = t.handler(h).and_then(|hd| hd.parent) else { continue };
                            let Some(m) = t.mouse_area(it) else { continue };
                            let flags = m.pressed() as i32 | (m.contains_mouse() as i32) << 1 | (m.hovered() as i32) << 2 | (m.contains_press() as i32) << 3 | (m.drag_active() as i32) << 4 | (m.accepted as i32) << 5;
                            let (tx, ty) = target.and_then(|it| t.get(it)).map_or((0.0, 0.0), |n| (n.x, n.y));
                            let v = [t.mouse_x(it), t.mouse_y(it), m.velocity_x(), m.velocity_y(), tx, ty];
                            let buttons = m.pressed_buttons();
                            self.r.i(flags);
                            self.r.i(buttons);
                            for q in v {
                                self.r.f(q);
                            }
                            state.push_str(&format!(" a{flags:02x}/{buttons}@{:08x},{:08x}:{:08x},{:08x}:{:08x},{:08x}", v[0].to_bits(), v[1].to_bits(), v[2].to_bits(), v[3].to_bits(), v[4].to_bits(), v[5].to_bits()));
                        }
                        'p' => {
                            let Some(q) = t.pinch_handler(h) else { continue };
                            let tn = target.and_then(|it| t.get(it));
                            let v = [q.scale(), q.active_scale(), q.rotation(), q.active_rotation(), q.translation_x(), q.translation_y(), q.centroid_x(), q.centroid_y(), tn.map_or(0.0, |n| n.x), tn.map_or(0.0, |n| n.y), tn.map_or(0.0, |n| n.scale), tn.map_or(0.0, |n| n.rotation)];
                            let (active, count) = (q.active(), q.point_count());
                            self.r.i(active as i32);
                            self.r.i(count);
                            for w in v {
                                self.r.f(w);
                            }
                            state.push_str(&format!(" p{}/{count}:{:08x},{:08x}:{:08x},{:08x}:{:08x},{:08x}:{:08x},{:08x}", active as i32, v[0].to_bits(), v[2].to_bits(), v[4].to_bits(), v[5].to_bits(), v[8].to_bits(), v[9].to_bits(), v[10].to_bits(), v[11].to_bits()));
                        }
                        'w' => {
                            let rot = t.wheel_handler(h).map_or(0.0, |x| x.rotation());
                            self.r.f(rot);
                            state.push_str(&format!(" w{:08x}", rot.to_bits()));
                        }
                        _ => {
                            let Some(x) = t.drag_handler(h) else { continue };
                            let (cen, press) = (t.drag_centroid(h), t.drag_press(h));
                            let (tx, ty) = target.and_then(|it| t.get(it)).map_or((0.0, 0.0), |n| (n.x, n.y));
                            let v = [x.translation_x(), x.translation_y(), x.active_translation_x(), x.active_translation_y(), cen.x, cen.y, press.x, press.y, x.velocity_x(), x.velocity_y(), tx, ty];
                            let active = x.active();
                            self.r.i(active as i32);
                            for q in v {
                                self.r.f(q);
                            }
                            state.push_str(&format!(" d{}:{:08x},{:08x}:{:08x},{:08x}:{:08x},{:08x}:{:08x},{:08x}", active as i32, v[0].to_bits(), v[1].to_bits(), v[4].to_bits(), v[5].to_bits(), v[8].to_bits(), v[9].to_bits(), v[10].to_bits(), v[11].to_bits()));
                        }
                    }
                }
                if self.trace {
                    let mut line = String::from("check: fired");
                    for v in &fired {
                        line.push_str(&format!(" {v}"));
                    }
                    for v in &fired_args {
                        line.push_str(&format!(" {:08x}", v.to_bits()));
                    }
                    eprintln!("{line} | cursor {cursor} |{state}");
                }
            }
            "budget" => pictures::set_image_cache_budget(a.n() as usize),
            "cache" => {
                self.r.u32(pictures::image_cache_bytes() as u32);
                self.r.i(pictures::image_cache_pictures() as i32);
                if self.trace {
                    eprintln!("check: cache {} bytes {} pictures", pictures::image_cache_bytes(), pictures::image_cache_pictures());
                }
            }
            "link" => {
                let it = self.at(a.n());
                let (x, y) = (a.f(), a.f());
                let Some(it) = it.filter(|&it| self.cx.tree.text(it).is_some()) else { return };
                let l = self.cx.tree.text_link_at(it, x, y).unwrap_or("").to_string();
                self.r.i(l.len() as i32);
                self.r.bytes(l.as_bytes());
                if self.trace {
                    eprintln!("check: link '{l}'");
                }
            }
            "c" => {
                let it = self.at(a.n());
                let field = a.s().to_string();
                let Some(p) = it.and_then(|it| self.panel(it)) else { return };
                match field.as_str() {
                    "color" => p.color = Color::new(a.n() as u32),
                    "border_color" => p.border_color = Color::new(a.n() as u32),
                    _ => {
                        let v = a.f();
                        match field.as_str() {
                            "radius" => p.radius = v,
                            "border" => p.border = v,
                            "border_aligned" => p.border_aligned = v != 0.0,
                            "radius_tl" => p.radius_tl = v,
                            "radius_tr" => p.radius_tr = v,
                            "radius_br" => p.radius_br = v,
                            "radius_bl" => p.radius_bl = v,
                            "border_l" => p.border_l = v,
                            "border_t" => p.border_t = v,
                            "border_r" => p.border_r = v,
                            "border_b" => p.border_b = v,
                            _ => {}
                        }
                    }
                }
            }
            "grad" => {
                let it = self.at(a.n());
                let angle = a.f();
                let count = a.n();
                let stops: Vec<GradientStopDef> = (0..count.max(0)).map(|_| GradientStopDef { at: a.f(), color: Color::new(a.n() as u32) }).collect();
                if let Some(p) = it.and_then(|it| self.panel(it)) {
                    p.gradient = if count <= 0 { None } else { Some(Box::new(GradientDef { stops, angle })) };
                }
            }
            "origin" => {
                let it = self.at(a.n());
                let o = match a.n() {
                    0 => TransformOrigin::TopLeft,
                    1 => TransformOrigin::Top,
                    2 => TransformOrigin::TopRight,
                    3 => TransformOrigin::Left,
                    5 => TransformOrigin::Right,
                    6 => TransformOrigin::BottomLeft,
                    7 => TransformOrigin::Bottom,
                    8 => TransformOrigin::BottomRight,
                    _ => TransformOrigin::Center,
                };
                if let Some(n) = it.and_then(|it| self.cx.tree.get_mut(it)) {
                    n.transform_origin = o;
                }
            }
            "xf" => {
                let it = self.at(a.n());
                let kind = a.s().to_string();
                let Some(n) = it.and_then(|it| self.cx.tree.get_mut(it)) else { return };
                let step = match kind.as_str() {
                    "clear" => {
                        n.transform = None;
                        return;
                    }
                    "rot" => TransformStep::Rotation { ox: a.f(), oy: a.f(), angle: a.f(), axis: [0.0, 0.0, a.f()] },
                    "scale" => TransformStep::Scale { ox: a.f(), oy: a.f(), sx: a.f(), sy: a.f() },
                    _ => TransformStep::Translate { dx: a.f(), dy: a.f() },
                };
                n.transform.get_or_insert_with(Box::default).push(step);
            }
            "static" => {
                if let Some(it) = self.at(a.n()) {
                    self.cx.tree.set_static_paint(it);
                }
            }
            "repaint_all" => self.cx.tree.repaint_all(),
            "invalidate" => self.cx.tree.invalidate_paint_caches(),
            "paint_caching" => self.cx.tree.set_paint_caching(a.n() != 0),
            "dynamic" => self.cx.tree.set_dynamic_paint_caching(a.n() != 0),
            "paint_check" => self.cx.tree.set_paint_check(a.n() != 0),
            "render" => {
                let root = self.at(a.n());
                let (w, h, s) = (a.f(), a.f(), a.f());
                let c = Ctx { scale: s, bounds: Rect::new(0.0, 0.0, w, h), ..Ctx::default() };
                // the host's frame count: it runs on across scripts, as the pictures do
                let serial = FRAMES.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                self.cx.tree.set_frame_serial(serial);
                font::set_frame_scale(s);
                self.dl.begin(ClipRect::new(0.0, 0.0, w, h));
                self.cx.tree.clear_paint_mismatches();
                if let Some(root) = root {
                    Tree::render(&mut self.cx, root, &c, &mut self.dl, &mut |_, _, _| {});
                }
                for v in self.dl.vertices() {
                    for x in [v.pos.x, v.pos.y, v.uv.x, v.uv.y] {
                        self.r.f(x);
                    }
                    self.r.u32(v.col);
                }
                for &i in self.dl.indices() {
                    self.r.u32(i);
                }
                for k in self.dl.commands() {
                    for x in [k.clip.x0, k.clip.y0, k.clip.x1, k.clip.y1] {
                        self.r.f(x);
                    }
                    self.r.u32(k.tex);
                    self.r.u32(k.idx_offset);
                    self.r.u32(k.elem_count);
                }
                let pc = self.cx.tree.paint_cache_counters();
                for x in [pc.replayed, pc.recorded, pc.culled, pc.miss_stamp, pc.miss_context, pc.miss_watch, pc.epochs] {
                    self.r.u32(x as u32);
                }
                self.r.i(self.cx.tree.paint_mismatches().len() as i32);
                if self.trace && std::env::var("UI_VERTS").is_ok() {
                    // as bits: the two runtimes print a float differently
                    for v in self.dl.vertices() {
                        eprintln!("v {:08x} {:08x} {:08x} {:08x} {:08x}  ({} {})", v.pos.x.to_bits(), v.pos.y.to_bits(), v.uv.x.to_bits(), v.uv.y.to_bits(), v.col, v.pos.x, v.pos.y);
                    }
                    for k in self.dl.commands() {
                        eprintln!("cmd clip {:08x} {:08x} {:08x} {:08x} tex {} at {} count {}", k.clip.x0.to_bits(), k.clip.y0.to_bits(), k.clip.x1.to_bits(), k.clip.y1.to_bits(), k.tex, k.idx_offset, k.elem_count);
                    }
                }
                if self.trace {
                    eprintln!("render: hash {:016x}", self.r.h);
                }
                if self.trace {
                    eprintln!("render: {} vertices {} indices {} commands | replayed {} recorded {} culled {} miss {} {} {} | bad {}", self.dl.vertices().len(), self.dl.indices().len(), self.dl.commands().len(), pc.replayed, pc.recorded, pc.culled, pc.miss_stamp, pc.miss_context, pc.miss_watch, self.cx.tree.paint_mismatches().len());
                }
            }
            "relayout" | "rearrange" | "repaint" => {
                if let Some(it) = self.at(a.n()) {
                    match name {
                        "relayout" => self.cx.tree.relayout(it),
                        "rearrange" => self.cx.tree.rearrange(it),
                        _ => self.cx.tree.repaint(it),
                    }
                }
            }
            "relayout_all" => self.cx.tree.relayout_all(),
            "incremental" => self.cx.tree.set_incremental_layout(a.n() != 0),
            "layout" | "arrange" => {
                let root = self.at(a.n());
                let (w, h, s) = (a.f(), a.f(), a.f());
                if let Some(root) = root {
                    self.pass(root, w, h, s, name == "arrange");
                }
            }
            "check" => {
                let root = self.at(a.n());
                let (w, h, s) = (a.f(), a.f(), a.f());
                self.cx.tree.clear_layout_mismatches();
                self.cx.tree.layout_check_begin();
                if let Some(root) = root {
                    self.pass(root, w, h, s, false);
                }
                self.cx.tree.layout_check_end();
                self.r.i(self.cx.tree.layout_mismatches().len() as i32);
                if self.trace {
                    eprintln!("check: {} mismatches", self.cx.tree.layout_mismatches().len());
                }
            }
            "implicit" => {
                if let Some(it) = self.at(a.n()) {
                    let s = self.cx.tree.implicit_size(it, &Ctx::default());
                    self.r.f(s.w);
                    self.r.f(s.h);
                }
            }
            "dump" => {
                for i in 0..self.items.len() {
                    let Some(n) = self.cx.tree.get(self.items[i]) else { continue };
                    let (fr, m, stamp) = (n.frame, n.measured(), n.paint_stamp());
                    let (mir, marked) = (n.mirrored(), n.layout_marked());
                    for v in [fr.x, fr.y, fr.w, fr.h, m.w, m.h] {
                        self.r.f(v);
                    }
                    self.r.i(mir as i32);
                    self.r.i(marked as i32);
                    self.r.f(self.cx.tree.baseline(self.items[i]));
                    if self.cx.tree.image(self.items[i]).is_some() {
                        let it = self.items[i];
                        let status = self.cx.tree.image_status(it);
                        let natural = self.cx.tree.image_natural_size(it);
                        let (pw, ph) = self.cx.tree.image(it).map_or((0.0, 0.0), |im| (im.painted_width(), im.painted_height()));
                        self.r.i(status as i32);
                        for v in [natural.w, natural.h, pw, ph] {
                            self.r.f(v);
                        }
                        if self.cx.tree.image(it).is_some_and(|im| im.animated.is_some()) {
                            let frames = self.cx.tree.image_frame_count(it);
                            let at = self.cx.tree.image(it).and_then(|im| im.animated.as_ref()).map_or(0, |an| an.current_frame());
                            self.r.i(frames);
                            self.r.i(at);
                            if self.trace {
                                eprintln!("check: animation {i} frames {frames} at {at}");
                            }
                        }
                        if self.trace {
                            eprintln!("check: image {i} status {} natural {} {}", status as i32, natural.w, natural.h);
                        }
                    }
                    if let Some(t) = self.cx.tree.text(self.items[i]) {
                        self.r.f(t.content_width());
                        self.r.f(t.content_height());
                        self.r.i(t.line_count());
                        self.r.i(t.truncated() as i32);
                        if self.trace {
                            eprintln!("check: text {i} lines {} truncated {}", t.line_count(), t.truncated() as i32);
                        }
                    }
                    // whether anything marked its drawing since the last dump
                    self.r.i((stamp != self.stamps[i]) as i32);
                    if self.trace {
                        eprintln!("{i}: {} {} {} {} | {} {} | m{} d{} p{}", fr.x, fr.y, fr.w, fr.h, m.w, m.h, mir as i32, marked as i32, (stamp != self.stamps[i]) as i32);
                    }
                    self.stamps[i] = stamp;
                }
                if self.trace {
                    eprintln!("check: dump hash {:016x}", self.r.h);
                }
            }
            other => {
                eprintln!("unknown op {other}");
                std::process::exit(2);
            }
        }
    }
}

fn main() {
    pictures::add_image_provider("probe", probe_pixels);
    pictures::add_image_sized_provider("sized", probe_sized);
    // the null GPU, ready: textures numbered from 1, as ui_run.cpp's are
    rdil_render::gpu::init();
    // the faces a Text draws with, the same files as the C++ runner
    {
        let dir = format!("{}\\Fonts\\", std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".to_string()));
        let regular = font::load_file(&format!("{dir}arial.ttf"));
        font::register_face("Arial", 400, false, regular);
        font::register_face("Arial", 700, false, font::load_file(&format!("{dir}arialbd.ttf")));
        font::register_face("Arial", 400, true, font::load_file(&format!("{dir}ariali.ttf")));
        font::register_face("Georgia", 400, false, font::load_file(&format!("{dir}georgia.ttf")));
        font::set_default(regular, 16.0);
        font::set_default_family("Arial");
    }
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    let trace = std::env::var("UI_DETAIL").is_ok();
    for path in stdin.lock().lines() {
        let path = path.unwrap_or_default();
        let path = path.trim_end_matches('\r').trim_start_matches('\u{feff}').to_string();
        if path.is_empty() {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            let _ = writeln!(out, "{path} unreadable");
            continue;
        };
        pictures::set_image_cache_budget(64 << 20);
        let mut r = Run { cx: Cx::manual(), handlers: Vec::new(), areas: Vec::new(), keysets: Vec::new(), shortcuts: Vec::new(), flicks: Vec::new(), bars: Vec::new(), drops: Vec::new(), drags: Vec::new(), anims: Vec::new(), atime: 0.0, anis: Vec::new(), slots: [[0.0; 4]; 8], slot_aims: [[0.0; 4]; 8], trees: Vec::new(), touches: Vec::new(), tfired: Vec::new(), tfired_args: Vec::new(), pull_mode: 0, items: Vec::new(), stamps: Vec::new(), dl: DrawList::new(), r: Hash { h: 1469598103934665603, n: 0 }, trace };
        for line in text.lines() {
            let mut a = Args { it: line.split_whitespace() };
            let Some(name) = a.it.next() else { continue };
            if name.starts_with('#') {
                continue;
            }
            if trace {
                eprintln!("> {line}");
            }
            r.op(name, &mut a);
        }
        let _ = writeln!(out, "{path} R {}:{:016x}", r.r.n, r.r.h);
        let _ = out.flush();
    }
}
