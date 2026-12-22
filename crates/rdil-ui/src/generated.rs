//! What rdilc's generated code is written against, beside [`crate::Cx`] and the tree: the
//! pieces of dil.h a generated class leans on -- the wake marks, the dirty bits that mark
//! them, the write that says whether it changed anything, and string building as a
//! binding's `"taps {n}"` reads.
//!
//! A generated module starts with `use rdil_ui::generated::*;`.

pub use crate::cx::Cx;
pub use crate::screen;
pub use rdil_json as json;
pub use crate::icons::{self, VectorIcon, VectorOp, VectorPath};
pub use rdil_render::path::{Cap as IconCap, Join as IconJoin};
pub use crate::sortfilter;
pub use rdil_text::{collate, i18n};
pub use crate::image::{FillMode, TileMode};
pub use crate::flick::{Bounds, Direction, Flickable, PullLook};
pub use crate::pathview::{Movement, PathEntry, PathMark};
pub use crate::groupmodel::{self, GroupsHow};
pub use crate::treemodel::{TreeModel, TreeModelId};
pub use crate::treeproxy;
pub use crate::tablemodel::{TableModelId, table_model_name};
pub use crate::tableview::{Select, SelectionBehavior, SelectionMode, TableCall, TableKind};
pub use crate::listview::{GridFlow,Place, Position, Range, Snap, ViewCall, ViewProps};
pub use crate::scrollbar::{BarPolicy, ScrollBar};
pub use crate::drop::{DragAttached, DropArea};
pub use crate::easing::{Easing, EasingCurve, ease};
pub use crate::anim::{Anim, AnimColor, AnimReal, AnimSize, AnimSpec, AnimTree, AnimTreeColor, AnimTreeReal, AnimTreeSize, Behavior, TreeStep, premul_join, premul_split};
pub use crate::spring::{Reversing, Smoothed, Spring};
pub use crate::animation::{AnimId, AnimProp, AnimWhat, Animation, PropHow, PropertyAnimation, RotationDirection};
pub use crate::touch::{MultiPointTouchArea, TouchPoint};
pub use crate::item::tick;
pub use crate::timer::{Timer, tick_unreached};
pub use crate::focus::{Combo, KeyEvent, KeyNavigation, KeysAttached, Shortcut, Step};
pub use crate::input::{Args, DragHandler, Fire, Handler, HandlerId, HoverHandler, MouseArea, PinchHandler, TapHandler, TapPolicy, WheelHandler, route_input};
pub use crate::item::{AnchorLine, AnchorRef, AnchorTarget, Anchors, ItemId, Kind, LayoutAttached, LayoutEnv, Tree};
pub use crate::layouts::{Axis, BoxLayout, Flow, Grid, GridLayout, Positioner, StackLayout};
pub use crate::text::{Capitalization, Markup, Text, TextStyle};
pub use crate::textinput::{EchoMode, TextInput, WrapMode, clipboard_call};
pub use crate::validator::{DoubleValidator, IntValidator, Notation, Validator};
pub use rdil_text::rich::Run as RichRun;
pub use rdil_text::date;
pub use rdil_text::{locale_case, normalize};
/// The collation tailorings an app's glue registers (its `locales`).
pub use rdil_text::tables::coll as tailorings;
pub use rdil_regex as regex;
pub use rdil_regex::{Regex, RegexMatch};
pub use rdil_text::date::{CalendarDay, Date, WeekdayName};
pub use crate::values::{Align, Color, Constraints, Ctx, Rect, Size, SizeMode};
pub use crate::{Container, Image};
pub use rdil_core::bits::Bits;
pub use crate::reflect::{CallbackInfo, CompRef, ElementInfo, Listeners, PropInfo, Reflect, Reflected, SignalSink, TypeInfo, Value, ValueType};
pub use rdil_core::arena::Idx;
pub use rdil_core::entity::{EntityHost, Handle};
pub use rdil_render::draw::DrawList;
pub use rdil_render::font::{Elide, Wrap};
use std::cell::Cell;
pub use std::rc::Rc;

/// A `native type`'s value (D54): the app's own object, or none. Equal when it is the same
/// object, as DIL compares its pointers.
pub struct NativeRef<T>(pub Option<Rc<T>>);

impl<T> Clone for NativeRef<T> {
    fn clone(&self) -> Self {
        NativeRef(self.0.clone())
    }
}

impl<T> Default for NativeRef<T> {
    fn default() -> Self {
        NativeRef(None)
    }
}

impl<T> PartialEq for NativeRef<T> {
    fn eq(&self, o: &Self) -> bool {
        match (&self.0, &o.0) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
}

impl<T> std::fmt::Debug for NativeRef<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_some() { "object" } else { "null" })
    }
}

// What generated code reaches an element's fields through. A component's ids are of its
// own elements, alive as long as it is: one that is not is a bug in the generated code,
// and stops the program where DIL would have followed a dangling pointer.
impl Tree {
    /// The node: the fields every item has.
    pub fn n(&mut self, id: ItemId) -> &mut crate::Node {
        self.get_mut(id).expect("a generated component's element is alive")
    }
    /// The element's anchors, made the first time one is written.
    pub fn anchors(&mut self, id: ItemId) -> &mut Anchors {
        self.n(id).anchors.get_or_insert_with(Default::default)
    }
    /// Edges of `id` following lines of `to`: four bits an edge, from the left (left, right,
    /// hcenter, top, bottom, vcenter, baseline), 0 for none, else the line and one.
    #[inline(never)]
    pub fn wire_anchors(&mut self, id: ItemId, to: AnchorTarget, lines: u32) {
        use AnchorLine::{Baseline, Bottom, HCenter, Left, Right, Top, VCenter};
        let a = self.anchors(id);
        let edges = [&mut a.left, &mut a.right, &mut a.hcenter, &mut a.top, &mut a.bottom, &mut a.vcenter, &mut a.baseline];
        for (i, edge) in edges.into_iter().enumerate() {
            let n = (lines >> (4 * i)) & 15;
            if let Some(&line) = [Left, Right, HCenter, Top, Bottom, VCenter, Baseline].get((n as usize).wrapping_sub(1)) {
                *edge = AnchorRef { item: to, line };
            }
        }
    }
    /// An Item, a Rectangle, a StackLayout, as they come.
    #[inline(never)]
    pub fn create_item(&mut self) -> ItemId {
        self.create(Kind::Item(Container::default()))
    }
    #[inline(never)]
    pub fn create_rect(&mut self) -> ItemId {
        self.create(Kind::Rectangle(Container::default()))
    }
    #[inline(never)]
    pub fn create_stack(&mut self) -> ItemId {
        self.create(Kind::StackLayout(StackLayout::default()))
    }
    /// What it wrote of Layout.*, made the first time one is written.
    pub fn layout(&mut self, id: ItemId) -> &mut LayoutAttached {
        self.n(id).layout.get_or_insert_with(Default::default)
    }
    /// A container's box: its fill and border.
    pub fn panel(&mut self, id: ItemId) -> &mut crate::Panel {
        match &mut self.n(id).kind {
            Kind::Item(k) | Kind::Rectangle(k) | Kind::Image(k, _) | Kind::Flickable(k, _) | Kind::Shape(k, _) | Kind::Canvas(k, _) | Kind::Loader(k, _) | Kind::Custom(k, _) => &mut k.panel,
            Kind::VerticalLayout(b) | Kind::HorizontalLayout(b) => &mut b.panel,
            Kind::GridLayout(g) => &mut g.panel,
            Kind::Row(p) | Kind::Column(p) => &mut p.panel,
            Kind::Flow(f) => &mut f.pos.panel,
            Kind::Grid(g) => &mut g.pos.panel,
            Kind::StackLayout(s) => &mut s.panel,
            Kind::Text(_) | Kind::ScrollBar(_) | Kind::ShapePart(_) | Kind::TextInput(_) | Kind::Effect(_) | Kind::FontElem(_) => panic!("a Text has no box, nor has a ScrollBar"),
        }
    }
    /// What an Item, a Rectangle or an Image holds beside its box.
    pub fn ctr(&mut self, id: ItemId) -> &mut Container {
        match &mut self.n(id).kind {
            Kind::Item(k) | Kind::Rectangle(k) | Kind::Image(k, _) | Kind::Flickable(k, _) | Kind::Shape(k, _) | Kind::Canvas(k, _) | Kind::Loader(k, _) | Kind::Custom(k, _) => k,
            _ => panic!("not an Item, a Rectangle or an Image"),
        }
    }
    pub fn txt(&mut self, id: ItemId) -> &mut Text {
        self.text_mut(id).expect("a Text")
    }
    /// A handler element's own part, and what every handler has (`enabled`, `margin`).
    pub fn hnd(&mut self, h: HandlerId) -> &mut Handler {
        self.handler_mut(h).expect("a handler")
    }
    pub fn tap(&mut self, h: HandlerId) -> &mut TapHandler {
        match &mut self.hnd(h).what {
            crate::input::What::Tap(x) => x,
            _ => panic!("not a TapHandler"),
        }
    }
    pub fn drag(&mut self, h: HandlerId) -> &mut DragHandler {
        match &mut self.hnd(h).what {
            crate::input::What::Drag(x) => x,
            _ => panic!("not a DragHandler"),
        }
    }
    pub fn pinch(&mut self, h: HandlerId) -> &mut PinchHandler {
        match &mut self.hnd(h).what {
            crate::input::What::Pinch(x) => x,
            _ => panic!("not a PinchHandler"),
        }
    }
    pub fn wheelh(&mut self, h: HandlerId) -> &mut WheelHandler {
        match &mut self.hnd(h).what {
            crate::input::What::Wheel(x) => x,
            _ => panic!("not a WheelHandler"),
        }
    }
    pub fn hoverh(&mut self, h: HandlerId) -> &mut HoverHandler {
        match &mut self.hnd(h).what {
            crate::input::What::Hover(x) => x,
            _ => panic!("not a HoverHandler"),
        }
    }
    pub fn area(&mut self, id: ItemId) -> &mut MouseArea {
        self.mouse_area_mut(id).expect("a MouseArea")
    }
    /// A MultiPointTouchArea's own part (touch.rs).
    pub fn tarea(&mut self, id: ItemId) -> &mut MultiPointTouchArea {
        self.touch_area_mut(id).expect("a MultiPointTouchArea")
    }
    /// An element's `Keys.*` and `KeyNavigation.*`, made when first written.
    pub fn keysa(&mut self, id: ItemId) -> &mut KeysAttached {
        self.keys(id).expect("an item")
    }
    pub fn keynava(&mut self, id: ItemId) -> &mut KeyNavigation {
        self.keynav(id).expect("an item")
    }
    pub fn sc(&mut self, id: ItemId) -> &mut Shortcut {
        self.shortcut_mut(id).expect("a Shortcut")
    }
    pub fn flk(&mut self, id: ItemId) -> &mut Flickable {
        self.flickable_mut(id).expect("a Flickable or a ScrollView")
    }
    /// A ScrollView's own two: its axis and its padding.
    pub fn sview(&mut self, id: ItemId) -> &mut crate::flick::ScrollViewOptions {
        self.flk(id).scroll.as_mut().expect("a ScrollView")
    }
    /// A TableView or a header view.
    pub fn tablev(&mut self, id: ItemId) -> &mut crate::tableview::TableView {
        self.table_view_mut(id).expect("a table")
    }
    /// A PathView, its path and its settings.
    pub fn pathv(&mut self, id: ItemId) -> &mut crate::pathview::PathView {
        self.path_view_mut(id).expect("a PathView")
    }
    /// A ListView's own settings.
    pub fn lv(&mut self, id: ItemId) -> &mut ViewProps {
        &mut self.list_view_mut(id).expect("a ListView").props
    }
    pub fn bar(&mut self, id: ItemId) -> &mut ScrollBar {
        self.scroll_bar_mut(id).expect("a ScrollBar")
    }
    pub fn dropa(&mut self, id: ItemId) -> &mut DropArea {
        self.drop_area_mut(id).expect("a DropArea")
    }
    /// An animation element, and the part of one that moves properties.
    pub fn an(&mut self, id: AnimId) -> &mut Animation {
        self.animation_mut(id).expect("an animation")
    }
    pub fn ana(&mut self, id: AnimId) -> &mut crate::animation::AnchorAnimation {
        match &mut self.an(id).what {
            AnimWhat::Anchor(a) => a,
            _ => panic!("not an AnchorAnimation"),
        }
    }
    pub fn anp(&mut self, id: AnimId) -> &mut PropertyAnimation {
        match &mut self.an(id).what {
            AnimWhat::Property(p) => p,
            _ => panic!("not a property animation"),
        }
    }
    pub fn img(&mut self, id: ItemId) -> &mut Image {
        self.image_mut(id).expect("an Image")
    }
    pub fn boxl(&mut self, id: ItemId) -> &mut BoxLayout {
        match &mut self.n(id).kind {
            Kind::VerticalLayout(b) | Kind::HorizontalLayout(b) => b,
            _ => panic!("not a box layout"),
        }
    }
    pub fn gridl(&mut self, id: ItemId) -> &mut GridLayout {
        match &mut self.n(id).kind {
            Kind::GridLayout(g) => g,
            _ => panic!("not a GridLayout"),
        }
    }
    /// What the positioners share: spacing, padding, direction, clip.
    pub fn pos(&mut self, id: ItemId) -> &mut Positioner {
        match &mut self.n(id).kind {
            Kind::Row(p) | Kind::Column(p) => p,
            Kind::Flow(f) => &mut f.pos,
            Kind::Grid(g) => &mut g.pos,
            _ => panic!("not a positioner"),
        }
    }
    pub fn flow(&mut self, id: ItemId) -> &mut Flow {
        match &mut self.n(id).kind {
            Kind::Flow(f) => f,
            _ => panic!("not a Flow"),
        }
    }
    pub fn grid(&mut self, id: ItemId) -> &mut Grid {
        match &mut self.n(id).kind {
            Kind::Grid(g) => g,
            _ => panic!("not a Grid"),
        }
    }
    pub fn stack(&mut self, id: ItemId) -> &mut StackLayout {
        match &mut self.n(id).kind {
            Kind::StackLayout(s) => s,
            _ => panic!("not a StackLayout"),
        }
    }
}

/// "There is something to recompute here or below." Every dirty bit set and every layout
/// asked for marks it, and its holder's, up to the first already marked. A component whose
/// recompute has nothing marked returns at once instead of walking all it holds: a page
/// not shown, a control at rest.
#[derive(Debug)]
pub struct Wake {
    /// the holder's, if any
    up: Option<Rc<Wake>>,
    set: Cell<bool>,
}

impl Wake {
    /// A new instance has computed nothing yet: it starts marked.
    pub fn new(up: Option<Rc<Wake>>) -> Rc<Wake> {
        Rc::new(Wake { up, set: Cell::new(true) })
    }
    pub fn is_set(&self) -> bool {
        self.set.get()
    }
    /// At rest: nothing here or below until something marks it again.
    pub fn rest(&self) {
        self.set.set(false);
    }
    pub fn mark(&self) {
        let mut w = Some(self);
        while let Some(x) = w {
            if x.set.replace(true) {
                break;
            }
            w = x.up.as_deref();
        }
    }
}

/// A component's reactive slots, one bit each: writing a slot dirties the whole transitive
/// set below it, which the compiler worked out at build time, so invalidation at run time
/// is a single OR -- which also marks the component awake.
#[derive(Debug)]
pub struct DirtyBits<const W: usize> {
    bits: Bits<W>,
    wake: Rc<Wake>,
}

impl<const W: usize> DirtyBits<W> {
    pub fn new(wake: Rc<Wake>) -> DirtyBits<W> {
        DirtyBits { bits: Bits::default(), wake }
    }
    pub fn set_all(&mut self) {
        self.bits.set_all();
        self.wake.mark();
    }
    pub fn or_mask(&mut self, m: &[u64; W]) {
        self.bits.or_mask(m);
        self.wake.mark();
    }
    /// A mask in the compiler's sparse encoding.
    pub fn or_sparse(&mut self, m: &[u16]) {
        self.bits.or_sparse(m);
        self.wake.mark();
    }
    pub fn set(&mut self, i: usize) {
        self.bits.set(i);
        self.wake.mark();
    }
    pub fn test(&self, i: usize) -> bool {
        self.bits.test(i)
    }
    /// The first place from `at` on in `slots` whose slot is dirty.
    #[inline(never)]
    pub fn next_of(&self, slots: &[u16], at: usize) -> Option<usize> {
        (at..slots.len()).find(|&i| self.bits.test(slots[i] as usize))
    }
    pub fn intersects(&self, m: &[u64; W]) -> bool {
        self.bits.intersects(m)
    }
    pub fn intersects_both(&self, a: &[u64; W], b: &[u64; W]) -> bool {
        self.bits.intersects_both(a, b)
    }
    /// What a level's recompute has done: its slots are clean again.
    pub fn clear_mask(&mut self, m: &[u64; W]) {
        self.bits.clear_mask(m);
    }
    pub fn bits(&self) -> &Bits<W> {
        &self.bits
    }
}

/// A generated instance's "the layout must run": set, it marks the Wake.
#[derive(Debug)]
pub struct LayoutFlag {
    wake: Rc<Wake>,
    on: bool,
}

impl LayoutFlag {
    pub fn new(wake: Rc<Wake>, on: bool) -> LayoutFlag {
        LayoutFlag { wake, on }
    }
    pub fn set(&mut self, v: bool) {
        self.on = v;
        if v {
            self.wake.mark();
        }
    }
    pub fn get(&self) -> bool {
        self.on
    }
}

/// Writes `v` into `slot` and says whether that changed it: a binding recomputed to the
/// value it already had marks nothing.
#[inline]
pub fn set_changed<T: PartialEq>(slot: &mut T, v: T) -> bool {
    if *slot == v {
        return false;
    }
    *slot = v;
    true
}

/// A holder's binding handed to a property of a component it holds: the lease (take, set,
/// give back) written once for each component type and value type, the setter named by its
/// path (`dil_put(self.n2, cx, c, dil_v, PaneBackground::set_fill)`), where rdilc wrote a closure
/// and its vtable at every site (1,118 in an app; DECISIONS D90). Does nothing when the
/// component is gone or running, as the lease does.
#[inline(never)]
pub fn dil_put<T: 'static, V>(h: Handle<T>, cx: &mut Cx, c: &Ctx, v: V, set: fn(&mut T, &mut Cx, &Ctx, V)) {
    h.try_update(cx, |k, cx| set(k, cx, c, v));
}

/// What a component held here answers, by a closure that captures nothing: one copy a
/// component type and answer, for what is always there to ask.
#[inline(never)]
pub fn dil_ask<T: 'static, V>(h: Handle<T>, cx: &Cx, ask: fn(&T) -> V) -> V {
    ask(h.read(cx).expect("a component held"))
}

/// The same for a word said to it as it is built.
#[inline(never)]
pub fn dil_tell<T: 'static>(h: Handle<T>, cx: &mut Cx, say: fn(&mut T)) {
    h.try_update(cx, |k, _| say(k));
}

/// A field of an item, as rdilc names it at a store: `|t, i| &mut t.n(i).w_off`. Not
/// capturing, so it is a plain function: one small one per field, which the linker's
/// identical-code folding shares between every site that names the same field.
/// (`I`: what names the thing, an `ItemId`, or an `AnimId` for an animation's field.)
pub type Field<T, I = ItemId> = for<'a> fn(&'a mut crate::item::Tree, I) -> &'a mut T;

// A binding's store into an item's field, then what the field's change asks for: the one
// copy of the look-up, compare, store and walk that rdilc would otherwise write at every site
// (2,882 of them in an app, ~117 bytes each on x86-64; DECISIONS D90). Out of line on
// purpose; generic only over the value's type (f32, bool, String, Color...).

/// `if set_changed(&mut field, v) { tree.relayout(it) }`.
#[inline(never)]
pub fn set_relayout<T: PartialEq>(tree: &mut crate::item::Tree, it: ItemId, v: T, field: Field<T>) {
    if set_changed(field(tree, it), v) {
        tree.relayout(it);
    }
}

/// `if set_changed(&mut field, v) { tree.repaint(it) }`.
#[inline(never)]
pub fn set_repaint<T: PartialEq>(tree: &mut crate::item::Tree, it: ItemId, v: T, field: Field<T>) {
    if set_changed(field(tree, it), v) {
        tree.repaint(it);
    }
}

/// A field whose change is drawn or laid out by another item (a scroll bar's by its view):
/// `if set_changed(&mut field(it), v) { tree.relayout(on) }`.
#[inline(never)]
pub fn set_relayout_on<T: PartialEq, I>(tree: &mut crate::item::Tree, it: I, on: ItemId, v: T, field: Field<T, I>) {
    if set_changed(field(tree, it), v) {
        tree.relayout(on);
    }
}

/// `if set_changed(&mut field(it), v) { tree.repaint(on) }`.
#[inline(never)]
pub fn set_repaint_on<T: PartialEq, I>(tree: &mut crate::item::Tree, it: I, on: ItemId, v: T, field: Field<T, I>) {
    if set_changed(field(tree, it), v) {
        tree.repaint(on);
    }
}

/// An implicit size: `if set_changed(&mut field, v) { bump_content_revision; relayout(it) }`.
#[inline(never)]
pub fn set_bump_relayout<T: PartialEq>(tree: &mut crate::item::Tree, it: ItemId, v: T, field: Field<T>) {
    if set_changed(field(tree, it), v) {
        tree.bump_content_revision();
        tree.relayout(it);
    }
}

/// What every generated component keeps beside its own properties and elements (the
/// members dilc writes into each class).
#[derive(Debug)]
pub struct ComponentState {
    pub wake: Rc<Wake>,
    /// the wakes of the components it holds: it rests when they all do ([`at_rest`])
    pub kids: Vec<Rc<Wake>>,
    pub layout_dirty: LayoutFlag,
    /// driven by the component that holds it
    pub held: bool,
    /// its holder is hidden
    pub hidden_in: bool,
    /// Cx::globals_epoch() at its last sync (DIL's `dil_sync_ep_`): hidden, it syncs again
    /// only when a global moved, so a Connections on a global still hears it
    pub sync_ep: u32,
    pub seen_content: u32,
    /// the tree's layout requests, as last laid out
    pub seen_layout_req: u32,
    pub last_scale: f32,
    pub last_bounds: Rect,
    /// a frame has recomputed and been drawn
    pub frame_seen: bool,
    /// what layout_begin() compares
    pub layout_env: LayoutEnv,
    /// its own place in the component store, once `create()` put it there: what it lends
    /// itself to the store by while it calls out (D66); None for a root
    pub me: Option<rdil_core::arena::Idx<()>>,
    /// its Component.onDestruction has run (DIL's `dil_gone_ran_`): once, whether the
    /// component was created and destroyed or taken apart by what held it
    pub gone_ran: bool,
}

impl ComponentState {
    pub fn new(up: Option<Rc<Wake>>) -> ComponentState {
        let wake = Wake::new(up);
        ComponentState { layout_dirty: LayoutFlag::new(wake.clone(), true), wake, kids: Vec::new(), held: false, hidden_in: false, sync_ep: 0, seen_content: 0, seen_layout_req: 0, last_scale: 0.0, last_bounds: Rect::default(), frame_seen: false, layout_env: LayoutEnv::default(), me: None, gone_ran: false }
    }
}

/// What a component's constructor hands each component it makes to hold: the wake that one
/// marks, and where its own is kept.
#[derive(Debug)]
pub struct Holder {
    pub wake: Rc<Wake>,
    pub kids: Vec<Rc<Wake>>,
}

impl Holder {
    pub fn new(wake: &Rc<Wake>) -> Holder {
        Holder { wake: wake.clone(), kids: Vec::new() }
    }
}

// The elements rdilc makes with nothing said of them: their kind's value is built once here, not
// at every element (DECISIONS D94).
macro_rules! made {
    ($($(#[$m:meta])* $name:ident = $make:ident($v:expr);)*) => {
        impl crate::item::Tree {
            $($(#[$m])* #[inline(never)] pub fn $name(&mut self) -> ItemId { self.$make($v) })*
        }
    };
}

made! {
    made_text = create_text(Text::default());
    made_column = create(Kind::Column(Positioner::default()));
    made_row = create(Kind::Row(Positioner::default()));
    made_column_layout = create(Kind::VerticalLayout(BoxLayout::new(Axis::Vertical)));
    made_row_layout = create(Kind::HorizontalLayout(BoxLayout::new(Axis::Horizontal)));
    made_mouse_area = create_mouse_area(MouseArea::default());
    made_flickable = create_flickable(Flickable::default());
}

/// Whether none of these is awake.
#[inline(never)]
pub fn at_rest(kids: &[Rc<Wake>]) -> bool {
    kids.iter().all(|w| !w.is_set())
}

/// What can be written into a string a binding builds (`"taps {n}"`): as JavaScript's
/// String(value) reads.
pub trait Append {
    fn append_to(&self, s: &mut String);
}

impl Append for str {
    fn append_to(&self, s: &mut String) {
        s.push_str(self);
    }
}

impl Append for String {
    fn append_to(&self, s: &mut String) {
        s.push_str(self);
    }
}

impl Append for bool {
    fn append_to(&self, s: &mut String) {
        s.push_str(if *self { "true" } else { "false" });
    }
}

impl Append for i32 {
    fn append_to(&self, s: &mut String) {
        rdil_core::text::push_i64(s, *self as i64);
    }
}

impl Append for f64 {
    fn append_to(&self, s: &mut String) {
        append_number(s, *self, false);
    }
}

impl Append for f32 {
    fn append_to(&self, s: &mut String) {
        append_number(s, *self as f64, true);
    }
}

impl Append for Color {
    /// #rrggbb, or #aarrggbb when it is not opaque.
    fn append_to(&self, s: &mut String) {
        use std::fmt::Write as _;
        let (a, r, g, b) = ((self.v >> 24) & 0xFF, self.v & 0xFF, (self.v >> 8) & 0xFF, (self.v >> 16) & 0xFF);
        let _ = if a == 0xFF { write!(s, "#{r:02x}{g:02x}{b:02x}") } else { write!(s, "#{a:02x}{r:02x}{g:02x}{b:02x}") };
    }
}

impl<T: Append + ?Sized> Append for &T {
    fn append_to(&self, s: &mut String) {
        (**self).append_to(s);
    }
}

/// `v` on the end of `s`.
#[inline]
pub fn append<T: Append + ?Sized>(s: &mut String, v: &T) {
    v.append_to(s);
}

/// As JavaScript's String(number) reads: a whole number in full up to 1e21 (1234567, not
/// 1.23457e+06), and anything else in the fewest digits that come back as the same number
/// -- the same float for a float, the same double for a double, so 0.1 + 0.2 is
/// "0.30000000000000004", as JavaScript has it.
fn append_number(s: &mut String, d: f64, as_float: bool) {
    // a whole number in full, while each of its digits is exact
    let exact = if as_float { 16_777_216.0 } else { 9_007_199_254_740_992.0 };
    if d <= exact && d >= -exact && d == d.floor() {
        if d == 0.0 {
            s.push('0');
        } else {
            rdil_core::text::push_i64(s, d as i64);
        }
        return;
    }
    if d.is_nan() {
        s.push_str("NaN");
        return;
    }
    if d.is_infinite() {
        s.push_str(if d < 0.0 { "-Infinity" } else { "Infinity" });
        return;
    }
    // The fewest digits, then laid out as JavaScript lays them out: in full from 1e-6 up
    // to 1e21 ("0.00005"), and past that as "1.5e-7" -- no zero padding the exponent.
    // Which digits those are is DIL's printf's answer: the value rounded at that length,
    // a tie to even (177.203125 is "177.20312"), where Rust's shortest form takes it up.
    // So the shortest form only says how long to start trying.
    let short = if as_float { format!("{:e}", d as f32) } else { format!("{d:e}") };
    let from = short.split('e').next().map_or(0, |m| m.bytes().filter(u8::is_ascii_digit).count()).saturating_sub(1);
    let back = |t: &str| if as_float { rdil_sys::parse_f32(t) == Some(d as f32) } else { rdil_sys::parse_f64(t) == Some(d) };
    let e = (from..17).map(|p| format!("{d:.p$e}")).find(|t| back(t)).unwrap_or(short);
    let (mantissa, exp) = e.split_once('e').unwrap_or((&e, "0"));
    let mantissa = match mantissa.strip_prefix('-') {
        Some(m) => {
            s.push('-');
            m
        }
        None => mantissa,
    };
    let mut digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    while digits.len() > 1 && digits.ends_with('0') {
        digits.pop();
    }
    // where the point goes, after `n` digits
    let n = exp.parse::<i32>().unwrap_or(0) + 1;
    let k = digits.len() as i32;
    if n > 0 && n <= 21 {
        if k <= n {
            s.push_str(&digits);
            for _ in 0..n - k {
                s.push('0');
            }
        } else {
            s.push_str(&digits[..n as usize]);
            s.push('.');
            s.push_str(&digits[n as usize..]);
        }
    } else if n > -6 && n <= 0 {
        s.push_str("0.");
        for _ in 0..-n {
            s.push('0');
        }
        s.push_str(&digits);
    } else {
        s.push_str(&digits[..1]);
        if k > 1 {
            s.push('.');
            s.push_str(&digits[1..]);
        }
        s.push_str(if n - 1 < 0 { "e-" } else { "e+" });
        rdil_core::text::push_i64(s, (n - 1).abs() as i64);
    }
}

/// DIL's `%` on ints: 0 where the machine's would trap (a zero divisor, or -1 with the
/// smallest int).
pub fn mod_int(a: i32, b: i32) -> i32 {
    if b != 0 && b != -1 { a % b } else { 0 }
}

/// A value past what an int holds stops at the nearest end, and NaN is 0 (DIL's sat_i).
pub fn sat_i(f: f64) -> i32 {
    f as i32
}

// Math.floor, ceil, round and trunc: a .dil's real is a double.
pub fn floor_i(v: f64) -> i32 {
    sat_i(v.floor())
}
pub fn ceil_i(v: f64) -> i32 {
    sat_i(v.ceil())
}
pub fn round_i(v: f64) -> i32 {
    // v + 0.5 would itself round once v is past 2^52
    let f = v.floor();
    sat_i(if v - f >= 0.5 { f + 1.0 } else { f })
}
pub fn trunc_i(v: f64) -> i32 {
    sat_i(v)
}

// Math.min, max and abs. A real one as JavaScript's: NaN in, NaN out, and -0 below 0.
pub fn min_i(a: i32, b: i32) -> i32 {
    if a < b { a } else { b }
}
pub fn max_i(a: i32, b: i32) -> i32 {
    if a > b { a } else { b }
}
pub fn min_f(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        return a + b;
    }
    if a == b {
        return if a.is_sign_negative() { a } else { b };
    }
    if a < b { a } else { b }
}
pub fn max_f(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        return a + b;
    }
    if a == b {
        return if a.is_sign_negative() { b } else { a };
    }
    if a > b { a } else { b }
}
/// The smallest int has no positive int: it stays itself.
pub fn abs_i(v: i32) -> i32 {
    v.wrapping_abs()
}
pub fn abs_f(v: f64) -> f64 {
    if v < 0.0 { -v } else { v }
}
/// `Math.cbrt`: a cube of a whole number gives that number. libm's `cbrt` may be a unit in the
/// last place off (glibc 2.43: `cbrt(27)` is 3.0000000000000004).
pub fn cbrt_of(v: f64) -> f64 {
    let r = v.cbrt();
    let n = r.round_ties_even();
    if n * n * n == v { n } else { r }
}
pub fn sign_i(v: i32) -> i32 {
    (v > 0) as i32 - (v < 0) as i32
}
/// NaN and -0 stay.
pub fn sign_f(v: f64) -> f64 {
    if v > 0.0 {
        1.0
    } else if v < 0.0 {
        -1.0
    } else {
        v
    }
}

/// How closely a Transition's `from` and `to` describe a change: the number of the two that
/// name their state, the other being "*"; -1 when either does not match. `from_names` and
/// `to_names` are state values; `*_any` is "*". The transition that describes a change most
/// closely runs, the first declared among equals.
pub fn transition_fit(from: i32, from_names: &[i32], from_any: bool, to: i32, to_names: &[i32], to_any: bool) -> i32 {
    let side = |state: i32, names: &[i32], any: bool| if names.contains(&state) { Some(1) } else { any.then_some(0) };
    match (side(from, from_names, from_any), side(to, to_names, to_any)) {
        (Some(a), Some(b)) => a + b,
        _ => -1,
    }
}

/// What a root component is given as its holder: nothing holds it, and nothing hears its
/// signals (DECISIONS D27). Each generated component implements its `...Up` trait for it.
pub struct NoUp;

/// A generated component as whatever runs it as a root sees it: a host's loop, a test's
/// `Screen`. rdilc implements it for every component.
pub use crate::builtins;
pub use crate::model::{ALL_FIELDS, Model, ModelId, ModelLog, ModelOp, ModelOpKind, ModelQueue, VecModel, apply_op, model_name, row_at};
pub use std::collections::BTreeMap;

thread_local! {
    static INDEX_LOG: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// An index a .dil read or wrote past the end of its list: kept, the last 32 of them, for
/// whoever asks ([`index_errors`]); the read gives the type's default and the write does
/// nothing.
pub fn index_out_of_range(line: i32, index: i32, size: i32) {
    INDEX_LOG.with(|l| {
        let mut l = l.borrow_mut();
        if l.len() >= 32 {
            l.remove(0);
        }
        l.push(format!("line {line}: index {index}, in a list of {size}"));
    });
}

pub fn index_errors() -> Vec<String> {
    INDEX_LOG.with(|l| l.borrow().clone())
}

/// The kept out-of-range indexes forgotten (the preview's "clear").
pub fn clear_index_errors() {
    INDEX_LOG.with(|l| l.borrow_mut().clear());
}

/// `xs[i]`: out of range reads the default.
pub fn at<T: Clone + Default>(v: &[T], i: i32, line: i32) -> T {
    match usize::try_from(i).ok().and_then(|i| v.get(i)) {
        Some(x) => x.clone(),
        None => {
            index_out_of_range(line, i, v.len() as i32);
            T::default()
        }
    }
}

/// Where a write through an index goes, or None when there is nowhere.
pub fn at_mut<T>(v: &mut [T], i: i32, line: i32) -> Option<&mut T> {
    let len = v.len() as i32;
    match usize::try_from(i).ok().and_then(|i| v.get_mut(i)) {
        Some(x) => Some(x),
        None => {
            index_out_of_range(line, i, len);
            None
        }
    }
}

/// `m[k]`: a missing key reads as the value type's default.
pub fn map_get<K: Ord, V: Clone + Default>(m: &BTreeMap<K, V>, k: &K) -> V {
    m.get(k).cloned().unwrap_or_default()
}

/// `xs.removeAt(i)`: whether anything went.
pub fn remove_at<T>(v: &mut Vec<T>, i: i32, line: i32) -> bool {
    match usize::try_from(i).ok().filter(|&i| i < v.len()) {
        Some(i) => {
            v.remove(i);
            true
        }
        None => {
            index_out_of_range(line, i, v.len() as i32);
            false
        }
    }
}

/// `xs.insert(i, v)`: `v` at `i`, what was there and after it one further on. `i` is 0 ..
/// the list's length (which is append).
pub fn insert_at<T>(v: &mut Vec<T>, i: i32, value: T, line: i32) -> bool {
    match usize::try_from(i).ok().filter(|&i| i <= v.len()) {
        Some(i) => {
            v.insert(i, value);
            true
        }
        None => {
            index_out_of_range(line, i, v.len() as i32);
            false
        }
    }
}
pub use crate::globals::{Global, GlobalProp};

pub trait Component: Sized + 'static {
    /// One with nothing holding it.
    fn new_root(cx: &mut Cx) -> Self;
    fn root(&self) -> ItemId;
    /// One frame: input routed, whatever went dirty recomputed, laid out, painted.
    fn build(&mut self, cx: &mut Cx, c: &Ctx, dl: &mut DrawList);
    /// A frame only fast animations asked for ([`Cx::fast_only`]): stepped, and what they
    /// move rewritten in the list the last build() drew into. False, with nothing changed,
    /// when it cannot: build() then.
    fn fast_frame(&mut self, cx: &mut Cx, c: &Ctx, dl: &mut DrawList) -> bool {
        let _ = (cx, c, dl);
        false
    }
    /// One frame of a window of the host's own (a Window element's, a popup's), run with
    /// its session in `c` and its host's empty `root`, handing what fires to this screen's
    /// dispatch (`rdil_ui::window::host_frame`).
    fn window_frame(&mut self, cx: &mut Cx, c: &Ctx, dl: &mut DrawList, root: ItemId) {
        crate::window::host_frame(cx, c, dl, root, &mut |_, _, _| {});
    }
    /// Runs `f` with this screen's dispatcher: what a host does between frames that fires
    /// handlers (closing the popups in windows of their own as the app loses the
    /// foreground).
    fn dispatch_with(&mut self, cx: &mut Cx, c: &Ctx, f: &mut dyn FnMut(&mut Cx, crate::input::Dispatch<'_>)) {
        let _ = c;
        f(cx, &mut |_, _, _| {});
    }
    /// The screen is over (the app quits): its Component.onDestruction runs and what it
    /// holds lets go, as DIL's host does for the screen it never destroys otherwise.
    fn destroy(&mut self, cx: &mut Cx) {
        let _ = cx;
    }
    /// Its properties, signals and elements by name. None unless it was compiled with
    /// `rdilc --hooks`.
    fn reflect(&self) -> Option<&dyn Reflect> {
        None
    }
    fn reflect_mut(&mut self) -> Option<&mut dyn Reflect> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text<T: Append>(v: T) -> String {
        let mut s = String::new();
        append(&mut s, &v);
        s
    }

    #[test]
    fn numbers_read_as_javascript_writes_them() {
        assert_eq!(text(1234567.0f64), "1234567");
        assert_eq!(text(-0.0f64), "0");
        assert_eq!(text(0.1f64 + 0.2), "0.30000000000000004");
        assert_eq!(text(0.00005f64), "0.00005");
        assert_eq!(text(1.5e-7f64), "1.5e-7");
        assert_eq!(text(1e21f64 / 3.0), "333333333333333300000");
        assert_eq!(text(1e22f64), "1e+22");
        assert_eq!(text(2.5f32), "2.5");
        assert_eq!(text(0.1f32), "0.1");
        assert_eq!(text(f64::NAN), "NaN");
        assert_eq!(text(-f64::INFINITY), "-Infinity");
        assert_eq!(text(-12i32), "-12");
        assert_eq!(text(true), "true");
    }

    #[test]
    fn a_mark_goes_up_to_the_first_already_marked() {
        let top = Wake::new(None);
        let mid = Wake::new(Some(top.clone()));
        let low = Wake::new(Some(mid.clone()));
        for w in [&top, &mid, &low] {
            w.rest();
        }
        low.mark();
        assert!(top.is_set() && mid.is_set() && low.is_set());
        top.rest();
        low.mark(); // already marked: goes no further
        assert!(!top.is_set());
    }

    #[test]
    fn a_dirty_bit_wakes() {
        let wake = Wake::new(None);
        wake.rest();
        let mut d = DirtyBits::<1>::new(wake.clone());
        assert!(!wake.is_set());
        d.or_sparse(&[1, 0, 0b101]);
        assert!(wake.is_set() && d.test(0) && d.test(2) && !d.test(1));
        assert!(set_changed(&mut 1, 2));
        assert!(!set_changed(&mut 2.5f32, 2.5));
    }
}

/// One step of a frame, handed down to each component a component holds (its `dil_hook`).
pub enum Walk<'a> {
    /// sync_if: whether what holds it is hidden
    Sync(bool),
    /// flush_if: the level of bindings
    Flush(usize),
    Changed,
    Later,
    Poll,
    Step,
    /// dispatch
    Fire(crate::input::Fire, &'a mut crate::input::Args),
    /// dil_walk
    Heard(&'a crate::signals::Signal),
    Gone,
}

// What rdilc would otherwise write at every global read, every geometry watch and every enum
// bound to a text: one copy of each, out of line on purpose (DECISIONS D94).

/// What a component reads of the globals and the platform, as a table (rdilc writes one a
/// component, `dil_reads`): code a read was ~65 bytes of x86-64, a row is 6 (DECISIONS D94).
#[derive(Clone, Copy)]
pub struct Reads {
    /// what says a version: a global's plain properties by their number, or one thing alone
    pub says: &'static [fn(&Cx, usize) -> u32],
    /// which of `says`, the number it is asked with, where its slot's mask starts in `marks`
    pub rows: &'static [[u16; 3]],
    /// the masks, in `or_sparse`'s form, one after another
    pub marks: &'static [u16],
}

impl Reads {
    fn now(&self, cx: &Cx, i: usize) -> u32 {
        let [who, with, _] = self.rows[i];
        self.says[who as usize](cx, with as usize)
    }
}

/// Some of a component's [`Reads`], looked at in order: one whose version moved has its slot's
/// readers dirty. Whether the last of them moved.
#[inline(never)]
pub fn versions_moved<const W: usize>(cx: &Cx, reads: Reads, which: core::ops::Range<usize>, seen: &mut [u32], dirty: &mut DirtyBits<W>) -> bool {
    let mut moved = false;
    for i in which {
        let now = reads.now(cx, i);
        moved = seen[i] != now;
        if moved {
            seen[i] = now;
            dirty.or_sparse(&reads.marks[reads.rows[i][2] as usize..]);
        }
    }
    moved
}

/// Every version as it is now: a component being made has seen them all.
#[inline(never)]
pub fn versions_seen(cx: &Cx, reads: Reads, seen: &mut [u32]) {
    for (i, s) in seen.iter_mut().enumerate() {
        *s = reads.now(cx, i);
    }
}

/// Whether an item's size is another than the one its readers last saw.
#[inline(never)]
pub fn size_moved(tree: &crate::item::Tree, id: ItemId, seen: &Rect) -> bool {
    let f = tree.frame(id);
    f.w != seen.w || f.h != seen.h
}

/// The same, the new frame kept.
#[inline(never)]
pub fn size_seen(tree: &crate::item::Tree, id: ItemId, seen: &mut Rect) -> bool {
    let moved = size_moved(tree, id, seen);
    if moved {
        *seen = tree.frame(id);
    }
    moved
}

/// An item's size read by one of its readers: the frame is noted as seen when every reader runs
/// in this flush (`all`); else one not seen yet is noted as unknown (NaN, never equal), and the
/// next look marks every reader.
#[inline(never)]
pub fn size_read(tree: &crate::item::Tree, id: ItemId, all: bool, seen: &mut Rect) {
    if all {
        *seen = tree.frame(id);
    } else if size_moved(tree, id, seen) {
        *seen = Rect::new(f32::NAN, f32::NAN, f32::NAN, f32::NAN);
    }
}

/// A text written where one is: `self.title = String::from("..")`, called.
#[inline(never)]
pub fn put_str(at: &mut String, text: &str) {
    *at = String::from(text);
}

/// An enum bound to a text that is a number written out; None when it is a name.
#[inline(never)]
pub fn enum_number(w: &str) -> Option<i64> {
    if !w.starts_with(|c: char| c.is_ascii_digit() || c == '-') {
        return None;
    }
    let end = w.char_indices().skip(1).find(|(_, c)| !c.is_ascii_digit()).map_or(w.len(), |(i, _)| i);
    Some(w[..end].parse::<i64>().unwrap_or(0))
}
