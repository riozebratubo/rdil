//! Item, the base of every element (dil.h's `class Item`, and dil_item.cpp's incremental
//! layout): the tree, the fields a binding writes, and the two passes.
//!
//! ```text
//! measure(ctx, constraints) -> Size    "how big would you like to be?"
//! arrange(ctx, rect)                   "here is what you got; place yourself"
//! ```
//!
//! DIL's items are C++ objects holding pointers to each other. Here every item of a tree
//! is a [`Node`] in the [`Tree`]'s arena, named by an [`ItemId`] (DECISIONS.md D3, D13): the
//! fields every item has are the node's own, and what a kind adds is its [`Kind`]. A
//! virtual call in DIL is a `match` on the kind here; a pointer is an id, checked each time.
//!
//! What DIL keeps in globals for all items at once -- the layout generation, the paint
//! stamps' clock, the anchor passes, the watch lists -- the tree keeps.
//!
//! # Incremental layout
//!
//! A pass measures from the root down and arranges from the root down; it stops wherever
//! nothing has changed. Every item keeps the last two sizes `measure` worked out and the
//! constraints each was asked with -- two, because a layout asks a child once while
//! measuring itself and again, often differently, while arranging it -- and where it was
//! last arranged. [`Tree::relayout`] drops what an item kept and marks it and everything
//! holding it as needing arranging again; nothing else does. So an item nothing marked
//! answers `measure` from what it kept when asked the same thing, and `arrange_to` leaves
//! it where it is when it is given the same rectangle.
//!
//! Marking walks to the root every time rather than stopping at an item already marked: an
//! item a pass never reaches -- a hidden child -- stays marked while its parent is
//! arranged and cleared, and the walk is what reaches the parent again. A mark made while
//! a pass is running survives the pass: an item clears its own before it arranges, so a
//! mark from below lands after that.
//!
//! A frame that moved without its size changing is shifted: its frame, and those of all it
//! holds, move by the same amount, as do where each was placed, so the next pass finds them
//! where it puts them. Only where every item under it says it may be (`shifts_by_frame`).
//!
//! The check ([`Tree::set_layout_check`]) records every item a whole-tree pass puts
//! somewhere else than the incremental one did: what a missing mark looks like.

use crate::layouts::{BoxLayout, Flow, Grid, GridLayout, Positioner, StackLayout};
use crate::container::Container;
use crate::paint::{PaintCache, PaintState, TransformStep};
use crate::image::{Image, ImageId};
use crate::Cx;
use crate::input::{Dispatch, Handler, HandlerId, InputState};
use crate::text::{Text, TextId};
use crate::values::{Align, Constraints, Ctx, Rect, Size, SizeMode, TransformOrigin, UNBOUNDED, Vec2, affine, bounded, fit};
use rdil_core::{Arena, Idx};

/// How a length of an item is reached: what [`Tree::wrote_px`] keeps where DIL keeps a
/// pointer to the field.
pub type PxField = for<'a> fn(&'a mut Tree, ItemId) -> &'a mut f32;

struct WrotePx {
    at: PxField,
    /// the scale the length is in the pixels of
    scale: f32,
    /// ...and what it was left at: anything else now is someone else's
    value: f32,
}

impl std::fmt::Debug for WrotePx {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "WrotePx({} at scale {})", self.value, self.scale)
    }
}

/// Names an item of a [`Tree`]. `Copy`; one that names an item gone does nothing.
/// (`default()` names nothing: what a generated component holds until it has made the item.)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ItemId(pub(crate) Idx<Node>);

impl ItemId {
    /// Its index and generation as one number (the live inspector's node names).
    pub fn to_bits(self) -> u64 {
        self.0.to_bits()
    }
}

/// A line on an item that an anchor can follow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum AnchorLine {
    #[default]
    None,
    Left,
    Right,
    HCenter,
    Top,
    Bottom,
    VCenter,
    Baseline,
}

/// What an anchored edge follows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AnchorTarget {
    /// this edge is not anchored
    #[default]
    None,
    /// the parent, or a sibling
    Item(ItemId),
    /// A component root's `parent`: whatever holds the root while it runs, which the
    /// container placing it reads as itself (DIL's `anchor_parent()`).
    Parent,
}

/// One anchored edge: the item it follows and which of that item's lines.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AnchorRef {
    pub item: AnchorTarget,
    pub line: AnchorLine,
}

impl AnchorRef {
    pub fn new(item: ItemId, line: AnchorLine) -> AnchorRef {
        AnchorRef { item: AnchorTarget::Item(item), line }
    }
    pub fn parent(line: AnchorLine) -> AnchorRef {
        AnchorRef { item: AnchorTarget::Parent, line }
    }
    pub fn is_set(&self) -> bool {
        self.item != AnchorTarget::None
    }
}

/// A per-edge margin nobody gave, which falls back to `margins`.
pub const UNSET_MARGIN: f32 = -1.0e30;

/// An AnchorAnimation moving an anchored item: where the item was when the change began,
/// from its parent's child origin, px, and how far along it is to where its anchors put it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnchorMotion {
    pub from: Rect,
    pub k: f32,
    pub live: bool,
}

/// What an anchored item follows, as the compiler resolved it: `fill` and `centerIn` are
/// already edges and centres here. Lengths are px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchors {
    pub left: AnchorRef,
    pub right: AnchorRef,
    pub hcenter: AnchorRef,
    pub top: AnchorRef,
    pub bottom: AnchorRef,
    pub vcenter: AnchorRef,
    pub baseline: AnchorRef,
    pub margins: f32,
    pub left_margin: f32,
    pub right_margin: f32,
    pub top_margin: f32,
    pub bottom_margin: f32,
    pub hcenter_offset: f32,
    pub vcenter_offset: f32,
    pub baseline_offset: f32,
    /// anchors.alignWhenCentered, true by default: a centred item's half width and
    /// height, and the half of the item it is centred on, are rounded to whole units, so
    /// what is centred is not drawn on half a pixel.
    pub align_centered: bool,
    /// The arrange pass that last placed the item, so a sibling following it can have it
    /// placed first without placing it twice.
    pub(crate) placed: u32,
    /// Set while an AnchorAnimation moves the item.
    pub motion: Option<AnchorMotion>,
}

impl Default for Anchors {
    fn default() -> Anchors {
        let none = AnchorRef::default();
        Anchors {
            left: none,
            right: none,
            hcenter: none,
            top: none,
            bottom: none,
            vcenter: none,
            baseline: none,
            margins: 0.0,
            left_margin: UNSET_MARGIN,
            right_margin: UNSET_MARGIN,
            top_margin: UNSET_MARGIN,
            bottom_margin: UNSET_MARGIN,
            hcenter_offset: 0.0,
            vcenter_offset: 0.0,
            baseline_offset: 0.0,
            align_centered: true,
            placed: 0,
            motion: None,
        }
    }
}

impl Anchors {
    pub fn margin(&self, m: f32) -> f32 {
        if m > UNSET_MARGIN { m } else { self.margins }
    }
    pub fn horizontal(&self) -> bool {
        self.left.is_set() || self.right.is_set() || self.hcenter.is_set()
    }
    pub fn vertical(&self) -> bool {
        self.top.is_set() || self.bottom.is_set() || self.vcenter.is_set() || self.baseline.is_set()
    }
}

/// Layout.* on a child of a VerticalLayout, a HorizontalLayout or a GridLayout, beyond the
/// minimum, maximum, spans and alignment every item already holds. A field nobody wrote
/// leaves DIL's own behaviour in place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutAttached {
    /// Layout.fillWidth: 1 grow and shrink, 0 fixed, -1 not written
    pub fill_w: i8,
    pub fill_h: i8,
    /// Layout.preferredWidth: < 0 not given
    pub pref_w: f32,
    pub pref_h: f32,
    /// Layout.horizontalStretchFactor / verticalStretchFactor: < 0 not given
    pub stretch_h: i32,
    pub stretch_v: i32,
    pub margins: f32,
    pub left_margin: f32,
    pub right_margin: f32,
    pub top_margin: f32,
    pub bottom_margin: f32,
    /// a GridLayout cell; < 0 flows into the next free one
    pub row: i32,
    pub column: i32,
    /// Layout.alignment's vertical flag, in a GridLayout
    pub v_align: Align,
    /// Layout.alignment's flag along a box layout's line
    pub along: Align,
    /// Layout.centerIn
    pub center: bool,
    /// A SplitView's drag writes the pane's size into pref_w (pref_h), over what its
    /// binding gave: `drag_from` is what the binding had said and `drag_to` what the drag
    /// left, both px at `drag_scale` (0: not dragged).
    pub drag_from: f32,
    pub drag_to: f32,
    pub drag_scale: f32,
}

impl Default for LayoutAttached {
    fn default() -> LayoutAttached {
        LayoutAttached {
            fill_w: -1,
            fill_h: -1,
            pref_w: -1.0,
            pref_h: -1.0,
            stretch_h: -1,
            stretch_v: -1,
            margins: 0.0,
            left_margin: UNSET_MARGIN,
            right_margin: UNSET_MARGIN,
            top_margin: UNSET_MARGIN,
            bottom_margin: UNSET_MARGIN,
            row: -1,
            column: -1,
            v_align: Align::Stretch,
            along: Align::Stretch,
            center: false,
            drag_from: 0.0,
            drag_to: 0.0,
            drag_scale: 0.0,
        }
    }
}

impl LayoutAttached {
    /// What a binding of Layout.preferredWidth (or Height; SplitView.* is the same) leaves
    /// in the field, given that it works out to `v`. A binding that reads geometry runs
    /// again whenever content changes anywhere -- a menu opening is enough -- and one that
    /// says what it said before a SplitView's drag has nothing new to ask: the dragged
    /// size stays.
    pub fn bound_preferred(&mut self, horizontal: bool, v: f32, scale: f32) -> f32 {
        let pref = if horizontal { self.pref_w } else { self.pref_h };
        if self.drag_scale > 0.0 && scale > 0.0 && pref == self.drag_to {
            let k = scale / self.drag_scale;
            if (v - self.drag_from * k).abs() < 0.01 + 1.0e-4 * v {
                self.drag_from = v;
                self.drag_to = pref * k;
                self.drag_scale = scale;
                return self.drag_to;
            }
        }
        self.drag_scale = 0.0;
        v
    }

    pub fn margin(&self, m: f32) -> f32 {
        if m > UNSET_MARGIN { m } else { self.margins }
    }
}

rdil_core::optional!(
    crate::listview::ListView,
    crate::tableview::TableView,
    crate::pathview::PathView,
    crate::view_transition::ViewTransitioner,
    crate::textinput::TextInput,
    crate::shapes::Shape,
    crate::shapes::Part,
    crate::scrollbar::ScrollBar,
    crate::flick::Flickable,
);

/// What an item is, beyond what every item is.
#[derive(Clone, Debug)]
pub enum Kind {
    /// `Item`: a container that puts each child where the child says, and paints nothing.
    Item(Container),
    /// `Rectangle`: the same thing with a fill.
    Rectangle(Container),
    /// ColumnLayout and RowLayout: one line of children, room shared out.
    VerticalLayout(BoxLayout),
    HorizontalLayout(BoxLayout),
    /// GridLayout.
    GridLayout(GridLayout),
    /// The positioners: one child after another, no room shared out.
    Row(Positioner),
    Column(Positioner),
    Flow(Flow),
    Grid(Grid),
    /// One of its children at a time.
    StackLayout(StackLayout),
    /// A string, laid out by the font system: its payload is in the tree's texts.
    Text(TextId),
    /// A picture, with what an Item holds over it: its payload is in the tree's images.
    Image(Container, ImageId),
    /// content larger than its viewport, dragged and flicked; a ScrollView is one
    Flickable(Container, crate::flick::FlickId),
    /// a ScrollBar or a ScrollIndicator: it holds nothing
    ScrollBar(crate::scrollbar::BarId),
    /// a Shape (shapes.rs): its children are the repeated ShapePaths
    Shape(Container, crate::shapes::ShapeId),
    /// a ShapePath, one of its elements, or a gradient item: it holds nothing
    ShapePart(crate::shapes::PartId),
    /// a MultiEffect, ShaderEffectSource or RectangularShadow (layer.rs): it holds nothing
    Effect(crate::layer::EffectId),
    /// a FontLoader, FontMetrics or TextMetrics (fontelems.rs): it holds nothing
    FontElem(Box<crate::fontelems::FontElem>),
    /// a Canvas (canvas.rs), with what an Item holds
    Canvas(Container, crate::canvas::CanvasId),
    /// a Loader (loader.rs)
    Loader(Container, crate::loader::Loader),
    /// TextInput and TextEdit: their payload is in the tree's editors
    TextInput(crate::textinput::EditId),
    /// an item another crate defines (custom.rs), with what an Item holds
    Custom(Container, crate::custom::CustomId),
}

#[derive(Clone, Copy, Debug, Default)]
struct MeasureMemo {
    con: Constraints,
    size: Size,
}

/// Which of an item's children keys may reach (DIL's Item::keys_gate and the keys_gate_fn
/// dil_nav.cpp sets; nav.rs writes it here, so the tree answers by itself).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeysGate {
    /// every child that is shown
    #[default]
    Off,
    /// A StackView's box: the top page only -- not the page under it, nor one sliding
    /// out, which stay drawn.
    Top(Option<ItemId>),
    /// A SwipeView's row: the pages in view, as far as what clips the row shows them.
    /// Mid-swipe both pages in view count.
    InView,
}

/// One item: the fields generated bindings write, where layout put it, and what it is.
#[derive(Clone, Debug)]
pub struct Node {
    // ---- inputs, written by generated bindings ----
    pub w_mode: SizeMode,
    pub h_mode: SizeMode,
    /// Affine: frac * available + off
    pub w_frac: f32,
    pub w_off: f32,
    pub h_frac: f32,
    pub h_off: f32,
    pub min_w: f32,
    pub max_w: f32,
    pub min_h: f32,
    pub max_h: f32,
    /// share of a layout's leftover main axis
    pub stretch: f32,
    pub align: Align,
    pub visible: bool,
    /// GridLayout only
    pub column_span: i32,
    pub row_span: i32,
    /// Where a child of an Item or a Rectangle goes, from its parent's top-left, in px.
    /// Every other container places its children itself and never reads these.
    pub x: f32,
    pub y: f32,
    /// Orders painting and taps among siblings: higher is on top, and equal z keeps the
    /// order the children were added in.
    pub z: f32,
    /// implicitWidth / implicitHeight given a value; < 0 is none.
    pub implicit_w: f32,
    pub implicit_h: f32,
    /// Set when the item is anchored: an Item or a Rectangle places it by these instead of
    /// by x and y, on each axis something is anchored on.
    pub anchors: Option<Box<Anchors>>,
    /// Set when the item writes Layout.*; read by the layouts.
    pub layout: Option<Box<LayoutAttached>>,
    /// Set when the item writes layer.*, a ShaderEffect or a clipRadius (layer.rs).
    pub layer: Option<Box<crate::layer::LayerAttached>>,

    // ---- how it is painted, rather than where it is laid out ----
    pub opacity: f32,
    /// clockwise degrees and a uniform factor, both about `transform_origin`
    pub rotation: f32,
    pub scale: f32,
    pub transform_origin: TransformOrigin,

    /// LayoutMirroring.enabled as written: -1 not written, 0 or 1
    pub mirror: i8,
    /// LayoutMirroring.childrenInherit
    pub mirror_children: bool,
    /// Set by things that are in the tree but are not part of the picture: a Timer. A
    /// layout leaves them out of measuring, arranging, painting and taps.
    pub no_layout: bool,
    /// Placed in a ScrollView, it is at least as big as the view.
    pub fills_view: bool,
    /// Its background, placed on the view while the content scrolls.
    pub view_background: bool,
    pub view_clip: bool,
    pub has_view_clip_rect: bool,
    pub view_clip_rect: Rect,
    /// false keeps pointers away from the item and from everything it holds
    pub enabled: bool,
    /// The container holding it; None for a root.
    pub parent: Option<ItemId>,
    /// Who hears that this item's size changed when `parent` does not say: a ScrollBar's
    /// background and handle, which the bar arranges without holding them.
    pub layout_owner: Option<ItemId>,

    // ---- output ----
    pub frame: Rect,

    pub kind: Kind,

    // ---- kept between passes ----
    cached: Size,
    mirrored: bool,
    pub(crate) pass_mirror: bool,
    pub(crate) pass_inherit: bool,
    memo: [MeasureMemo; 2],
    /// where the last whole arrange put its corner
    arranged_at: Vec2,
    /// 0: nothing kept
    memo_gen: u32,
    placed_gen: u32,
    placed: Rect,
    memo_n: u8,
    memo_next: u8,
    placed_mirror: u8,
    arrange_dirty: bool,
    relayout_self: bool,
    /// Moved by repaint() -- and relayout(), and a move inside what holds it -- whenever
    /// this item or anything under it changes how it draws.
    pub(crate) paint_stamp: u32,
    /// The pointer handlers attached to it, in the order they were attached.
    pub(crate) handlers: Vec<HandlerId>,
    /// A handler wrote one of its lengths (Tree::wrote_px()).
    pub(crate) wrote_px: bool,
    // Focus (focus.rs). `wants_focus`: it asked, and nothing in its scope has asked since
    // the last settle. `focus_stamp`: when it asked.
    pub(crate) wants_focus: bool,
    pub(crate) focus_stamp: u32,
    /// a FocusScope: what asks for focus inside it competes only with what else is inside
    pub focus_scope: bool,
    /// activeFocusOnTab: a stop in the tab chain
    pub active_focus_on_tab: bool,
    /// active_focus() is true while anything inside it has the keys, though it is no scope
    /// of its own: a TabBar, whose tabs are each a stop
    pub focus_within: bool,
    /// Set on an item whose children keys may not reach although they are shown
    /// (focus.rs keys_reach): a SwipeView's row of pages and a StackView's box.
    pub keys_gate: KeysGate,
    pub(crate) keys: Option<Box<crate::focus::KeysAttached>>,
    pub(crate) keynav: Option<Box<crate::focus::KeyNavigation>>,
    /// `transform: [ ... ]`, in the order written.
    pub transform: Option<Box<Vec<TransformStep>>>,
    /// Its recording, when it has one: the compiler's for a static subtree, or its own.
    pub(crate) paint_cache: Option<Box<PaintCache>>,
    /// ...earned by drawing the same twice running, and dropped when it stops holding
    pub(crate) own_cache: bool,
    pub(crate) paint_seen: u32,
    pub(crate) paint_clean: u8,
    /// How many caches of its own went running without one replay: each makes it wait
    /// twice as long before the next.
    pub(crate) paint_drops: u8,
    pub(crate) paint_watch: bool,
    /// a fast animation moves it: render() notes where its drawing goes (fast.rs)
    pub(crate) fast_target: bool,
    /// where arrange put it relative to what holds it (a move marks the holder)
    paint_rel: Vec2,
}

impl Node {
    pub fn new(kind: Kind) -> Node {
        // a Row, a Column and a Grid are as wide as what they hold; everything else here
        // fills the width it is given
        let w_mode = if matches!(kind, Kind::Row(_) | Kind::Column(_) | Kind::Grid(_) | Kind::Text(_) | Kind::Image(..) | Kind::ScrollBar(_)) { SizeMode::Content } else { SizeMode::Fill };
        Node {
            w_mode,
            h_mode: SizeMode::Content,
            w_frac: 0.0,
            w_off: 0.0,
            h_frac: 0.0,
            h_off: 0.0,
            min_w: 0.0,
            max_w: UNBOUNDED,
            min_h: 0.0,
            max_h: UNBOUNDED,
            stretch: 0.0,
            align: Align::Stretch,
            visible: true,
            column_span: 1,
            row_span: 1,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            implicit_w: -1.0,
            implicit_h: -1.0,
            anchors: None,
            layout: None,
            layer: None,
            opacity: 1.0,
            rotation: 0.0,
            scale: 1.0,
            transform_origin: TransformOrigin::Center,
            mirror: -1,
            mirror_children: false,
            no_layout: false,
            fills_view: false,
            view_background: false,
            view_clip: false,
            has_view_clip_rect: false,
            view_clip_rect: Rect::default(),
            enabled: true,
            parent: None,
            layout_owner: None,
            frame: Rect::default(),
            kind,
            cached: Size::default(),
            mirrored: false,
            pass_mirror: false,
            pass_inherit: false,
            memo: [MeasureMemo::default(); 2],
            arranged_at: Vec2 { x: 0.0, y: 0.0 },
            memo_gen: 0,
            placed_gen: 0,
            placed: Rect::default(),
            memo_n: 0,
            memo_next: 0,
            placed_mirror: 0xFF,
            arrange_dirty: true,
            relayout_self: false,
            paint_stamp: 1,
            handlers: Vec::new(),
            wrote_px: false,
            wants_focus: false,
            focus_stamp: 0,
            focus_scope: false,
            active_focus_on_tab: false,
            focus_within: false,
            keys_gate: KeysGate::Off,
            keys: None,
            keynav: None,
            transform: None,
            paint_cache: None,
            own_cache: false,
            paint_seen: 0,
            paint_clean: 0,
            paint_drops: 0,
            paint_watch: false,
            fast_target: false,
            paint_rel: Vec2 { x: -1.0e30, y: -1.0e30 },
        }
    }

    /// Whether layout is mirrored for this item. Worked out during arrange, from the
    /// item's own settings and what its parent handed down.
    pub fn mirrored(&self) -> bool {
        self.mirrored
    }

    /// The stamp of its drawing: moved whenever it, or anything under it, is marked.
    pub fn paint_stamp(&self) -> u32 {
        self.paint_stamp
    }

    /// The size the last `measure` answered with.
    pub fn measured(&self) -> Size {
        self.cached
    }

    pub fn laid_out(&self) -> bool {
        self.visible && !self.no_layout
    }

    /// Whether it or anything under it was marked since it was last arranged.
    pub fn layout_marked(&self) -> bool {
        self.arrange_dirty
    }

    /// Whether anchors edge i (left, right, hcenter, top, bottom, vcenter, baseline)
    /// follows a line now: `x.anchors.left` read back.
    pub fn anchored_edge(&self, i: usize) -> bool {
        let Some(a) = self.anchors.as_ref() else { return false };
        let e = [&a.left, &a.right, &a.hcenter, &a.top, &a.bottom, &a.vcenter, &a.baseline];
        i < 7 && e[i].item != AnchorTarget::None
    }

    pub fn layout_fill_w(&self) -> bool {
        self.layout.as_ref().is_some_and(|l| l.fill_w == 1)
    }

    pub fn layout_fill_h(&self) -> bool {
        self.layout.as_ref().is_some_and(|l| l.fill_h == 1)
    }

    /// effectiveHorizontalAlignment, for text: left is right when mirrored.
    pub fn mirror_align(&self, a: Align) -> Align {
        if a == Align::Implicit {
            return if self.mirrored { Align::End } else { Align::Start };
        }
        match (self.mirrored, a) {
            (true, Align::Start) => Align::End,
            (true, Align::End) => Align::Start,
            _ => a,
        }
    }

    /// Called by whatever arranges the item, before arranging it, with what that container
    /// hands its children; the root is handed nothing.
    pub fn resolve_mirror(&mut self, handed: bool, inherit: bool) {
        let given = self.mirror >= 0;
        let inherits = inherit || self.mirror_children;
        let passed = if given && self.mirror_children { self.mirror == 1 } else { handed };
        let inherited = inherits && passed;
        self.mirrored = if given { self.mirror == 1 } else { inherited };
        self.pass_mirror = inherited;
        self.pass_inherit = inherits;
    }

    /// Called once, on the root only, right after `resolve_mirror(false, false)`: an
    /// ambient default from the active language's script when the root left
    /// LayoutMirroring.enabled unwritten, cascading to every descendant that leaves it
    /// unwritten too.
    pub fn apply_language_mirror_default(&mut self, rtl: bool) {
        if self.mirror >= 0 {
            return;
        }
        self.mirrored = rtl;
        self.pass_mirror = rtl;
        self.pass_inherit = true;
    }

    /// A measured implicit size as it is read back: a written implicitWidth /
    /// implicitHeight in place of the measure, then held to the item's own minimum and
    /// maximum.
    pub fn implicit_bounded(&self, mut s: Size) -> Size {
        if self.implicit_w >= 0.0 {
            s.w = self.implicit_w;
        }
        if self.implicit_h >= 0.0 {
            s.h = self.implicit_h;
        }
        s.w = if s.w < self.min_w { self.min_w } else if s.w > self.max_w { self.max_w } else { s.w };
        s.h = if s.h < self.min_h { self.min_h } else if s.h > self.max_h { self.max_h } else { s.h };
        s
    }

    /// Whether relayout() was called on this item itself since it last asked.
    pub fn take_relayout_self(&mut self) -> bool {
        core::mem::replace(&mut self.relayout_self, false)
    }

    /// Where a hidden item would be, for a sibling anchored to it: a hidden item keeps a hidden
    /// item's geometry. Only its frame: nothing under it is arranged, and the first
    /// arrange once it is shown is a whole one.
    pub(crate) fn place_unshown(&mut self, r: Rect) {
        self.frame = r;
        self.placed_gen = 0;
    }

    /// What it holds and paints as a container (a suite reads a Frame's rim, a holder's clip).
    pub fn container(&self) -> Option<&Container> {
        match &self.kind {
            Kind::Item(c) | Kind::Rectangle(c) | Kind::Image(c, _) | Kind::Flickable(c, _) | Kind::Shape(c, _) | Kind::Canvas(c, _) | Kind::Loader(c, _) | Kind::Custom(c, _) => Some(c),
            _ => None,
        }
    }

    pub(crate) fn container_mut(&mut self) -> Option<&mut Container> {
        match &mut self.kind {
            Kind::Item(c) | Kind::Rectangle(c) | Kind::Image(c, _) | Kind::Flickable(c, _) | Kind::Shape(c, _) | Kind::Canvas(c, _) | Kind::Loader(c, _) | Kind::Custom(c, _) => Some(c),
            _ => None,
        }
    }

    /// The items it holds, in tree order (DIL's child_list()).
    pub fn kids(&self) -> &[ItemId] {
        match &self.kind {
            Kind::Item(c) | Kind::Rectangle(c) | Kind::Image(c, _) | Kind::Flickable(c, _) | Kind::Shape(c, _) | Kind::Canvas(c, _) | Kind::Loader(c, _) | Kind::Custom(c, _) => &c.children,
            Kind::VerticalLayout(b) | Kind::HorizontalLayout(b) => &b.children,
            Kind::GridLayout(g) => &g.children,
            Kind::Row(p) | Kind::Column(p) => &p.children,
            Kind::Flow(f) => &f.pos.children,
            Kind::Grid(g) => &g.pos.children,
            Kind::StackLayout(s) => &s.children,
            Kind::Text(_) | Kind::ScrollBar(_) | Kind::ShapePart(_) | Kind::TextInput(_) | Kind::Effect(_) | Kind::FontElem(_) => &[],
        }
    }

    /// None for a kind that holds nothing.
    pub(crate) fn kids_mut(&mut self) -> Option<&mut Vec<ItemId>> {
        Some(match &mut self.kind {
            Kind::Item(c) | Kind::Rectangle(c) | Kind::Image(c, _) | Kind::Flickable(c, _) | Kind::Shape(c, _) | Kind::Canvas(c, _) | Kind::Loader(c, _) | Kind::Custom(c, _) => &mut c.children,
            Kind::VerticalLayout(b) | Kind::HorizontalLayout(b) => &mut b.children,
            Kind::GridLayout(g) => &mut g.children,
            Kind::Row(p) | Kind::Column(p) => &mut p.children,
            Kind::Flow(f) => &mut f.pos.children,
            Kind::Grid(g) => &mut g.pos.children,
            Kind::StackLayout(s) => &mut s.children,
            Kind::Text(_) | Kind::ScrollBar(_) | Kind::ShapePart(_) | Kind::TextInput(_) | Kind::Effect(_) | Kind::FontElem(_) => return None,
        })
    }
}

/// Where the incremental pass put an item, and where laying out everything put it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutMismatch {
    pub item: ItemId,
    pub incremental: Rect,
    pub full: Rect,
}

/// What changes for every item at once, compared at the start of each pass. A component
/// keeps one.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LayoutEnv {
    pub scale: f32,
    pub px: f32,
    pub font_gen: u32,
    pub content_rev: u32,
    pub seen: bool,
}

/// An item a ParentAnimation's `via` holds on its way home.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Transit {
    pub item: ItemId,
    pub home: ItemId,
    pub at: i32,
    pub owner: u64,
}

/// The items of a screen, and what laying them out keeps.
#[derive(Debug)]
pub struct Tree {
    pub(crate) nodes: Arena<Node>,
    pub(crate) paint: PaintState,
    /// The payloads of the Texts (DECISIONS D13: big kinds in side arenas).
    pub(crate) texts: Arena<Text>,
    pub(crate) images: Arena<Image>,
    /// the vector icons the app registered (icons.rs)
    pub(crate) icons: Vec<&'static crate::icons::VectorIcon>,
    pub(crate) handlers: Arena<Handler>,
    pub(crate) flicks: rdil_core::used::Store<crate::flick::Flickable>,
    /// what hears of every Flickable's motion (a host's debug switch)
    pub(crate) flick_trace: Option<fn(&str)>,
    /// Controls that look for a view inside them hear when any Flickable is made (D62):
    /// each control's root and what it runs.
    pub(crate) flick_born: Vec<(ItemId, crate::input::Fire)>,
    /// Items watched for whether any of them can be seen (sight.rs): the item, what is
    /// run when the answer changes, and the answer at the last look.
    pub(crate) sight_watch: Vec<(ItemId, crate::input::Fire, bool)>,
    /// Pull to refresh's look as the style last gave it (flick.rs `pull::look`): every
    /// Flickable holds a copy, handed on when it changes ([`Tree::set_pull_look`]).
    pub(crate) pull_look: crate::flick::PullLook,
    /// EditableToolBars and their pieces (toolbar.rs): a row's measure and arrange reach them.
    pub(crate) toolbars: crate::toolbar::Toolbars,
    /// box layouts whose children an app orders itself (DIL's BoxLayout::order_fn)
    pub(crate) row_orders: Vec<crate::layouts::RowOrder>,
    /// Fires with no dispatcher to go out by, noted as they happen and delivered by
    /// [`crate::flick::deliver_notes`] (D62): a Flickable's born and gone, a gone item's
    /// tip going down, and what a component being taken apart could not place (D67).
    pub(crate) notes: Vec<(crate::input::Fire, crate::input::Args)>,
    /// How deep in taking components apart (generated `dil_destroy`): a fire then that
    /// finds no owner waits on `notes` (D67).
    pub(crate) tearing_down: u32,
    pub(crate) bars: rdil_core::used::Store<crate::scrollbar::ScrollBar>,
    pub(crate) edits: rdil_core::used::Store<crate::textinput::TextInput>,
    pub(crate) edit_state: crate::textinput::EditState,
    pub(crate) a11y: crate::a11y::A11yState,
    pub(crate) timers: crate::timer::Timers,
    /// the ListViews, by their Flickable item (listview.rs)
    pub(crate) views: crate::side::SideMap<crate::listview::ListView>,
    /// the TableViews, likewise (tableview.rs)
    pub(crate) tables: crate::side::SideMap<crate::tableview::TableView>,
    /// and the PathViews, by their Item (pathview.rs)
    pub(crate) paths: crate::side::SideMap<crate::pathview::PathView>,
    /// the add / move / populate transitions of positioners and views (view_transition.rs)
    pub(crate) transitioners: crate::side::SideMap<crate::view_transition::ViewTransitioner>,
    pub(crate) shapes: rdil_core::used::Store<crate::shapes::Shape>,
    pub(crate) parts: rdil_core::used::Store<crate::shapes::Part>,
    pub(crate) layers: crate::layer::LayerWorld,
    pub(crate) canvases: crate::canvas::CanvasWorld,
    /// Host elements' data-built content (dynamic.rs)
    /// (a SideMap: an app with no Host links none of dynamic.rs; R20, blank had 40 KB of it)
    pub(crate) hosts: crate::side::SideMap<Box<crate::dynamic::Host>>,
    /// the payloads of items other crates define (custom.rs)
    pub(crate) customs: rdil_core::Arena<Box<dyn crate::custom::CustomItem>>,
    /// Loaders with an onLoaded still to say
    pub(crate) loaders_waiting: Vec<ItemId>,
    /// what is rooted at an item a handle may name (created.rs)
    pub(crate) rooted: crate::side::ByItem<crate::created::Rooted>,
    /// Where each root in the overlay was written (DIL's Component::dil_overlay_parent_):
    /// a Popup's or a Dialog's root has no parent of its own, and its parent in the .dil is the
    /// element it is written in. By the root.
    pub(crate) overlay_parents: crate::side::ByItem<ItemId>,
    pub(crate) connections: Vec<crate::created::Connected>,
    /// (signal, receiver, function) of a global's signals
    pub(crate) global_connections: Vec<(u32, u32, u32)>,
    pub(crate) input: InputState,
    /// the Window elements' root items: what a drop is scoped by (drop.rs in_window)
    pub(crate) window_roots: Vec<ItemId>,
    /// the input session the tree is in, and the others' states while they are not (D69)
    pub(crate) session_active: crate::values::SessionId,
    pub(crate) sessions_parked: Vec<(crate::values::SessionId, crate::input::Parked)>,
    pub(crate) sessions_made: u32,
    pub(crate) tags: crate::reflect::Tags,
    pub(crate) focus: crate::focus::FocusState,
    pub(crate) drops: crate::drop::DropState,
    pub(crate) anims: Arena<crate::animation::Animation>,
    /// how many scopes deep a view is handing reused copies their new rows: a change made
    /// then is a jump, not a move (DIL's AnimSnapScope)
    pub(crate) anim_snap: u32,
    /// The lengths handlers wrote. Few items have any, so they are kept beside the tree,
    /// by item.
    wrote_px: crate::side::ByItem<Vec<WrotePx>>,
    /// What the items asked of the host since it last looked: the frame straight after
    /// this one, or one at a time.
    next_frame_wanted: bool,
    frame_wanted_at: Option<f64>,
    /// Numbers each arrange of a container that holds anchored children.
    pub(crate) pass: u32,
    pub(crate) transits: Vec<Transit>,
    /// fast frames (fast.rs)
    pub(crate) fast: crate::fast::FastState,
    incremental: bool,
    /// never 0, which is what "nothing kept" is
    layout_gen: u32,
    check: bool,
    checking: bool,
    mismatches: Vec<LayoutMismatch>,
    content_watch: Vec<ItemId>,
    place_watch: Vec<ItemId>,
    /// the paint stamps' clock; never 0
    paint_clock: u32,
    relayouts: u64,
    layout_requests: u32,
    content_revision: u32,
}

impl Drop for Tree {
    fn drop(&mut self) {
        // the pictures its Images hold are the frame thread's, shared: let go of them
        self.images_forget_all();
    }
}

impl Default for Tree {
    fn default() -> Tree {
        Tree::new()
    }
}

/// What an item hands down as it is arranged, as one value to compare.
fn mirror_bits(mirrored: bool, pass_mirror: bool, pass_inherit: bool) -> u8 {
    mirrored as u8 | (pass_mirror as u8) << 1 | (pass_inherit as u8) << 2
}

/// A place that is not a number -- `x: (w - width) / (n - 1)` while n is 1 -- is taken as
/// 0. Left as it was, the shift added it to every frame under the item, and a frame that
/// is NaN stays NaN whatever is added later.
fn finite_rect(r: &mut Rect) {
    if (r.x + r.y + r.w + r.h) * 0.0 == 0.0 {
        return; // false when any is NaN or infinite
    }
    for v in [&mut r.x, &mut r.y, &mut r.w, &mut r.h] {
        // (the subtraction is the test: NaN and the infinities do not give 0)
        #[allow(clippy::eq_op)]
        if *v - *v != 0.0 {
            *v = 0.0;
        }
    }
}

/// Whether a frame at `r` can be moved by adding the move to it: past about a million
/// pixels a float has no room for the fraction of a pixel a frame stands at. Such a move
/// is laid out anew instead.
fn near_enough_to_shift(r: &Rect) -> bool {
    const FAR: f32 = 1_048_576.0;
    r.x > -FAR && r.x < FAR && r.y > -FAR && r.y < FAR
}

/// The frame's tick: what an item does each frame beyond being laid out and painted -- a
/// picture taking its decode, a view moving, a DropArea hearing the drag. Hidden items are
/// not ticked. What fires in it calls the screen at once, through `d` (D29).
pub fn tick(cx: &mut Cx, id: ItemId, c: &Ctx, d: Dispatch<'_>) {
    match cx.tree.node_kind(id) {
        None | Some(Kind::Text(_)) => return,
        Some(Kind::ScrollBar(_)) => return cx.tree.bar_tick(id, c),
        Some(Kind::TextInput(_)) => return crate::textinput::tick(cx, d, id, c),
        Some(Kind::Item(_)) if cx.tree.timer_of(id).is_some() => crate::timer::tick(cx, d, id, c),
        Some(Kind::Image(..)) => cx.tree.image_tick(id),
        Some(Kind::Custom(..)) => cx.tree.custom_tick(id, c),
        Some(Kind::Flickable(..)) => {
            // (a view that is not shown moves nothing, and ticks nothing it holds)
            if !cx.tree.node_ticks(id).is_some_and(|n| n.0) {
                return;
            }
            crate::listview::tick(cx, &mut *d, id, c);
            crate::tableview::tick(cx, &mut *d, id, c);
            Tree::flick_tick(cx, id, c, &mut *d);
        }
        _ => {
            if cx.tree.is_drop_area(id) {
                crate::drop::tick(cx, &mut *d, id, c);
            }
            crate::pathview::tick(cx, &mut *d, id, c);
        }
    }
    if matches!(cx.tree.node_kind(id), Some(Kind::Loader(..))) {
        if cx.tree.hosts.contains_key(&id) {
            crate::dynamic::host_tick(cx, id, c);
            crate::dynamic::host_actions(cx, id, &mut *d);
        }
        crate::loader::fire_loaded(cx, id, d);
    }
    if matches!(cx.tree.node_kind(id), Some(Kind::FontElem(_))) {
        cx.tree.font_tick(id, c);
    }
    // Only the page shown moves on its own: pages share one rect. A Timer ticks wherever
    // it is.
    let shown = match cx.tree.node_kind(id) {
        Some(Kind::StackLayout(_)) => Some(cx.tree.stack_current(id)),
        _ => None,
    };
    // by index: a handler a tick runs may create into this container, which moves its
    // children
    let mut i = 0;
    while let Some(k) = cx.tree.child_at(id, i) {
        i += 1;
        let Some((visible, no_layout)) = cx.tree.node_ticks(k) else { continue };
        if visible && shown.is_none_or(|s| s == Some(k) || no_layout) {
            tick(cx, k, c, d);
        }
    }
    if matches!(cx.tree.node_kind(id), Some(Kind::Image(..))) {
        cx.tree.image_tick_after(id, c);
    }
    if matches!(cx.tree.node_kind(id), Some(Kind::Canvas(..))) {
        crate::canvas::tick(cx, id, c, d);
    }
}

impl Tree {
    pub fn new() -> Tree {
        Tree {
            nodes: Arena::new(),
            paint: PaintState::default(),
            texts: Arena::new(),
            images: Arena::new(),
            icons: Vec::new(),
            handlers: Arena::new(),
            flicks: Default::default(),
            flick_trace: None,
            flick_born: Vec::new(),
            sight_watch: Vec::new(),
            pull_look: Default::default(),
            toolbars: Default::default(),
            row_orders: Vec::new(),
            notes: Vec::new(),
            tearing_down: 0,
            bars: Default::default(),
            edits: Default::default(),
            edit_state: Default::default(),
            a11y: Default::default(),
            timers: Default::default(),
            views: Default::default(),
            tables: Default::default(),
            paths: Default::default(),
            transitioners: Default::default(),
            shapes: Default::default(),
            parts: Default::default(),
            layers: Default::default(),
            canvases: Default::default(),
            hosts: Default::default(),
            customs: rdil_core::Arena::new(),
            loaders_waiting: Vec::new(),
            rooted: Default::default(),
            overlay_parents: Default::default(),
            connections: Vec::new(),
            global_connections: Vec::new(),
            input: InputState::default(),
            window_roots: Vec::new(),
            session_active: crate::values::SessionId::MAIN,
            sessions_parked: Vec::new(),
            sessions_made: 0,
            tags: crate::reflect::Tags::default(),
            focus: crate::focus::FocusState::default(),
            drops: crate::drop::DropState::default(),
            anims: Arena::new(),
            anim_snap: 0,
            wrote_px: Default::default(),
            next_frame_wanted: false,
            frame_wanted_at: None,
            pass: 0,
            transits: Vec::new(),
            fast: crate::fast::FastState::default(),
            incremental: true,
            layout_gen: 1,
            check: false,
            checking: false,
            mismatches: Vec::new(),
            content_watch: Vec::new(),
            place_watch: Vec::new(),
            paint_clock: 1,
            relayouts: 0,
            layout_requests: 0,
            content_revision: 0,
        }
    }

    /// Makes an item, in no container yet.
    pub fn create(&mut self, kind: Kind) -> ItemId {
        ItemId(self.nodes.insert(Node::new(kind)))
    }

    /// An item going away: out of what holds it, and out of every list that names it.
    /// What it holds is not destroyed with it (its owner does that, child by child).
    pub fn destroy(&mut self, id: ItemId) {
        let Some(parent) = self.nodes.get(id.0).map(|n| n.parent) else { return };
        if let Some(p) = parent {
            self.relayout(p);
            if let Some(kids) = self.nodes.get_mut(p.0).and_then(|n| n.kids_mut()) {
                rdil_core::vecmap::remove_all(kids, id);
            }
        }
        rdil_core::vecmap::remove_all(&mut self.content_watch, id);
        rdil_core::vecmap::remove_all(&mut self.place_watch, id);
        self.transits.retain(|t| t.item != id);
        self.handlers_forget(id);
        self.flick_forget(id);
        self.toolbar_forget(id);
        if !self.row_orders.is_empty() {
            self.row_orders.retain(|o| o.row != id);
        }
        self.transitioners.remove(&id);
        if self.paths.remove(&id).is_some() {
            self.unwatch_placement(id);
        }
        self.bar_forget(id);
        self.shape_forget(id);
        self.effect_forget(id);
        self.canvas_forget(id);
        self.custom_forget(id);
        self.host_forget(id);
        rdil_core::vecmap::remove_all(&mut self.loaders_waiting, id);
        self.forget_connections(id);
        self.focus_forget(id);
        self.drop_forget(id);
        self.kinds_forget(id);
        self.wrote_px.remove(&id);
        self.overlay_parents.remove(&id);
        self.paint_forget(id);
        if self.nodes.get(id.0).is_some_and(|n| n.fast_target) || self.fast_holds(id) {
            self.fast_forget(id);
        }
        self.text_forget(id);
        self.edit_forget(id);
        self.a11y_forget(id);
        self.timer_forget(id);
        self.image_forget(id);
        self.nodes.remove(id.0);
    }

    pub fn get(&self, id: ItemId) -> Option<&Node> {
        self.nodes.get(id.0)
    }

    /// The item, to write its fields. Writing one that changes the layout is followed by
    /// [`Tree::relayout`] (generated code does both).
    pub fn get_mut(&mut self, id: ItemId) -> Option<&mut Node> {
        self.nodes.get_mut(id.0)
    }

    pub fn frame(&self, id: ItemId) -> Rect {
        self.nodes.get(id.0).map_or(Rect::default(), |n| n.frame)
    }

    /// A root in the overlay learns where it was written: a menu written in a button
    /// opens under that button (DIL's dil_set_overlay_parent_). None forgets it.
    pub fn set_overlay_parent(&mut self, root: ItemId, written_in: Option<ItemId>) {
        match written_in {
            Some(at) => {
                self.overlay_parents.insert(root, at);
            }
            None => {
                self.overlay_parents.remove(&root);
            }
        }
    }

    /// Where a root in the overlay was written, while that element is still there.
    pub fn overlay_parent(&self, root: ItemId) -> Option<ItemId> {
        self.overlay_parents.get(&root).copied().filter(|at| self.nodes.get(at.0).is_some())
    }

    /// Whether anything holds it: `parent ? ... : ...` on a component's root.
    pub fn has_parent(&self, id: ItemId) -> bool {
        self.nodes.get(id.0).is_some_and(|n| n.parent.is_some())
    }

    /// What holds `id` while it runs, as a rectangle: a component root's `parent`
    /// (DIL's parent_frame). A root in the overlay has no parent of its own, and its .dil
    /// parent is the element it is written in. Empty while nothing does.
    pub fn parent_frame(&self, id: ItemId) -> Rect {
        let Some(n) = self.nodes.get(id.0) else { return Rect::default() };
        match n.parent.or_else(|| self.overlay_parent(id)) {
            Some(p) => self.frame(p),
            None => Rect::default(),
        }
    }

    // ---- what a kind answers (DIL's virtuals) ----

    /// How many items it holds, in tree order.
    pub fn child_count(&self, id: ItemId) -> usize {
        self.nodes.get(id.0).map_or(0, |n| n.kids().len())
    }

    pub fn child_at(&self, id: ItemId, i: usize) -> Option<ItemId> {
        self.nodes.get(id.0).and_then(|n| n.kids().get(i).copied())
    }

    /// From the top of the item to the baseline of its first line of text, in px: what
    /// `anchors.baseline` lines up. 0 for anything that is not text.
    pub fn baseline(&self, id: ItemId) -> f32 {
        match self.nodes.get(id.0).map(|n| &n.kind) {
            Some(Kind::Text(_)) => self.text_baseline(id),
            Some(Kind::TextInput(_)) => self.edit_baseline(id),
            _ => 0.0,
        }
    }

    /// Whether it may be moved by moving its frame -- and its children's, when they say
    /// the same -- when what holds it shifts it without changing its size.
    fn shifts_by_frame(&self, id: ItemId) -> bool {
        // a Flickable's content's place is its own arrange's, and so is a bar's handle's
        !matches!(self.nodes.get(id.0).map(|n| &n.kind), Some(Kind::Flickable(..) | Kind::ScrollBar(_))) && self.effect_shifts(id)
    }

    /// Whether it shows `child`, one of the items it holds: false for the pages a
    /// StackLayout is not showing, which keep `visible` as written.
    pub fn shows(&self, id: ItemId, child: ItemId) -> bool {
        match self.nodes.get(id.0).map(|n| &n.kind) {
            Some(Kind::StackLayout(_)) => self.nodes.get(child.0).is_some_and(|k| k.no_layout) || self.stack_current(id) == Some(child),
            // an EditableToolBar's row: not a child it took out (toolbar.rs aside)
            Some(Kind::VerticalLayout(_) | Kind::HorizontalLayout(_)) => self.toolbar_shows(id, child),
            _ => true,
        }
    }

    /// The rect a fills_view child's view_background is placed on, when this item is a
    /// view that pins one (a ScrollView: its viewport).
    pub(crate) fn view_rect(&self, id: ItemId) -> Option<Rect> {
        self.flick_view_rect(id)
    }

    /// Something outside the tree that its size depends on may have changed -- a picture
    /// landed. Asked only of the items that asked to be (`watch_content`).
    fn content_changed(&mut self, id: ItemId) -> bool {
        match self.nodes.get(id.0).map(|n| &n.kind) {
            Some(Kind::Image(..)) => self.image_content_changed(id),
            Some(Kind::Custom(..)) => self.custom_content_changed(id),
            _ => false,
        }
    }

    /// An item wants the frame straight after this one (a picture still decoding, on a
    /// host that cannot be woken).
    pub fn want_next_frame(&mut self) {
        self.next_frame_wanted = true;
    }

    /// An item wants a frame at `time`, on the frame clock (an animation's next frame).
    pub fn want_frame_at(&mut self, time: f64) {
        self.frame_wanted_at = Some(self.frame_wanted_at.map_or(time, |t| t.min(time)));
    }

    /// What the items asked for since the host last took it: (the next frame, the earliest
    /// time one is wanted at).
    ///
    /// A frame only fast animations asked for counts as the next one, and
    /// [`Tree::fast_only`] then says the host may draw it with `fast::fast_frame`.
    pub fn take_frame_wants(&mut self) -> (bool, Option<f64>) {
        let next = std::mem::take(&mut self.next_frame_wanted);
        let fast = self.fast_take_wants(next);
        (next || fast, self.frame_wanted_at.take())
    }

    /// A view is handing a reused copy its new row: until `anim_snap_end`, an animated
    /// value told to change jumps.
    pub fn anim_snap_begin(&mut self) {
        self.anim_snap += 1;
    }
    pub fn anim_snap_end(&mut self) {
        self.anim_snap = self.anim_snap.saturating_sub(1);
    }
    pub fn anim_snapping(&self) -> bool {
        self.anim_snap > 0
    }

    pub(crate) fn node_kind(&self, id: ItemId) -> Option<&Kind> {
        self.nodes.get(id.0).map(|n| &n.kind)
    }

    pub(crate) fn node_ticks(&self, id: ItemId) -> Option<(bool, bool)> {
        self.nodes.get(id.0).map(|n| (n.visible, n.no_layout))
    }

    /// Where it puts its children moved since it last arranged them, without anything
    /// marking it -- a Flickable a finger dragged.
    fn placement_stale(&self, id: ItemId) -> bool {
        self.flick_placement_stale(id) || self.paths.get(&id).is_some_and(|p| p.placement_stale())
    }

    /// `measure` answered with what it worked out before, without measuring the content:
    /// for an item that keeps something from measuring that is read later.
    fn measure_reused(&mut self, id: ItemId, c: &Ctx, con: Constraints) {
        // contentWidth and lineCount read what was measured last: measured again, which
        // finds the lines it already has for that width and lays out nothing
        if matches!(self.nodes.get(id.0).map(|n| &n.kind), Some(Kind::Text(_))) {
            self.text_measure_content(id, c, con);
        }
    }

    /// The intrinsic size, before the common width/height/min/max rules apply.
    fn measure_content(&mut self, id: ItemId, c: &Ctx, con: Constraints) -> Size {
        // a PathView is a window onto a path: it takes the room it is given
        if self.paths.contains_key(&id) {
            return Size::default();
        }
        match self.nodes.get(id.0).map(|n| &n.kind) {
            Some(Kind::Item(_) | Kind::Rectangle(_) | Kind::Canvas(..) | Kind::Loader(..)) => self.container_measure_content(id, c, con),
            // (a Shape is a window onto coordinates, not a box around its contents)
            Some(Kind::Shape(..) | Kind::ShapePart(_)) => Size::default(),
            Some(Kind::Effect(_)) => self.effect_measure_content(id, c),
            Some(Kind::FontElem(_)) => Size::default(),
            Some(Kind::Image(..)) => self.image_measure_content(id, c, con),
            Some(Kind::Flickable(..)) => self.flick_measure_content(id, c, con),
            Some(Kind::ScrollBar(_)) => self.bar_measure_content(id, c, con),
            Some(Kind::VerticalLayout(_) | Kind::HorizontalLayout(_)) => self.box_measure_content(id, c, con),
            Some(Kind::GridLayout(_)) => self.grid_layout_measure_content(id, c, con),
            Some(Kind::Row(_) | Kind::Column(_)) => self.line_measure_content(id, c, con),
            Some(Kind::Flow(_)) => self.flow_measure_content(id, c, con),
            Some(Kind::Grid(_)) => self.grid_measure_content(id, c),
            Some(Kind::StackLayout(_)) => self.stack_measure_content(id, c, con),
            Some(Kind::Text(_)) => self.text_measure_content(id, c, con),
            Some(Kind::TextInput(_)) => self.edit_measure_content(id, c, con),
            Some(Kind::Custom(..)) => self.custom_measure_content(id, c, con),
            None => Size::default(),
        }
    }

    fn arrange(cx: &mut Cx, id: ItemId, c: &Ctx, r: Rect, d: Dispatch<'_>) {
        if cx.tree.paths.contains_key(&id) {
            return crate::pathview::arrange(cx, d, id, c, r);
        }
        match cx.tree.nodes.get(id.0).map(|n| &n.kind) {
            Some(Kind::Item(_) | Kind::Rectangle(_) | Kind::Image(..) | Kind::Shape(..) | Kind::Canvas(..) | Kind::Custom(..)) => Tree::container_arrange(cx, id, c, r, &mut *d),
            Some(Kind::Loader(..)) => Tree::loader_arrange(cx, id, c, r, &mut *d),
            Some(Kind::Flickable(..)) => Tree::flick_arrange(cx, id, c, r, &mut *d),
            Some(Kind::ScrollBar(_)) => Tree::bar_arrange(cx, id, c, r, &mut *d),
            Some(Kind::VerticalLayout(_) | Kind::HorizontalLayout(_)) => Tree::box_arrange(cx, id, c, r, &mut *d),
            Some(Kind::GridLayout(_)) => Tree::grid_layout_arrange(cx, id, c, r, &mut *d),
            Some(Kind::Row(_) | Kind::Column(_)) => Tree::line_arrange(cx, id, c, r, &mut *d),
            Some(Kind::Flow(_)) => Tree::flow_arrange(cx, id, c, r, &mut *d),
            Some(Kind::Grid(_)) => Tree::grid_arrange(cx, id, c, r, &mut *d),
            Some(Kind::StackLayout(_)) => Tree::stack_arrange(cx, id, c, r, &mut *d),
            Some(Kind::TextInput(_)) => cx.tree.edit_arrange(id, r),
            // (DIL's Item::arrange: the frame, and nothing under it)
            Some(Kind::Effect(_)) => Tree::effect_arrange(cx, id, c, r, &mut *d),
            Some(Kind::Text(_) | Kind::ShapePart(_) | Kind::FontElem(_)) => {
                if let Some(n) = cx.tree.nodes.get_mut(id.0) {
                    n.frame = r;
                }
            }
            None => {}
        }
    }

    /// The item's own width and height as written (a plain `height: 300`, bound or not), in
    /// px; None for a side that is not written -- `fill`, a percentage, its content. What a
    /// desktop host sizes its window to, as ApplicationWindow does.
    pub fn written_size(&self, id: ItemId) -> (Option<f32>, Option<f32>) {
        let Some(n) = self.nodes.get(id.0) else { return (None, None) };
        let w = (n.w_mode == SizeMode::Affine && n.w_frac == 0.0 && n.w_off >= 1.0).then_some(n.w_off);
        let h = (n.h_mode == SizeMode::Affine && n.h_frac == 0.0 && n.h_off >= 1.0).then_some(n.h_off);
        (w, h)
    }

    /// An instance's `width` (`vertical` false) or `height`, read from outside, in px,
    /// when its component's root gives itself a size (`height: col.height + 24`): that
    /// size, as a property is, while the root holds a plain one -- its implicit size
    /// when a state or layout made it something else.
    pub fn own_size(&mut self, id: ItemId, c: &Ctx, vertical: bool) -> f32 {
        if let Some(n) = self.nodes.get(id.0) {
            let plain = if vertical { n.h_mode == SizeMode::Affine && n.h_frac == 0.0 } else { n.w_mode == SizeMode::Affine && n.w_frac == 0.0 };
            if plain {
                return if vertical { n.h_off } else { n.w_off };
            }
        }
        let s = self.implicit_size(id, c);
        if vertical { s.h } else { s.w }
    }

    /// What the content would measure to with no constraints at all: DIL's implicitWidth /
    /// implicitHeight. Never under its own minimum or over its maximum.
    pub fn implicit_size(&mut self, id: ItemId, c: &Ctx) -> Size {
        match self.nodes.get(id.0).map(|n| &n.kind) {
            Some(Kind::VerticalLayout(_) | Kind::HorizontalLayout(_)) => return self.box_implicit_size(id, c),
            Some(Kind::Flow(_)) => return self.flow_implicit_size(id, c),
            Some(Kind::StackLayout(_)) => return self.stack_implicit_size(id, c),
            Some(Kind::Text(_)) => return self.text_implicit_size(id, c),
            Some(Kind::TextInput(_)) => return self.edit_implicit_size(id, c),
            _ => {}
        }
        let s = self.measure_content(id, c, Constraints::default());
        self.nodes.get(id.0).map_or(s, |n| n.implicit_bounded(s))
    }

    /// `visible` as it reads, which is inherited: false when the item is hidden, when
    /// anything holding it is, or when it is a page the thing holding it is not showing.
    pub fn effective_visible(&self, id: ItemId) -> bool {
        let mut at = Some(id);
        while let Some(it) = at {
            let Some(n) = self.nodes.get(it.0) else { return false };
            if !n.visible || n.parent.is_some_and(|p| !self.shows(p, it)) {
                return false;
            }
            at = n.parent;
        }
        true
    }

    /// `enabled` as it reads: false when the item, or anything holding it, is disabled.
    pub fn effective_enabled(&self, id: ItemId) -> bool {
        let mut at = Some(id);
        while let Some(it) = at {
            let Some(n) = self.nodes.get(it.0) else { return false };
            if !n.enabled {
                return false;
            }
            at = n.parent;
        }
        true
    }

    // ---- marks ----

    fn next_paint_stamp(&mut self) -> u32 {
        self.paint_clock = self.paint_clock.wrapping_add(1);
        if self.paint_clock == 0 {
            self.paint_clock = 1;
        }
        self.paint_clock
    }

    /// The item that has to hear about `it`: whatever holds it, or failing that, whatever
    /// arranges it without holding it.
    fn layout_up(&self, id: ItemId) -> Option<ItemId> {
        self.nodes.get(id.0).and_then(|n| n.parent.or(n.layout_owner))
    }

    /// `it`'s size may have changed: it, and everything holding it, are measured and
    /// arranged again at the next layout pass. What changes the layout changes the
    /// drawing: the same walk stamps it.
    pub fn relayout(&mut self, id: ItemId) {
        self.relayouts += 1;
        let stamp = self.next_paint_stamp();
        // bounded, so that an owner pointing back into the item's own subtree cannot hang
        // a frame
        let mut at = Some(id);
        for _ in 0..4096 {
            let Some(n) = at.and_then(|it| self.nodes.get_mut(it.0)) else { break };
            n.memo_gen = 0;
            n.memo_n = 0;
            n.arrange_dirty = true;
            n.paint_stamp = stamp;
            at = n.parent.or(n.layout_owner);
        }
    }

    /// Where `it` puts its children changed, but not its own size: it, and everything
    /// holding it, are arranged again.
    pub fn rearrange(&mut self, id: ItemId) {
        let stamp = self.next_paint_stamp();
        let mut at = Some(id);
        for _ in 0..4096 {
            let Some(n) = at.and_then(|it| self.nodes.get_mut(it.0)) else { break };
            n.arrange_dirty = true;
            n.paint_stamp = stamp;
            at = n.parent.or(n.layout_owner);
        }
    }

    /// What `it` draws, or anything under it, has changed: every recording holding it is
    /// made again. To the root every time, as relayout() walks.
    pub fn repaint(&mut self, id: ItemId) {
        let stamp = self.next_paint_stamp();
        let mut at = Some(id);
        for _ in 0..4096 {
            let Some(n) = at.and_then(|it| self.nodes.get_mut(it.0)) else { break };
            n.paint_stamp = stamp;
            at = n.parent.or(n.layout_owner);
        }
    }

    /// How many relayout() calls since the tree was made: a frame log's.
    pub fn relayout_count(&self) -> u64 {
        self.relayouts
    }

    /// How many items there are: a memory log's.
    pub fn item_count(&self) -> usize {
        self.nodes.len()
    }

    /// Everything is measured and arranged again: the scale, a font or the density changed.
    pub fn relayout_all(&mut self) {
        self.layout_gen = self.layout_gen.wrapping_add(1);
        if self.layout_gen == 0 {
            self.layout_gen = 1;
        }
        // everything laid out again may draw differently anywhere
        self.repaint_all();
    }

    /// Off, every pass lays out the whole tree. On by default.
    pub fn set_incremental_layout(&mut self, on: bool) {
        self.incremental = on;
        self.relayout_all();
    }

    pub fn incremental_layout(&self) -> bool {
        self.incremental
    }

    /// Moved by relayout_all(): what was measured or arranged before is not kept.
    pub fn layout_generation(&self) -> u32 {
        self.layout_gen
    }

    /// Moves whenever anything is marked to be laid out, arranged or painted again.
    pub fn layout_mark_clock(&self) -> u64 {
        (self.layout_gen as u64) << 32 | self.paint_clock as u64
    }

    /// A position the runtime wrote itself (a MouseArea dragging its target): the next
    /// frame lays the screen out again. The root compares the counter once a frame.
    pub fn request_layout(&mut self) {
        self.layout_requests = self.layout_requests.wrapping_add(1);
    }

    pub fn layout_requests(&self) -> u32 {
        self.layout_requests
    }

    /// Something items watch from outside the tree changed (a picture landed).
    /// Moved whenever something outside the tree that sizes depend on may have changed: a
    /// picture landed (the frame thread's own count, which every tree sees), or an item
    /// said its content did. What a component compares before it rests.
    pub fn content_revision(&self) -> u32 {
        let dynamic = if crate::dynamic::in_use() { crate::dynamic::revision() } else { 0 };
        self.content_revision.wrapping_add(crate::pictures::with(|p| p.revision())).wrapping_add(dynamic)
    }

    pub fn bump_content_revision(&mut self) {
        self.content_revision = self.content_revision.wrapping_add(1);
    }

    /// The start of a pass: whatever `env` says changed is made to be measured again --
    /// everything for the scale or a font, only the items watching it for a picture that
    /// landed.
    pub fn layout_begin(&mut self, c: &Ctx, env: &mut LayoutEnv) {
        // Hosts' content first: what loaded, attached at this scale, following the store --
        // laid out in this same pass, as DIL's Host shows a tree at once
        if !self.hosts.is_empty() {
            crate::dynamic::hosts_before_layout(self, c.scale);
        }
        let fonts = rdil_render::font::generation();
        if !env.seen || env.scale != c.scale || env.px != c.px || env.font_gen != fonts {
            // the first pass lays out everything anyway: every item starts marked
            if env.seen {
                self.relayout_all();
            }
            env.scale = c.scale;
            env.px = c.px;
            env.font_gen = fonts;
        }
        env.seen = true;
        // (a picture landing moves the frame thread's own count: every tree sees it)
        let content = self.content_revision();
        if env.content_rev != content {
            env.content_rev = content;
            for it in self.content_watch.clone() {
                if self.content_changed(it) {
                    self.relayout(it);
                }
            }
        }
        // a position a finger or a handler moved since the content was placed
        for it in self.place_watch.clone() {
            if self.placement_stale(it) {
                self.rearrange(it);
            }
        }
    }

    /// Items whose size depends on something outside the tree (an Image's picture).
    pub fn watch_content(&mut self, id: ItemId) {
        self.content_watch.push(id);
    }

    pub fn unwatch_content(&mut self, id: ItemId) {
        if let Some(i) = self.content_watch.iter().position(|&k| k == id) {
            self.content_watch.swap_remove(i);
        }
    }

    /// Items that move their children on their own between passes (a Flickable).
    pub fn watch_placement(&mut self, id: ItemId) {
        self.place_watch.push(id);
    }

    pub fn unwatch_placement(&mut self, id: ItemId) {
        if let Some(i) = self.place_watch.iter().position(|&k| k == id) {
            self.place_watch.swap_remove(i);
        }
    }

    // ---- the check ----

    pub fn set_layout_check(&mut self, on: bool) {
        self.check = on;
    }

    pub fn layout_check(&self) -> bool {
        self.check
    }

    pub fn layout_check_begin(&mut self) {
        self.relayout_all();
        self.checking = true;
    }

    pub fn layout_check_end(&mut self) {
        self.checking = false;
    }

    pub fn layout_mismatches(&self) -> &[LayoutMismatch] {
        &self.mismatches
    }

    pub fn clear_layout_mismatches(&mut self) {
        self.mismatches.clear();
    }

    // ---- lengths a handler wrote ----
    //
    // A length is kept in pixels: a binding works it out again when the display's scale
    // changes, but one a handler assigned (`box.width = 200`, a splitter put back from the
    // settings) replaced its binding and was left in the pixels of the scale it was
    // written at -- on a window dragged to a monitor of another DPI everything followed
    // but what handlers had sized. Generated code says so after each such write, with the
    // field and the scale its pixels are for, and the item brings them to the frame's
    // scale the next time it is measured or arranged.

    /// `field` of `id` was just written by a handler, in the pixels of `scale`. `field`
    /// reaches the length from the tree (where DIL keeps a pointer to it).
    pub fn wrote_px(&mut self, id: ItemId, field: PxField, scale: f32) {
        if scale.is_nan() || scale <= 0.0 || self.nodes.get(id.0).is_none() {
            return;
        }
        let at = field(self, id) as *const f32 as usize;
        let value = *field(self, id);
        let mut v = self.wrote_px.remove(&id).unwrap_or_default();
        // the same length, however it was reached: where it is now says so
        match v.iter().position(|w| (w.at)(self, id) as *const f32 as usize == at) {
            Some(i) => (v[i].scale, v[i].value) = (scale, value),
            None => v.push(WrotePx { at: field, scale, value }),
        }
        self.wrote_px.insert(id, v);
        if let Some(n) = self.nodes.get_mut(id.0) {
            n.wrote_px = true;
        }
    }

    pub(crate) fn rescale_wrote_px(&mut self, id: ItemId, scale: f32) {
        if scale.is_nan() || scale <= 0.0 {
            return;
        }
        let Some(mut v) = self.wrote_px.remove(&id) else { return };
        for w in &mut v {
            if w.scale != scale {
                // Only while it is still what the handler left: a binding of the component
                // it belongs to, an animation or a state may have given it since, at a
                // scale of their own.
                let at = (w.at)(self, id);
                if *at == w.value {
                    *at *= scale / w.scale;
                    w.value = *at;
                }
                w.scale = scale;
            }
        }
        self.wrote_px.insert(id, v);
    }

    // ---- the two passes ----

    /// "How big would you like to be?" Answers from what it worked out before when nothing
    /// under the item has changed since and it is asked with the same constraints.
    pub fn measure(&mut self, id: ItemId, c: &Ctx, con: Constraints) -> Size {
        if self.nodes.get(id.0).is_some_and(|n| n.wrote_px) {
            self.rescale_wrote_px(id, c.scale);
        }
        let (generation, incremental) = (self.layout_gen, self.incremental);
        let Some(n) = self.nodes.get_mut(id.0) else { return Size::default() };
        if incremental && n.memo_gen == generation {
            for i in 0..n.memo_n as usize {
                if n.memo[i].con == con {
                    n.cached = n.memo[i].size;
                    let s = n.cached;
                    self.measure_reused(id, c, con);
                    return s;
                }
            }
        } else if n.memo_gen != generation {
            n.memo_gen = generation;
            n.memo_n = 0;
        }

        let s = self.measure_uncached(id, c, con);

        // kept unless something marked the item while it was being measured
        if let Some(n) = self.nodes.get_mut(id.0)
            && incremental
            && n.memo_gen == generation
        {
            let at = if n.memo_n < 2 {
                n.memo_n += 1;
                n.memo_n - 1
            } else {
                n.memo_next
            };
            n.memo[at as usize] = MeasureMemo { con, size: s };
            n.memo_next = at ^ 1;
        }
        s
    }

    fn measure_uncached(&mut self, id: ItemId, c: &Ctx, con: Constraints) -> Size {
        let Some(n) = self.nodes.get(id.0) else { return Size::default() };
        let (w_mode, h_mode, w_frac, w_off, h_frac, h_off) = (n.w_mode, n.h_mode, n.w_frac, n.w_off, n.h_frac, n.h_off);
        let (min_w, max_w, min_h, max_h, implicit_w, implicit_h) = (n.min_w, n.max_w, n.min_h, n.max_h, n.implicit_w, n.implicit_h);

        // Narrow what the content sees by our own explicit size and caps first, so a Text
        // inside a `width: 200` box wraps at 200 rather than at whatever the parent
        // happened to offer. An explicit size inside an Item is kept whatever the Item's
        // own size: see Constraints::reference.
        let own_w = con.reference && w_mode == SizeMode::Affine;
        let own_h = con.reference && h_mode == SizeMode::Affine;
        let mut inner = Constraints { min_w: 0.0, min_h: 0.0, max_w: if own_w { max_w } else { con.max_w.min(max_w) }, max_h: if own_h { max_h } else { con.max_h.min(max_h) }, reference: false };
        if w_mode == SizeMode::Affine {
            inner.max_w = inner.max_w.min(affine(w_frac, w_off, con.max_w));
        }
        if h_mode == SizeMode::Affine {
            inner.max_h = inner.max_h.min(affine(h_frac, h_off, con.max_h));
        }

        let mut nat = self.measure_content(id, c, inner);
        if implicit_w >= 0.0 {
            nat.w = implicit_w;
        }
        if implicit_h >= 0.0 {
            nat.h = implicit_h;
        }
        let mut w = match w_mode {
            SizeMode::Affine => affine(w_frac, w_off, con.max_w),
            SizeMode::Content => nat.w,
            SizeMode::Fill => {
                if bounded(con.max_w) {
                    con.max_w
                } else {
                    nat.w
                }
            }
        };
        let mut h = match h_mode {
            SizeMode::Affine => affine(h_frac, h_off, con.max_h),
            SizeMode::Content => nat.h,
            SizeMode::Fill => {
                if bounded(con.max_h) {
                    con.max_h
                } else {
                    nat.h
                }
            }
        };
        w = fit(w, min_w.max(con.min_w), if own_w { max_w } else { max_w.min(con.max_w) });
        h = fit(h, min_h.max(con.min_h), if own_h { max_h } else { max_h.min(con.max_h) });
        let s = Size { w, h };
        if let Some(n) = self.nodes.get_mut(id.0) {
            n.cached = s;
        }
        s
    }

    fn shift_ok(&self, id: ItemId, depth: i32) -> bool {
        if !self.shifts_by_frame(id) || depth > 512 {
            return false;
        }
        (0..self.child_count(id)).all(|i| self.child_at(id, i).is_none_or(|k| self.shift_ok(k, depth + 1)))
    }

    fn shift_by(&mut self, id: ItemId, dx: f32, dy: f32, generation: u32) {
        let Some(n) = self.nodes.get_mut(id.0) else { return };
        n.frame.x += dx;
        n.frame.y += dy;
        if n.placed_gen == generation {
            n.placed.x += dx;
            n.placed.y += dy;
        }
        for i in 0..self.child_count(id) {
            if let Some(k) = self.child_at(id, i) {
                self.shift_by(k, dx, dy, generation);
            }
        }
    }

    fn forget_placed(&mut self, id: ItemId, depth: i32) {
        let Some(n) = self.nodes.get_mut(id.0) else { return };
        n.placed_gen = 0;
        if depth > 512 {
            return;
        }
        for i in 0..self.child_count(id) {
            if let Some(k) = self.child_at(id, i) {
                self.forget_placed(k, depth + 1);
            }
        }
    }

    /// A move inside what holds it is new drawing only for the holder: what it and all it
    /// holds recorded is relative to their corners.
    fn note_paint_rel(&mut self, id: ItemId, resized: bool) {
        let up = self.layout_up(id);
        let Some(frame) = self.nodes.get(id.0).map(|n| n.frame) else { return };
        let up_frame = up.and_then(|u| self.nodes.get(u.0)).map(|u| u.frame);
        let rel = match up_frame {
            Some(u) => Vec2 { x: frame.x - u.x, y: frame.y - u.y },
            None => Vec2 { x: frame.x, y: frame.y },
        };
        let was = self.nodes.get(id.0).map(|n| n.paint_rel);
        if resized {
            self.repaint(id);
        } else if let (Some(u), Some(was)) = (up.filter(|_| up_frame.is_some()), was)
            && (rel.x != was.x || rel.y != was.y)
        {
            self.repaint(u);
        }
        if let Some(n) = self.nodes.get_mut(id.0) {
            n.paint_rel = rel;
        }
    }

    /// What a container calls to place a child: arrange(), unless nothing under the child
    /// has changed since it was last arranged at exactly `r`, with the same mirroring --
    /// then its frame, and everything under it, already is what arrange() would make it.
    pub fn arrange_to(cx: &mut Cx, id: ItemId, c: &Ctx, mut r: Rect, d: Dispatch<'_>) {
        if cx.tree.nodes.get(id.0).is_some_and(|n| n.wrote_px) {
            cx.tree.rescale_wrote_px(id, c.scale);
        }
        finite_rect(&mut r);
        let (generation, incremental) = (cx.tree.layout_gen, cx.tree.incremental);
        let Some(n) = cx.tree.nodes.get(id.0) else { return };
        let mir = mirror_bits(n.mirrored, n.pass_mirror, n.pass_inherit);
        let clean = incremental && !n.arrange_dirty && n.placed_gen == generation && n.placed_mirror == mir;
        if clean && n.placed == r {
            // where it was, but what holds it may have moved: its place in the holder's
            // recording is then new drawing for the holder
            cx.tree.note_paint_rel(id, false);
            return;
        }

        // Moved, the same size, nothing changed under it: shifted. Each shift adds the
        // step to every frame under it, and the steps of a move out and back do not cancel
        // in floats. Back where the last whole arrange put it, the subtree is arranged
        // anew, so it rests exactly where it began.
        let (placed, arranged_at) = (n.placed, n.arranged_at);
        let shift_fits = clean && placed.w == r.w && placed.h == r.h && near_enough_to_shift(&placed) && near_enough_to_shift(&r) && cx.tree.shift_ok(id, 0);
        if shift_fits && r.x == arranged_at.x && r.y == arranged_at.y {
            cx.tree.forget_placed(id, 0);
        } else if shift_fits {
            cx.tree.shift_by(id, r.x - placed.x, r.y - placed.y, generation);
            cx.tree.note_paint_rel(id, false);
            return;
        }

        // cleared before, so that a mark made while it arranges -- by something under it
        // -- is still there afterwards
        let Some(n) = cx.tree.nodes.get_mut(id.0) else { return };
        n.arrange_dirty = false;
        n.placed = r;
        n.placed_mirror = mir;
        n.placed_gen = generation;
        n.arranged_at = Vec2 { x: r.x, y: r.y };
        let before = n.frame;
        Tree::arrange(cx, id, c, r, &mut *d);
        let Some(frame) = cx.tree.nodes.get(id.0).map(|n| n.frame) else { return };
        if cx.tree.checking && frame != before && cx.tree.mismatches.len() < 256 {
            cx.tree.mismatches.push(LayoutMismatch { item: id, incremental: before, full: frame });
        }
        // a new size is new drawing for the item; a move inside what holds it is new
        // drawing only for the holder
        cx.tree.note_paint_rel(id, frame.w != before.w || frame.h != before.h);
    }

    /// arrange() itself, whatever was kept: what a whole pass over a hand-built tree calls
    /// on its root.
    pub fn arrange_whole(cx: &mut Cx, id: ItemId, c: &Ctx, r: Rect, d: Dispatch<'_>) {
        Tree::arrange(cx, id, c, r, &mut *d);
    }

    /// Lays a root out into `r`, as a component's layout() does: measured against the
    /// rectangle, handed no mirroring but the language's (a right-to-left one mirrors a
    /// root that wrote no LayoutMirroring: dilc's dil_lay_out_; it was left out, so only
    /// popups followed the language -- found by the mirror suite, 2026-12-09), arranged.
    pub fn layout_root(cx: &mut Cx, root: ItemId, c: &Ctx, r: Rect, d: Dispatch<'_>) {
        let _t = crate::phase::layout_timer();
        cx.tree.measure(root, c, Constraints { max_w: r.w, max_h: r.h, ..Constraints::default() });
        if let Some(n) = cx.tree.nodes.get_mut(root.0) {
            n.resolve_mirror(false, false);
            n.apply_language_mirror_default(rdil_text::i18n::is_rtl(&rdil_text::i18n::current_language()));
        }
        Tree::arrange_to(cx, root, c, r, &mut *d);
    }
}
