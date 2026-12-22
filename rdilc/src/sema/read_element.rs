//! Reading a property of an element (dil_sema.cpp 30429..31047): read_element(),
//! block_prop_owner(), block_prop_read(), sees_block_element(), element_named(); with the
//! helpers it leans on from elsewhere in dilc: kids() (16173), holds_instance() (40260),
//! needs_group() (21231), anchor_edge_index() (23299), wrote() (27637), copy_handle_type()
//! and in_binding() (34914).

use super::declare::handle_type;
use super::element_tables::{find_spec, is_clip_radius, is_pointer_handler, takes_transform};
use super::elements::*;
use super::env::Env;
use super::info::{GeoRead, Slot};
use super::lookup::find_id;
use super::run::Sema;
use super::tail::{spec_type, unreadable_sink};
use super::{PropSpec, Sink, SpecRef};
use crate::ast::*;

/// Per function of the component being checked: what its own body reads and calls, and the
/// first thing it writes; then, closed over the call graph, everything it reads and whether
/// it writes through any call (dilc's FnInfo).
#[derive(Clone, Debug, Default)]
pub struct FnInfo {
    pub reads: Slot,
    pub calls: Vec<i32>,
    /// "assigns 'taps'", or empty
    pub writes: String,
    pub all: Slot,
    /// ...or "calls 'bump', which assigns 'taps'"
    pub all_writes: String,
    /// The first property assignment, apart from the first reason of any kind above: a
    /// function that calls native C++ and then assigns still says it assigns
    /// (onDestruction asks only this, S3-8).
    pub assigns: String,
    pub all_assigns: String,
}

/// An element's children with repeated blocks opened out and the things that are not
/// really elements left out, which is what the layout model and the generated child list
/// both want.
pub fn kids(f: &File, e: ElemId) -> Vec<ElemId> {
    let mut out = Vec::new();
    for &ch in &f.elem(e).children {
        let c = f.elem(ch);
        if c.pseudo || is_pointer_handler(&c.kind) || !c.attached_as.is_empty() || c.detached {
            continue;
        }
        if !c.repeat {
            out.push(ch);
            continue;
        }
        out.extend(c.children.iter().copied());
    }
    out
}

/// Whether an element is, or holds, an instance (whose measure settles a level late).
pub fn holds_instance(f: &File, el: ElemId) -> bool {
    f.elem(el).instance_of.is_some() || kids(f, el).into_iter().any(|ch| holds_instance(f, ch))
}

/// What reading or writing `name` on `el` needs the element to keep: the group the
/// property lives in (dilc review 2026-11-14c). Not `accessible`: an element with one is a
/// node of the accessibility tree, which a read must not make of it.
pub fn needs_group(f: &mut File, el: ElemId, name: &str) {
    let tt = takes_transform(kind_of(f, f.elem(el)));
    let x = f.elem_mut(el);
    if name.starts_with("Drag.") {
        x.has_drag = true;
    }
    if name.starts_with("Keys.") {
        x.has_keys = true;
    }
    if name.starts_with("KeyNavigation.") {
        x.has_keynav = true;
    }
    if name.starts_with("anchors.") {
        x.has_anchors = true;
    }
    if name.starts_with("Layout.") {
        x.has_layout = true;
    }
    if (name.starts_with("layer.") || is_clip_radius(name)) && tt {
        x.has_layer = true;
    }
}

pub fn anchor_edge_index(which: u8) -> i32 {
    b"lrhtbvB".iter().position(|&c| c == which).map_or(-1, |i| i as i32)
}

/// What a copy of a block is, as a handle: an instance of a component when that is what
/// the block makes, and otherwise an Item.
pub fn copy_handle_type(f: &File, blk: ElemId) -> Type {
    if let Some(&root) = f.elem(blk).children.first()
        && let Some(c) = f.elem(root).instance_of
    {
        return handle_type(&f.components[c.idx()].name, Some(c));
    }
    handle_type("Item", None)
}

/// A binding: something recording reads that is not a function's body.
pub fn in_binding(env: &Env) -> bool {
    env.slot.is_some() && env.fn_ < 0
}

/// The element a block around `at` makes that declares `name`, innermost first, or None.
pub fn block_prop_owner(f: &File, at: Option<ElemId>, name: &str) -> Option<ElemId> {
    let mut rep = at.and_then(|x| f.elem(x).owning_repeat);
    while let Some(r) = rep {
        if let Some(&root) = f.elem(r).children.first()
            && f.elem(root).block_props.iter().any(|bp| bp.name == name)
        {
            return Some(root);
        }
        rep = f.elem(r).owning_repeat;
    }
    None
}

/// Whether code running at `env` can name `el`: anything not in a block, and what is in a
/// block around the code.
pub fn sees_block_element(f: &File, env: &Env, el: ElemId) -> bool {
    let Some(own) = f.elem(el).owning_repeat else { return true };
    let mut r = env.elem.and_then(|x| f.elem(x).owning_repeat);
    while let Some(x) = r {
        if x == own {
            return true;
        }
        r = f.elem(x).owning_repeat;
    }
    false
}

static K_DRAG_ACTIVE_READ: PropSpec = PropSpec {
    name: "Drag.active",
    ty: TypeKind::Bool,
    length: false,
    geometry: false,
    sink: Sink::Poll,
    field: "drag_attached_active()",
    elem: TypeKind::Unknown,
    enum_type: None,
    native: None,
};
static K_FILL_W: PropSpec = PropSpec { name: "Layout.fillWidth", field: "layout_fill_w()", ..K_DRAG_ACTIVE_READ };
static K_FILL_H: PropSpec = PropSpec { name: "Layout.fillHeight", field: "layout_fill_h()", ..K_DRAG_ACTIVE_READ };
static K_MIRROR: PropSpec = PropSpec { name: "LayoutMirroring.enabled", field: "mirrored()", ..K_DRAG_ACTIVE_READ };
static K_EDGE_READ: [PropSpec; 7] = [
    PropSpec { name: "anchors.left", field: "anchored_edge(0)", ..K_DRAG_ACTIVE_READ },
    PropSpec { name: "anchors.right", field: "anchored_edge(1)", ..K_DRAG_ACTIVE_READ },
    PropSpec { name: "anchors.horizontalCenter", field: "anchored_edge(2)", ..K_DRAG_ACTIVE_READ },
    PropSpec { name: "anchors.top", field: "anchored_edge(3)", ..K_DRAG_ACTIVE_READ },
    PropSpec { name: "anchors.bottom", field: "anchored_edge(4)", ..K_DRAG_ACTIVE_READ },
    PropSpec { name: "anchors.verticalCenter", field: "anchored_edge(5)", ..K_DRAG_ACTIVE_READ },
    PropSpec { name: "anchors.baseline", field: "anchored_edge(6)", ..K_DRAG_ACTIVE_READ },
];

impl Sema<'_> {
    /// The record of what the function being checked writes: its first write of any kind,
    /// and its first assignment.
    pub fn wrote(&mut self, env: &Env, what: &str) {
        if env.fn_ >= 0 {
            let fi = &mut self.fns[env.fn_ as usize];
            if fi.writes.is_empty() {
                fi.writes = what.into();
            }
            if fi.assigns.is_empty() && (what.starts_with("assigns '") || what.starts_with("changes '")) {
                fi.assigns = what.into();
            }
        }
        if let Some(w) = env.writes_out
            && self.scratch.strings[w].is_empty()
        {
            self.scratch.strings[w] = what.into();
        }
    }

    pub fn block_prop_read(&mut self, f: &mut File, e: &mut Expr, root: ElemId, name: &str, env: &mut Env) -> Type {
        if let Some(i) = f.elem(root).block_props.iter().position(|bp| bp.name == name) {
            let bp = &f.elem(root).block_props[i];
            e.r#ref = Ref::BlockProp;
            e.ref_elem = Some(root);
            e.prop_index = i as i32;
            e.text = name.into();
            let (slot, ty) = (bp.slot, bp.ty.clone());
            if let Some(at) = env.slot
                && slot >= 0
            {
                self.slot_mut(at).deps.push(slot);
            }
            e.ty = ty;
            return e.ty.clone();
        }
        e.ty = Type::default();
        e.ty.clone()
    }

    /// The element a qualifier names, or None: an id, `parent`, or the component itself by
    /// its name or its root's id.
    pub fn element_named(&self, f: &File, q: &str, env: &Env) -> Option<ElemId> {
        if q == "parent" {
            return env.elem.and_then(|x| f.elem(x).parent);
        }
        let c = &f.components[env.comp?.idx()];
        let root = c.root;
        if q == c.name || root.is_some_and(|r| f.elem(r).has_id(q)) {
            return root;
        }
        if !env.info {
            return None;
        }
        find_id(f, self.current_info.as_ref()?, q, env.elem)
    }

    /// Resolves `name` as something readable on `el` and records the read in the binding
    /// being checked. Returns false, touching nothing, when `el` has no such name.
    pub fn read_element(&mut self, f: &mut File, e: &mut Expr, el: ElemId, name: &str, env: &mut Env) -> bool {
        let s = env.slot;

        // A component's own property shadowing one of DIL's own on its root.
        if let Some(c) = env.comp
            && f.components[c.idx()].root == Some(el)
            && dil_only_name(name)
            && f.components[c.idx()].props.iter().any(|p| p.name == name)
        {
            return false;
        }

        // An element inside a repeated block exists once per copy, so it can only be named
        // from inside that block.
        if !sees_block_element(f, env, el) {
            self.d.error(
                e.loc,
                format!("'{}' is inside a repeated block, and there is one of it per copy; it can only be read from inside that block", element_name(f.elem(el))),
            );
            e.ty = Type::default();
            return true;
        }
        if f.elem(el).block_props.iter().any(|bp| bp.name == name) {
            self.block_prop_read(f, e, el, name, env);
            return true;
        }

        if f.elem(el).view_role != 0 || f.elem(el).view_top.is_some() {
            self.d.error(e.loc, format!("'{}' is played again for each item its positioner moves, so there is nothing in it to read", element_name(f.elem(el))));
            e.ty = Type::default();
            return true;
        }

        // A StateGroup: its `state`, which is a property of the component.
        if f.elem(el).kind == "StateGroup" {
            let machine = f.elem(el).machine;
            if name != "state" || machine < 0 || !env.info {
                return false;
            }
            let p = self.current_info.as_ref().and_then(|i| i.machines[machine as usize].prop).expect("a machine's property");
            let pn = self.prop_decl(f, p).name.clone();
            if !self.component_prop(f, e, env, &pn) {
                return false;
            }
            e.text = pn;
            return true;
        }

        let kind = kind_of(f, f.elem(el)).to_string();
        // A handler is not in the picture, so it has no rectangle to read. Its parent's is
        // the one it watches.
        let is_handler = f.elem(el).is_handler;
        if is_handler || !f.elem(el).attached_as.is_empty() {
            let geometry = matches!(name, "x" | "y" | "width" | "height" | "implicitWidth" | "implicitHeight");
            if geometry {
                let wk = written_kind(f.elem(el));
                let m = if is_handler {
                    format!("'{name}' is geometry, and a {wk} has none; read it on the element the handler is in")
                } else {
                    format!("'{name}' of a {wk} is placed by what it is attached to, and cannot be read")
                };
                self.d.error(e.loc, m);
                e.ty = Type::default();
                return true; // said once, rather than as an unknown property too
            }
            if find_spec(&kind, name).is_none() {
                return false;
            }
        } else {
            let geo = match name {
                "x" => b'x',
                "y" => b'y',
                "width" => b'w',
                "height" => b'h',
                _ => 0,
            };
            if let Some(t) = self.read_geometry(f, e, el, name, geo, env, s) {
                return t;
            }
        }

        // Checked before the general "an instance's own property" lookup below: a
        // component that gives itself a property or alias of one of these names
        // (an app's port's PanelFlow.contentWidth, say) means that one, not this fallback.
        let inst = f.elem(el).instance_of;
        if let Some(ic) = inst
            && matches!(name, "offset" | "contentWidth" | "contentHeight")
            && instance_prop(f, f.elem(el), name).is_none()
        {
            // What a parent sees of an instance is a plain item, so a scroll position has
            // to be handed out by the component itself.
            self.d.error(
                e.loc,
                format!("'{name}' is not visible on an instance of {}; give that component a property of its own that exposes it", f.components[ic.idx()].name),
            );
            e.ty = Type::default();
            return true;
        }

        // Where a Flickable's content is, polled after every frame, and how big it is,
        // which is also where its children reach.
        if flick_kind(&kind) && inst.is_none() && matches!(name, "contentX" | "contentY" | "contentWidth" | "contentHeight") {
            e.r#ref = Ref::Scroll;
            e.ref_elem = Some(el);
            e.ref_what = match name {
                "contentX" => b'x',
                "contentY" => b'y',
                "contentWidth" => b'w',
                _ => b'h',
            };
            if let Some(at) = s {
                let ss = *self.scroll_slot.get(&el).expect("a Flickable's scroll slot");
                let w = e.ref_what;
                let sl = self.slot_mut(at);
                sl.deps.push(0);
                sl.deps.push(ss);
                if w == b'w' || w == b'h' {
                    sl.geo_reads.push(GeoRead { elem: Some(el), what: if w == b'w' { b'W' } else { b'H' }, ..GeoRead::default() });
                }
            }
            e.ty = Type::of(TypeKind::Real);
            return true;
        }

        if kind == "ScrollView" && inst.is_none() && matches!(name, "offset" | "contentWidth" | "contentHeight") {
            e.r#ref = Ref::Scroll;
            e.ref_elem = Some(el);
            e.ref_what = match name {
                "offset" => b'o',
                "contentWidth" => b'w',
                _ => b'h',
            };
            if let Some(at) = s {
                let w = e.ref_what;
                let ss = if w == b'o' { *self.scroll_slot.get(&el).expect("a ScrollView's scroll slot") } else { 0 };
                let sl = self.slot_mut(at);
                sl.deps.push(0);
                if w == b'o' {
                    sl.deps.push(ss);
                } else {
                    sl.geo_reads.push(GeoRead { elem: Some(el), what: if w == b'w' { b'W' } else { b'H' }, ..GeoRead::default() });
                }
            }
            e.ty = Type::of(TypeKind::Real);
            return true;
        }

        // An instance's own property, as its component declared it.
        if let Some(ip) = instance_prop(f, f.elem(el), name) {
            e.r#ref = Ref::ElemProp;
            e.ref_elem = Some(el);
            e.ref_spec = None;
            // A grouped property is read with a dot and is one flat property underneath,
            // which is what the getter is called.
            e.text = ip.name.clone();
            // An alias to the geometry inside a component is still geometry: what it
            // reports is the box this parent's layout gave the instance, so it depends on
            // layout like any other geometry read.
            let geom = ip.is_alias && matches!(ip.alias_geom, b'x' | b'y' | b'w' | b'h');
            let (ag, ty) = (ip.alias_geom, ip.ty.clone());
            if let Some(at) = s {
                let sl = self.slot_mut(at);
                if geom {
                    sl.geo_reads.push(GeoRead { elem: Some(el), what: ag, ..GeoRead::default() });
                    sl.deps.push(0); // converted to dp
                } else {
                    sl.prop_reads.push((el, name.into()));
                }
            }
            e.ty = ty;
            return true;
        }

        // A ListView's current row, as a handle.
        if inst.is_none() && (view_kind(&f.elem(el).kind) || f.elem(el).kind == "PathView") && name == "currentItem" {
            if in_binding(env) {
                self.d.error(e.loc, "a ListView's currentItem is a handle, which a binding cannot follow; read it in a handler, or bind to currentIndex");
                e.ty = Type::default();
                return true;
            }
            let blk = f.elem(el).children.iter().rev().copied().find(|&ch| f.elem(ch).in_view);
            e.r#ref = Ref::Handle;
            e.ref_what = b'u';
            e.ref_elem = Some(el);
            e.ty = blk.map_or_else(|| handle_type("Item", None), |b| copy_handle_type(f, b));
            self.wrote(env, "reads a ListView's currentItem");
            return true;
        }

        // What a Loader shows, as a handle.
        if kind == "Loader" && name == "item" {
            if in_binding(env) {
                self.d.error(e.loc, "a Loader's item is a handle, which a binding cannot follow; read it in onLoaded or another handler, or give the Component properties");
                e.ty = Type::default();
                return true;
            }
            e.r#ref = Ref::Handle;
            e.ref_what = b'l';
            e.ref_elem = Some(el);
            let mut first = Type::default();
            let (mut any, mut same) = (false, true);
            for &ch in &f.elem(el).children {
                let c = f.elem(ch);
                if c.repeat && c.loader_choice && !c.children.is_empty() {
                    let t = copy_handle_type(f, ch);
                    if any && t != first {
                        same = false;
                    }
                    if !any {
                        first = t;
                    }
                    any = true;
                }
            }
            e.ty = if any && same && first.comp.is_some() { first } else { handle_type("Item", None) };
            self.wrote(env, "reads a Loader's item");
            return true;
        }

        // The effective value, which depends on everything holding the element: polled,
        // rather than a slot of the graph. See polled_slots(). A handler's own `enabled` is
        // a plain field, and its parent's is what decides whether it hears anything at all.
        if name == "enabled" && !is_handler && kind != "Shortcut" {
            e.r#ref = Ref::Enabled;
            e.ref_elem = Some(el);
            if let Some(at) = s {
                self.slot_mut(at).enabled_reads.push(el);
            }
            e.ty = Type::of(TypeKind::Bool);
            return true;
        }

        // `visible` is inherited, so reading one is polled too -- a page a
        // StackLayout is not showing is not visible, however its own flag reads. On an
        // instance too, (its root's effective value), unless the component
        // has a `visible` of its own or is a popup, whose `visible` is whether it is up
        // (dilc review 2026-10-19).
        if name == "visible" && !is_handler {
            let plain = match inst {
                None => true,
                Some(ic) => instance_prop(f, f.elem(el), "visible").is_none() && !self.is_popup(f, ic.idx()),
            };
            if plain {
                e.r#ref = Ref::Shown;
                e.ref_elem = Some(el);
                if let Some(at) = s {
                    self.slot_mut(at).shown_reads.push(el);
                }
                e.ty = Type::of(TypeKind::Bool);
                return true;
            }
        }

        let Some(mut spec) = find_spec(&kind, name) else { return false };
        // ToolTip.text and the rest keep no value on the element: member() reads what the
        // element wrote (review 2026-11-08).
        if spec.sink == Sink::Tip || spec.sink == Sink::Piece {
            return false;
        }

        // `Drag.active` read back: whether the drag is on, polled as
        // a pointer handler's state is.
        if spec.sink == Sink::DragActive {
            spec = &K_DRAG_ACTIVE_READ;
        }

        // Layout.fillWidth and fillHeight read back as what was written,
        // or else the default -- false, save a nested layout's, which fills where something
        // inside it does (layout_fill_defaults()). Polled, since a binding may write them.
        // LayoutMirroring.enabled reads the effective value, inherited from what holds the
        // element, as an attached getter gives it.
        match name {
            "Layout.fillWidth" => spec = &K_FILL_W,
            "Layout.fillHeight" => spec = &K_FILL_H,
            "LayoutMirroring.enabled" => spec = &K_MIRROR,
            _ => {}
        }

        // An edge read back, `x.anchors.left`: whether it follows a line now, polled --
        // what `x.anchors.left == undefined` asks (binary()).
        let f0 = spec.field.as_bytes().first().copied().unwrap_or(0);
        if spec.sink == Sink::Anchor && f0 != b'F' && f0 != b'C' {
            f.elem_mut(el).has_anchors = true;
            spec = &K_EDGE_READ[anchor_edge_index(f0) as usize];
        }

        // layoutDirection and flow take only a literal, so a read is that literal's value:
        // Dil.LeftToRight (0) or Dil.RightToLeft (1), and LeftToRight (0) or TopToBottom (1),
        // as the enums number them.
        if spec.sink == Sink::DirEnum || spec.sink == Sink::FlowEnum {
            let fam = if spec.sink == Sink::DirEnum { b'd' } else { b'f' };
            let w = find_assignment(f.elem(el), name).and_then(|a| a.value.as_deref()).map(|v| enum_word(v, fam)).unwrap_or_default();
            e.kind = ExprKind::Number;
            e.num = if w == "rightToLeft" || w == "topToBottom" { 1.0 } else { 0.0 };
            e.is_int = true;
            e.a.clear();
            e.ty = Type::of(TypeKind::Int);
            return true;
        }

        // What a finger did, which no binding can have written: polled after the frame's
        // work, exactly as a ScrollView's offset is.
        if matches!(spec.sink, Sink::Poll | Sink::Focus | Sink::Accessor) {
            e.r#ref = Ref::Poll;
            e.ref_elem = Some(el);
            e.ref_spec = Some(spec);
            if let Some(at) = s {
                let sl = self.slot_mut(at);
                sl.poll_reads.push((el, spec));
                if spec.length {
                    sl.deps.push(0); // px into dp
                }
            }
            // A Request's `failure` is a ReqFailure, not the int behind it.
            if let Some(en) = spec.enum_type
                && spec.ty != TypeKind::Struct
                && spec.elem != TypeKind::Struct
            {
                e.ty = match self.decl.enums.get(en) {
                    Some(&id) => super::declare::enum_type(f, id),
                    None => Type::of(spec.ty),
                };
                return true;
            }
            // A native element's `native type` property is that type, named. A container
            // keeps its element type too: a bare Type(List) made `rootPath[0]` unindexable
            // (dilc review 2026-10-18).
            e.ty = if spec.native.is_some() || spec.enum_type.is_some() || spec.ty == TypeKind::List || spec.ty == TypeKind::Map {
                spec_type(f, spec)
            } else {
                Type::of(spec.ty)
            };
            return true;
        }

        // Accepted and then left out: there is nothing to read while
        // running (dilc review 2026-10-21b #3, user's decision).
        if spec.sink == Sink::Accepted || spec.sink == Sink::ImageDecode {
            self.d.error(e.loc, format!("'{name}' cannot be read: DIL accepts it as written, but keeps no value for it while running"));
            e.ty = Type::default();
            return true;
        }

        // An enum with a mapping (enum_family()) reads as its word, a string
        // ("ElideRight"), as compared with Text.ElideRight (dilc review 2026-10-21b
        // #2, user's decision). One without, and a mask or an element, only takes a
        // literal; and so does anything with no type of value to read as.
        if unreadable_sink(spec.sink) || spec.ty == TypeKind::Unknown {
            self.d.error(e.loc, format!("'{name}' cannot be read; it only takes a literal"));
            e.ty = Type::default();
            return true;
        }

        // A layer.* or a clipRadius of something that is not drawn (a Timer): refused as
        // the property line is -- it has no layer to read.
        if (name.starts_with("layer.") || is_clip_radius(name)) && inst.is_none() && !takes_transform(&kind) {
            self.d.error(e.loc, format!("'{name}' belongs to an element that is drawn; a {} is not", written_kind(f.elem(el))));
            e.ty = Type::default();
            return true;
        }
        needs_group(f, el, name);

        e.r#ref = Ref::ElemProp;
        e.ref_elem = Some(el);
        e.ref_spec = Some(spec);
        if let Some(at) = s {
            let sl = self.slot_mut(at);
            sl.prop_reads.push((el, spec.name.into()));
            // One side's padding or margin reads as what all four sides have while it was
            // never given (emit's side_read()): what writes that one is read here too.
            let n = spec.name;
            for side in ["left", "right", "top", "bottom"] {
                if n == format!("{side}Padding") {
                    sl.prop_reads.push((el, "padding".into()));
                } else if n == format!("anchors.{side}Margin") {
                    sl.prop_reads.push((el, "anchors.margins".into()));
                } else if n == format!("Layout.{side}Margin") {
                    sl.prop_reads.push((el, "Layout.margins".into()));
                }
            }
            if spec.length {
                sl.deps.push(0);
            }
        }
        e.ty = spec_type(f, spec);
        true
    }

    /// read_element()'s geometry, for an element that is in the picture: x, y, width,
    /// height and the implicit sizes. Some(answer) when it decided.
    fn read_geometry(&mut self, f: &mut File, e: &mut Expr, el: ElemId, name: &str, geo: u8, env: &Env, s: Option<super::env::SlotAt>) -> Option<bool> {
        let x = f.elem(el);
        // width and height are properties: the value a binding
        // gave them, or the implicit size, unless something outside sizes the element --
        // only then what layout made of it. An element's own size read in its own bindings
        // is its binding's value when it has one (`width: height * 2`), and otherwise what
        // layout gave it -- never its implicit size (`sourceSize.width: width` on an
        // Image). A written x or y, read back: the value it was given, as x is a
        // property -- a list page's `width: parent.width - x - 10` -- wherever the
        // parent leaves it to the element.
        if (geo == b'x' || geo == b'y')
            && let Some(p) = x.parent
            && !x.repeat
            && !x.pseudo
            && find_assignment(x, if geo == b'x' { "x" } else { "y" }).is_some()
            && !has_anchor_on(x, geo)
        {
            let pk = parent_kind_for(f, p, x);
            if is_free(pk) || (geo == b'x' && pk == "Column") || (geo == b'y' && pk == "Row") {
                e.r#ref = Ref::BoundSize;
                e.ref_elem = Some(el);
                e.ref_what = geo;
                if let Some(at) = s {
                    let sl = self.slot_mut(at);
                    sl.prop_reads.push((el, if geo == b'x' { "x" } else { "y" }.into()));
                    sl.deps.push(0); // converted to dp
                }
                e.ty = Type::of(TypeKind::Real);
                return Some(true);
            }
        }
        let x = f.elem(el);
        if (geo == b'w' || geo == b'h') && x.parent.is_some() && !x.repeat && !x.pseudo {
            let mut q = size_as_property(f, el, geo);
            // Its own implicit size is what an element reads of itself, except an Image's
            // (`sourceSize.width: width`) and a Text's, whose content size is the very thing
            // such a binding would change. An instance's -- a TextField's `rightPadding:
            // height` -- stays.
            if q == b'i' && Some(el) == env.elem && x.instance_of.is_none() {
                q = 0;
            }
            if q == b'b' {
                e.r#ref = Ref::BoundSize;
                e.ref_elem = Some(el);
                e.ref_what = geo;
                let overlay = x.overlay;
                if let Some(at) = s {
                    let sl = self.slot_mut(at);
                    sl.prop_reads.push((el, if geo == b'w' { "width" } else { "height" }.into()));
                    sl.deps.push(0); // converted to dp
                    // A popup is fitted to the room it opens in (the screen above a
                    // keyboard), and then its height is that, as usual: what it was
                    // given, until it is placed.
                    if overlay {
                        sl.geo_reads.push(GeoRead { elem: Some(el), what: geo, ..GeoRead::default() });
                    }
                }
                e.ty = Type::of(TypeKind::Real);
                return Some(true);
            }
            if q == b'i' || q == b'o' {
                e.r#ref = Ref::Implicit;
                e.ref_elem = Some(el);
                e.ref_what = geo;
                e.ref_own_size = q == b'o';
                if let Some(at) = s {
                    let k = kind_of(f, x).to_string();
                    let watch = if geo == b'h' && ((k == "Text" && text_may_wrap(x)) || flow_wraps_at_width(f, x) || (k != "Text" && holds_wrapping_text(f, x))) {
                        Some(GeoRead { elem: Some(el), what: b'w', ..GeoRead::default() })
                    } else if geo == b'w' && flow_wraps_at_height(f, x) {
                        Some(GeoRead { elem: Some(el), what: b'h', ..GeoRead::default() })
                    // What an instance measures to can change after this slot ran, through
                    // nothing this component can name: a row inside it whose `height:
                    // column.height` settles a level later, a for over a model it was
                    // handed. Its laid-out size follows, so that is watched (an app's
                    // field dialog, 2026-11-01).
                    } else if holds_instance(f, el) {
                        Some(GeoRead { elem: Some(el), what: geo, of_parent: false, watch_only: true })
                    } else {
                        None
                    };
                    let sl = self.slot_mut(at);
                    sl.implicit_reads.push(el);
                    sl.deps.push(0);
                    if let Some(g) = watch {
                        sl.geo_reads.push(g);
                    }
                }
                e.ty = Type::of(TypeKind::Real);
                return Some(true);
            }
        }
        if geo != 0 {
            e.r#ref = Ref::Geom;
            e.ref_elem = Some(el);
            e.ref_what = geo;
            if let Some(at) = s {
                let sl = self.slot_mut(at);
                sl.geo_reads.push(GeoRead { elem: Some(el), what: geo, ..GeoRead::default() });
                sl.deps.push(0); // converted to dp
            }
            e.ty = Type::of(TypeKind::Real);
            return Some(true);
        }

        if name == "implicitWidth" || name == "implicitHeight" {
            e.r#ref = Ref::Implicit;
            e.ref_elem = Some(el);
            e.ref_what = if name == "implicitWidth" { b'w' } else { b'h' };
            if let Some(at) = s {
                let x = f.elem(el);
                let k = kind_of(f, x).to_string();
                // The height of a wrapping text is the height at its width, which layout
                // decides. A Text that says nothing of wrapping, or says NoWrap, is one line
                // whatever its width. A Flow that wraps left to right is the same shape one
                // level up. ...and so is a row's or a column's holding one. A TopToBottom
                // Flow's implicitWidth is as many columns as fit its height.
                let watch = if name == "implicitHeight" && (((k == "Text" || k == "TextEdit") && (k != "Text" || text_may_wrap(x))) || flow_wraps_at_width(f, x)) {
                    Some(b'w')
                } else if name == "implicitHeight" && k != "Text" && holds_wrapping_text(f, x) {
                    Some(b'w')
                } else if name == "implicitWidth" && flow_wraps_at_height(f, x) {
                    Some(b'h')
                } else {
                    None
                };
                // An editor's size changes with what is typed into it, which no binding
                // wrote: polled, as its contentHeight is.
                let poll = if k == "TextEdit" || k == "TextInput" {
                    find_spec(&k, if name == "implicitWidth" { "contentWidth" } else { "contentHeight" })
                } else {
                    None
                };
                let sl = self.slot_mut(at);
                sl.implicit_reads.push(el);
                sl.deps.push(0);
                if let Some(w) = watch {
                    sl.geo_reads.push(GeoRead { elem: Some(el), what: w, ..GeoRead::default() });
                }
                if let Some(cs) = poll {
                    sl.poll_reads.push((el, cs));
                }
            }
            e.ty = Type::of(TypeKind::Real);
            return Some(true);
        }
        None
    }
}

/// The spec a read of `name` on `el` takes (find_spec on its kind), for callers that ask
/// before reading.
pub fn spec_of(f: &File, el: ElemId, name: &str) -> Option<SpecRef> {
    find_spec(kind_of(f, f.elem(el)), name)
}
