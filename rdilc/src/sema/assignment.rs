//! Element bindings (dil_sema.cpp 17495..18586, and 24295..24425): assignment(),
//! known_attached_props(), instance_assignment(), lower_element_props(), overlay_xy(),
//! lower_element_funcs(), connections(), font_value_pass(); unknown_property(),
//! add_slot(), add_source().
//!
//! An assignment stays in its element's `props` while it is checked, at index `k` (dilc
//! holds a reference into the vector, so nothing adds to or removes from it meanwhile);
//! its value is taken out while it is checked and put back before anything that reads the
//! assignment whole.

use super::affine::has_fnset;
use super::blocks::clone_expr;
use super::did_you_mean::did_you_mean;
use super::element_tables::{find_spec, flick_kind, is_clip_radius, is_path_step, is_transform_step, look, root_has_accessible, takes_transform};
use super::elements::{instance_prop, is_free, is_layout, is_positioner, kind_of, parent_kind_for, placement_spec, written_kind};
use super::env::{Env, SlotAt};
use super::info::Slot;
use super::lookup::find_id;
use super::members::comp_prop;
use super::models::reads;
use super::read_element::anchor_edge_index;
use super::run::Sema;
use super::tables::{kAccessible, kPanel};
use super::tail::{enum_family, enum_literal_form, enum_word_of, enum_word_of_number, spec_type};
use super::{EnumNum, Sink, SpecRef};
use crate::ast::*;
use crate::diag::Loc;
use std::collections::BTreeSet;

/// The index of a component's property, when the element is an instance of one
/// (instance_prop()'s lookup).
pub fn instance_prop_at(f: &File, e: ElemId, name: &str) -> Option<usize> {
    let c = &f.components[f.elem(e).instance_of?.idx()];
    c.props.iter().position(|p| p.name == name || (!p.dotted.is_empty() && p.dotted == name))
}

/// How assignment()'s value path ends, once the value is back in its assignment.
enum End {
    /// nothing more
    Done,
    /// always constant
    Const,
    /// folded into the constructor, with a source slot if a handler writes or animates it
    ConstOrSource,
    /// a slot of its own, from what the value read
    Slot,
    /// a literal enum word, written out
    Literal(SpecRef),
}

fn ident(loc: Loc, text: &str) -> Expr {
    let mut x = Expr::new(ExprKind::Ident, loc);
    x.text = text.into();
    x
}

impl Sema<'_> {
    /// An element property with a binding: its slot, numbered in the Info.
    pub fn add_slot(&mut self, e: ElemId, k: usize, f: &mut File, mut s: Slot) {
        let a = &mut f.elem_mut(e).props[k];
        let info = self.info_mut();
        s.index = info.slots.len() as i32;
        s.elem = Some(e);
        s.assign = Some((e, k as u32));
        s.geometry = a.geometry;
        s.breakable = a.written && !s.source;
        a.slot = s.index;
        info.slots.push(s);
    }

    /// An element property with no binding that a handler writes: a slot with nothing to
    /// evaluate, there so that whatever reads the property hears about the write. The
    /// constructor still sets what the .dil wrote.
    pub fn add_source(&mut self, f: &mut File, e: ElemId, k: usize) {
        let s = Slot { source: true, ..Slot::new() };
        self.add_slot(e, k, f, s);
    }

    pub fn assignment(&mut self, f: &mut File, c: CompId, e: ElemId, k: usize) {
        let ci = c.idx();
        let (name, aloc) = {
            let a = &f.elem(e).props[k];
            (a.name.clone(), a.loc)
        };
        // An instance's own property: a setter call rather than a field write.
        if let Some(pi) = instance_prop_at(f, e, &name) {
            self.instance_assignment(f, c, e, k, pi);
            return;
        }
        // A Request's declared fields, which are the request's and not the element's.
        // Nothing a Request reports is writable, so everything written on one is either a
        // field of the request it names or a mistake -- and when the id itself did not
        // resolve, request_shape() has already said so.
        let kind = kind_of(f, f.elem(e)).to_string();
        if kind == "Request" {
            if f.elem(e).req.is_some() {
                self.request_assignment(f, c, e, k);
            }
            return;
        }
        // A Query's, the same way: the block's own properties, or a mistake.
        if kind == "Query" {
            if f.elem(e).qry.is_some() {
                self.query_assignment(f, c, e, k);
            }
            return;
        }

        let Some(mut spec) = find_spec(&kind, &name) else {
            self.unknown_property(f, aloc, e, &name);
            return;
        };
        {
            let a = &mut f.elem_mut(e).props[k];
            a.spec = Some(spec);
            a.geometry = spec.geometry;
        }
        if spec.sink == Sink::Poll {
            self.d.error(aloc, format!("'{name}' is what {} reports; it cannot be given a value", written_kind(f.elem(e))));
            return;
        }

        // An instance is placed by whoever holds it and draws itself: only what says where
        // it goes, and how big, can be given to it from here.
        if let Some(ic) = f.elem(e).instance_of
            && !placement_spec(spec)
        {
            let n = &f.components[ic.idx()].name;
            self.d.error(aloc, format!("'{name}' is part of how {n} draws itself; give {n} a property for it and use that inside"));
            return;
        }

        // x, y and anchors place a child of an Item or a Rectangle. Every other container
        // decides where its children go and would ignore them -- one may not anchoring what a
        // layout manages, and so does DIL -- and a root is placed by whatever holds it.
        let anchor = name.starts_with("anchors.");
        let parent = f.elem(e).parent;
        // A path element's x and y are a point on the path, and a Translate's are the shift
        // it applies -- neither is a place in a parent.
        if (name == "x" || name == "y") && (is_path_step(&kind) || is_transform_step(&kind)) {
            // Nothing to say: the spec table has them.
        } else if name == "x" || name == "y" || anchor {
            let what = if anchor { "anchors place" } else { "x and y place" };
            // A component's root is placed in whatever holds it while it runs, as any item is.
            if parent.is_none() && f.components[ci].root == Some(e) {
                // Nothing to check here: see anchor_assignment().
            } else if parent.is_none() {
                self.d.error(
                    aloc,
                    format!("'{name}' places an element inside its parent, and a component's root has none here; set it where {} is used", f.components[ci].name),
                );
                return;
            }
            // Column places its children's y and leaves their x to them, and a Row the
            // other way round: the axis the positioner does not run along is the child's own.
            let ppk = parent.map(|p| parent_kind_for(f, p, f.elem(e)).to_string()).unwrap_or_default();
            let cross = (name == "x" && ppk == "Column") || (name == "y" && ppk == "Row") || (name == "anchors.baseline" && ppk == "Row");
            if let Some(p) = parent
                && !is_free(&ppk)
                && !cross
            {
                let pk = if f.elem(p).instance_of.is_some() { ppk.clone() } else { written_kind(f.elem(p)) };
                self.d.error(aloc, format!("'{name}' has no effect inside {pk}, which places its children itself; {what} a child of an Item or a Rectangle"));
                return;
            }
        }
        {
            let accessible_root = f.elem(e).instance_of.and_then(|ic| f.components[ic.idx()].root).is_some_and(|r| root_has_accessible(f, f.elem(r), 0));
            let x = f.elem_mut(e);
            if name.starts_with("Drag.") {
                x.has_drag = true;
            }
            if name.starts_with("Keys.") {
                x.has_keys = true;
            }
            if name.starts_with("KeyNavigation.") {
                x.has_keynav = true;
            }
            if anchor {
                x.has_anchors = true;
            }
            if name.starts_with("Layout.") {
                x.has_layout = true;
            }
            // An instance of a component whose root has its own Accessible.* writes into
            // that one instead of putting a fresh, empty one in its place.
            if name.starts_with("Accessible.") && !accessible_root {
                x.has_accessible = true;
            }
            if name.starts_with("ToolTip.") {
                x.has_tip = true;
            }
            if name.starts_with("EditableToolBar.") {
                x.has_piece = true;
            }
        }
        if name.starts_with("layer.") || is_clip_radius(&name) {
            if !takes_transform(&kind) {
                self.d.error(aloc, format!("'{name}' belongs to an element that is drawn; a {} is not", written_kind(f.elem(e))));
                return;
            }
            f.elem_mut(e).has_layer = true;
        }

        // A StackLayout gives every child its whole rect.
        if let Some(p) = parent
            && parent_kind_for(f, p, f.elem(e)) == "StackLayout"
            && (name == "stretch" || name == "alignment")
        {
            self.d.error(aloc, format!("'{name}' has no effect inside StackLayout, which gives each child its whole rect"));
            return;
        }
        // A positioner keeps each child at its own size: nothing stretches in one, and an
        // alignment only means something across a Row or a Column.
        if let Some(p) = parent
            && is_positioner(parent_kind_for(f, p, f.elem(e)))
        {
            let pk = if f.elem(p).instance_of.is_some() { parent_kind_for(f, p, f.elem(e)).to_string() } else { written_kind(f.elem(p)) };
            if name == "stretch" {
                self.d.error(aloc, format!("'stretch' has no effect inside {pk}, which keeps each child at its own size; stretch is for the layouts"));
                return;
            }
            if name == "alignment" && pk != "Row" && pk != "Column" {
                self.d.error(aloc, format!("'alignment' has no effect inside {pk}; a Grid places its children with horizontalItemAlignment and verticalItemAlignment"));
                return;
            }
        }

        // A line: resolved here, wired in the constructor, never recomputed -- unless it is
        // chosen while running, which becomes an int binding on the edge's AnchorPick.
        if spec.sink == Sink::Anchor {
            let which = spec.field.as_bytes()[0];
            let mut value = f.elem_mut(e).props[k].value.take();
            let mut dynamic = self.anchor_choice(f, c, e, &name, &mut value, which, false);
            // Written from a handler (mark_written()): the edge is chosen while running
            // whatever the element says, and a fixed line it writes becomes one more choice.
            if f.elem(e).props[k].written && dynamic == 0 && anchor_edge_index(which) >= 0 {
                if value.is_none() {
                    value = Some(Box::new(ident(aloc, "undefined")));
                }
                dynamic = self.anchor_choice(f, c, e, &name, &mut value, which, true);
            }
            let has_value = value.is_some();
            f.elem_mut(e).props[k].value = value;
            if dynamic != 1 {
                f.elem_mut(e).props[k].slot = -1;
                if has_value && dynamic == 0 {
                    self.anchor_assignment(f, c, e, k, spec);
                }
                return;
            }
            spec = self.anchor_pick_spec(anchor_edge_index(which)).expect("an edge's pick");
            f.elem_mut(e).props[k].spec = Some(spec);
        }

        // drag.target: an element, resolved here and wired in the constructor.
        if spec.sink == Sink::DragTarget {
            f.elem_mut(e).props[k].slot = -1;
            let v = f.elem(e).props[k].value.as_deref().map(|v| (v.kind, v.text.clone(), v.loc));
            match v {
                Some((ExprKind::Ident, n, vloc)) => {
                    let root = f.components[ci].root.expect("a checked component's root");
                    let t = if n == "parent" {
                        parent
                    } else if n == f.components[ci].name || f.elem(root).has_id(&n) {
                        Some(root)
                    } else {
                        find_id(f, self.info(), &n, Some(e))
                    };
                    match t {
                        None => self.d.error(vloc, format!("no element with id '{n}'")),
                        Some(t) if f.elem(t).owning_repeat.is_some() && f.elem(t).owning_repeat != f.elem(e).owning_repeat => {
                            self.d.error(vloc, format!("'{n}' is inside a repeated block, so there is no one of it to drag"));
                        }
                        Some(t) => f.elem_mut(e).props[k].ref_target = Some(t),
                    }
                }
                Some(_) => self.d.error(aloc, "'drag.target' takes an element's id, or parent, written literally"),
                None => {}
            }
            return;
        }

        let has_value = f.elem(e).props[k].value.is_some();
        // A mask's item, or a MultiEffect's source.
        if spec.sink == Sink::MaskSource {
            f.elem_mut(e).props[k].slot = -1;
            if has_value {
                self.mask_source(f, c, e, k);
            }
            return;
        }
        // A ShaderEffect's sampler: an Image, an item or a ShaderEffectSource,
        // resolved here and wired in the constructor.
        if spec.sink == Sink::EffectSource {
            f.elem_mut(e).props[k].slot = -1;
            if has_value {
                self.effect_source(f, c, e, k);
            }
            return;
        }
        // KeyNavigation.*: an element, resolved here and wired in the constructor.
        if spec.sink == Sink::ItemRef {
            f.elem_mut(e).props[k].slot = -1;
            if has_value {
                self.keynav_assignment(f, c, e, k);
            }
            return;
        }
        // A Shortcut's sequence or sequences written as an expression rather than literally
        // -- `sequences: Keys.of("copy")` -- as allowed: an ordinary binding, whose text
        // the Shortcut reads while running.
        if spec.sink == Sink::Sequence
            && spec.field == "combos"
            && let Some(v) = f.elem(e).props[k].value.as_deref()
            && !self.literal_sequence(v)
        {
            spec = self.bound_sequence_spec(spec.ty == TypeKind::List);
            f.elem_mut(e).props[k].spec = Some(spec);
        }
        // A Shortcut's sequences: key combinations rdilc reads now.
        if spec.sink == Sink::Sequence {
            f.elem_mut(e).props[k].slot = -1;
            if has_value {
                self.sequence_assignment(f, c, e, k, spec);
            }
            return;
        }
        // A pattern, compiled into the program the device matches with.
        if spec.sink == Sink::Regex {
            f.elem_mut(e).props[k].slot = -1;
            if has_value {
                self.regex_assignment(f, e, k);
            }
            return;
        }
        // An animation's target and property: resolved by animation_targets(). A
        // Transition's states and a ScriptAction's script name: by transition_pass().
        if matches!(spec.sink, Sink::AnimTarget | Sink::AnimProperty | Sink::StateNames | Sink::ScriptName) {
            f.elem_mut(e).props[k].slot = -1;
            return;
        }
        // A PropertyAction's value: evaluated when the action runs, like a handler's
        // statement, so nothing depends on what it reads.
        if spec.sink == Sink::ActionValue {
            f.elem_mut(e).props[k].slot = -1;
            if has_value {
                self.action_value(f, c, e, k);
            }
            return;
        }
        // easing.bezierCurve: numbers rdilc keeps as a constant array.
        if spec.sink == Sink::BezierCurve {
            f.elem_mut(e).props[k].slot = -1;
            if has_value {
                self.bezier_curve(f, e, k);
            }
            return;
        }

        let attached_as = f.elem(e).attached_as.clone();
        let parent_attached = parent.map(|p| f.elem(p).attached_as.clone()).unwrap_or_default();
        if (name == "running" || name == "paused") && attached_as == "animation" && parent_attached == "behavior" {
            self.d.error(aloc, format!("'{name}' of the animation in a Behavior is the Behavior's to decide: it runs when the property changes"));
            return;
        }
        if (name == "running" || name == "paused") && attached_as == "animation" && parent_attached == "animation" {
            let (wk, pk) = (written_kind(f.elem(e)), written_kind(f.elem(parent.expect("checked"))));
            self.d.error(aloc, format!("'{name}' belongs to the animation at the top; this {wk} runs when the {pk} holding it does"));
            return;
        }

        // `Layout.*` is only a name for what the enclosing layout does with the child; on
        // anything else it would silently do nothing. (A SplitView's SplitView.preferredWidth
        // and its kin are read as these.)
        if name.starts_with("Layout.") {
            let in_layout = parent.is_some_and(|p| {
                let pk = &f.elem(p).kind;
                is_layout(pk) || pk == "SplitView" || is_layout(parent_kind_for(f, p, f.elem(e)))
            });
            if !in_layout {
                self.d.error(aloc, format!("'{name}' is only meaningful on a child of a VerticalLayout, a HorizontalLayout, a GridLayout or a SplitView"));
            } else if (name == "Layout.row" || name == "Layout.column")
                && let Some(p) = parent
                && f.elem(p).kind != "GridLayout"
                && parent_kind_for(f, p, f.elem(e)) != "GridLayout"
            {
                // An instance whose default container is a GridLayout places it there (dilc
                // review 2026-11-04h).
                self.d.error(aloc, format!("'{name}' has no effect inside {}; Layout.row and Layout.column place a child in a GridLayout's cells", written_kind(f.elem(p))));
            }
        }

        // Never set in the .dil; only a handler writes it.
        if !has_value {
            self.add_source(f, e, k);
            return;
        }

        let sink = self.scratch.sink();
        let view_read = self.scratch.flag(false);
        let mut env = Env {
            comp: Some(c),
            info: true,
            elem: Some(e),
            slot: Some(sink),
            length: spec.length,
            duration: attached_as == "animation" && name == "duration",
            view_read: Some(view_read),
            ..Env::default()
        };
        let mut v = f.elem_mut(e).props[k].value.take().expect("checked");
        // A copy stays in its place while the value is out (D14, found by the full diff):
        // a read of the element's own binding through the File -- size_as_property() asking
        // whether `width:` is bound, from `width: box.width + n` -- sees what dilc's
        // in-place value shows.
        f.elem_mut(e).props[k].value = Some(v.clone());
        let end = self.assignment_value(f, e, k, spec, &name, &mut env, &mut v, sink, view_read);
        f.elem_mut(e).props[k].value = Some(v);
        let tmp = self.scratch.take_sink(sink);
        let (written, animated) = {
            let a = &f.elem(e).props[k];
            (a.written, a.animated)
        };
        match end {
            End::Done => {}
            End::Const => f.elem_mut(e).props[k].slot = -1,
            End::ConstOrSource => {
                f.elem_mut(e).props[k].slot = -1;
                if written || animated {
                    self.add_source(f, e, k);
                }
            }
            End::Slot => self.add_slot(e, k, f, tmp),
            End::Literal(spec) => {
                self.literal_value(f, e, k, spec);
                f.elem_mut(e).props[k].slot = -1; // always constant
            }
        }
    }

    /// assignment() from where its value is checked: `v` is out of the assignment, `sink`
    /// is where its reads are recorded.
    #[allow(clippy::too_many_arguments)]
    fn assignment_value(&mut self, f: &mut File, e: ElemId, k: usize, spec: SpecRef, name: &str, env: &mut Env, v: &mut Expr, sink: SlotAt, view_read: usize) -> End {
        if spec.sink == Sink::AxisEnum {
            let ok = v.kind == ExprKind::StringLit && (v.text == "vertical" || v.text == "horizontal");
            if !ok {
                self.d.error(v.loc, format!("'{name}' takes \"vertical\" or \"horizontal\", written literally"));
            }
            return End::Const;
        }

        // `font.weight: Font.Bold` is the number 700, so the property stays an ordinary one
        // that can also be bound to a number.
        if spec.field == "font_weight" && v.kind == ExprKind::Member && v.a.len() == 1 && v.a[0].kind == ExprKind::Ident && v.a[0].text == "Font" {
            const WEIGHTS: [(&str, i32); 9] =
                [("Thin", 100), ("ExtraLight", 200), ("Light", 300), ("Normal", 400), ("Medium", 500), ("DemiBold", 600), ("Bold", 700), ("ExtraBold", 800), ("Black", 900)];
            let found = WEIGHTS.iter().find(|w| w.0 == v.text).map_or(0, |w| w.1);
            if found == 0 {
                self.d.error(
                    v.loc,
                    "'font.weight' takes Font.Thin, Font.ExtraLight, Font.Light, Font.Normal, Font.Medium, Font.DemiBold, Font.Bold, Font.ExtraBold or Font.Black, or a number from 1 to 1000",
                );
                return End::Done;
            }
            v.kind = ExprKind::Number;
            v.num = found as f64;
            v.is_int = true;
            v.unit = Unit::None;
            v.text.clear();
            v.a.clear();
        }

        if matches!(
            spec.sink,
            Sink::AlignEnum
                | Sink::DirEnum
                | Sink::OriginEnum
                | Sink::GradEnum
                | Sink::FillEnum
                | Sink::TileEnum
                | Sink::TWrapEnum
                | Sink::ElideEnum
                | Sink::LineModeEnum
                | Sink::FormatEnum
                | Sink::SizeModeEnum
                | Sink::FlowEnum
                | Sink::PolicyEnum
                | Sink::ButtonsEnum
                | Sink::VertEnum
                | Sink::BarPolicyEnum
                | Sink::BoundsEnum
                | Sink::FlickDirEnum
                | Sink::EchoEnum
                | Sink::ImhFlags
                | Sink::NotationEnum
                | Sink::CapEnum
                | Sink::JoinEnum
                | Sink::RuleEnum
                | Sink::FxEnum
                | Sink::DashEnum
                | Sink::ContainsEnum
                | Sink::SpreadEnum
                | Sink::BlendEnum
                | Sink::WrapEnum
                | Sink::EasingEnum
                | Sink::RotDirEnum
                | Sink::ReversingEnum
                | Sink::RoleEnum
                | Sink::CaseEnum
                | Sink::TStyleEnum
                | Sink::RenderEnum
        ) {
            // An enum that is not written out is worked out while running, from the name as
            // a string -- which is how a control passes its own `echoMode` or `wrapMode`
            // through to the element it holds. Layout.alignment is two words in one, so it
            // stays written out.
            let fam = enum_family(spec.sink);
            let mut as_value = false;
            if let Some(fam) = fam
                && name != "Layout.alignment"
            {
                // The name as a string: the same value, known here, and an unknown one is
                // still a mistake to say so about.
                if v.kind == ExprKind::StringLit && spec.sink != Sink::AlignEnum {
                    let w = enum_word_of(fam, &v.text);
                    if !w.is_empty() {
                        f.elem_mut(e).props[k].literal = w;
                        return End::Const;
                    }
                }
                // The number for a word, `elide: 1` for Text.ElideRight (dilc review
                // 2026-10-21d #1): that word, known here. One that stands for none is a
                // mistake.
                if v.kind == ExprKind::Number && v.unit == Unit::None {
                    if !self.enum_number(Some(spec), v, name, false) {
                        return End::Done;
                    }
                    let w = enum_word_of_number(fam, v.num as i64);
                    if spec.sink != Sink::AlignEnum {
                        f.elem_mut(e).props[k].literal = w;
                        return End::Const;
                    }
                    // An alignment as a flag, which the literal path reads and checks
                    // against the direction.
                    const ALIGN_WORDS: [EnumNum; 7] = [
                        EnumNum { n: 0x1, word: "AlignLeft" },
                        EnumNum { n: 0x2, word: "AlignRight" },
                        EnumNum { n: 0x4, word: "AlignHCenter" },
                        EnumNum { n: 0x20, word: "AlignTop" },
                        EnumNum { n: 0x40, word: "AlignBottom" },
                        EnumNum { n: 0x80, word: "AlignVCenter" },
                        EnumNum { n: 0x84, word: "AlignCenter" },
                    ];
                    for q in &ALIGN_WORDS {
                        if q.n as i64 == v.num as i64 {
                            let scope = ident(v.loc, "Dil");
                            v.kind = ExprKind::Member;
                            v.text = q.word.into();
                            v.a.clear();
                            v.a.push(scope);
                        }
                    }
                }
                as_value = !enum_literal_form(v, fam);
            }
            if as_value {
                f.elem_mut(e).props[k].enum_expr = true; // and on to the value path below
            } else {
                return End::Literal(spec);
            }
        }

        if spec.sink == Sink::Accepted {
            // Read like any value -- a name that is not there is still a mistake -- and then
            // left out: what it asks for is what DIL does anyway. `availableWidth` is the
            // own name for the view's inner size, which is the identity here.
            let own = (v.kind == ExprKind::Ident && (v.text == "availableWidth" || v.text == "availableHeight"))
                // A Canvas's renderTarget / renderStrategy.
                || (v.kind == ExprKind::Member && v.a.len() == 1 && v.a[0].kind == ExprKind::Ident && v.a[0].text == "Canvas");

            // A DragHandler or a PinchHandler moves its target, which handler_targets()
            // resolved; `null` moves nothing. Any other handler moves nothing, and says so.
            if name == "target" {
                let hk = kind_of(f, f.elem(e)).to_string();
                let movers = hk == "DragHandler" || hk == "PinchHandler";
                if !(v.kind == ExprKind::Ident && v.text == "null") {
                    if !movers {
                        self.d.error(v.loc, format!("a {hk} moves no item, so its target can only be 'null'"));
                    } else if v.kind != ExprKind::Ident {
                        self.d.error(v.loc, "a handler's target is an item's id, parent, or null, written literally");
                    } else if f.elem(e).move_target.is_none() {
                        self.d.error(v.loc, format!("'{}' is no item this handler can move: an element of this component, outside any repeated block but its own", v.text));
                    }
                }
                return End::Const;
            }
            if !own {
                let want = spec_type(f, spec);
                let got = self.check_assign(f, v, env, &want);
                self.require_assignable(f, &got, &want, v.loc, &format!("'{name}'"));
            }
            if name == "clip" && v.kind == ExprKind::BoolLit && !v.bval {
                self.d.error(v.loc, "a ScrollView always clips what is beyond its edges");
            }
            return End::Const;
        }

        if spec.sink == Sink::ImageDecode {
            let ok = v.kind == ExprKind::StringLit && (v.text == "build" || v.text == "load");
            if !ok {
                self.d.error(
                    v.loc,
                    "'decode' takes \"build\" or \"load\", written literally: \"build\" embeds the picture's pixels, \"load\" embeds the PNG and decodes it once at startup",
                );
            } else {
                f.elem_mut(e).image_force = if v.text == "build" { b'b' } else { b'l' };
            }
            return End::Const; // it says how to compile, not what to draw
        }

        if spec.sink == Sink::ImageSrc {
            let s = Type::of(TypeKind::String);
            let got = self.check_assign(f, v, env, &s);
            self.require_assignable(f, &got, &s, v.loc, "'source'");
            self.reject_percent(v);
            // A literal is a file rdilc can read now: it resolves it, decodes it and carries
            // the picture, so nothing is looked up on the device. Anything else is worked out
            // while running.
            if v.kind == ExprKind::StringLit && !reads(self.slot_ref(sink)) {
                self.resolve_image(f, e, v);
            }
            return if reads(self.slot_ref(sink)) { End::Slot } else { End::ConstOrSource };
        }

        if spec.sink == Sink::Size {
            if v.kind == ExprKind::Ident && (v.text == "content" || v.text == "fill") {
                v.r#ref = Ref::Keyword;
                f.elem_mut(e).props[k].size_mode = if v.text == "content" { SizeMode::Content } else { SizeMode::Fill };
                return End::ConstOrSource; // the constructor sets the mode, and that is all
            }
            let real = Type::of(TypeKind::Real);
            let got = self.check_assign(f, v, env, &real);
            self.require_assignable(f, &got, &real, v.loc, &format!("'{name}'"));

            let af = self.affine(v);
            let a = &mut f.elem_mut(e).props[k];
            a.size_mode = SizeMode::Affine;
            a.size_frac = af.frac as f32;
            a.size_frac_const = af.frac_const;
            a.size_off_zero = af.off_zero;
            // `width: 50%`: a constant fraction and nothing else. The constructor writes the
            // fraction and the offset stays 0, so there is no slot.
            if af.frac_const && af.off_zero && !reads(self.slot_ref(sink)) {
                return End::ConstOrSource;
            }
            self.slot_mut(sink).deps.push(0); // the offset is a length, so it reads the scale
            return End::Slot;
        }

        // A ShaderEffect's vec2..vec4 uniform: whichever of the types has
        // that many numbers.
        if spec.sink == Sink::EffectValue {
            let nf = spec.enum_type.map_or(4, |t| (t.as_bytes()[0] - b'0') as i32);
            let hint = if nf == 4 && v.kind == ExprKind::StringLit { Type::of(TypeKind::Color) } else { Type::default() };
            let got = self.check_assign(f, v, env, &hint);
            let st = |names: &[&str]| got.kind == TypeKind::Struct && names.contains(&got.name.as_str());
            let ok = got.kind == TypeKind::Unknown
                || (nf == 2 && st(&["point", "size", "vector2d"]))
                || (nf == 3 && st(&["vector3d"]))
                || (nf == 4 && (got.kind == TypeKind::Color || st(&["rect", "vector4d"])));
            if !ok {
                let give = match nf {
                    2 => "a point, a size or a vector2d",
                    3 => "a vector3d",
                    _ => "a color, a rect or a vector4d",
                };
                self.d.error(v.loc, format!("'{name}' is a vec{nf} in the shader: give it {give}"));
            }
            self.reject_percent(v);
            return if reads(self.slot_ref(sink)) { End::Slot } else { End::ConstOrSource };
        }

        let want = spec_type(f, spec);
        let got = self.check_assign(f, v, env, &want);
        self.require_assignable(f, &got, &want, v.loc, &format!("'{name}'"));
        self.reject_percent(v);

        // Read for each item a positioner's transition is played for.
        if self.scratch.flags[view_read] {
            let a = &mut f.elem_mut(e).props[k];
            a.slot = -1;
            a.per_item = true;
            if spec.sink != Sink::Field {
                let aloc = a.loc;
                self.d.error(aloc, format!("'{name}' is not a value the transition keeps, so it cannot read ViewTransition"));
            }
            return End::Done;
        }
        // A length is evaluated in dp and scaled once, so it always reads the display scale.
        if spec.length {
            self.slot_mut(sink).deps.push(0);
        }
        // `visible: backButtonAction != null` reads whether the instance gave the function a
        // body, which it only does after this component's constructor ran: folded into the
        // constructor it would always see null. A slot is first computed at the first sync,
        // by when it is set for good, so it takes the scale as its one input.
        if has_fnset(v) {
            self.slot_mut(sink).deps.push(0);
        }
        if !reads(self.slot_ref(sink)) {
            return End::ConstOrSource; // fold into the constructor
        }
        End::Slot
    }

    /// `<Type>.<prop>` on an instance whose component declares <prop> as a handle to <Type>
    /// is that property: the attached spelling, checked.
    pub fn known_attached_props(&mut self, f: &mut File, e: ElemId) {
        if f.elem(e).instance_of.is_none() {
            return;
        }
        for k in 0..f.elem(e).props.len() {
            let n = &f.elem(e).props[k].name;
            let Some(dot) = n.find('.') else { continue };
            let (ty, rest) = (&n[..dot], &n[dot + 1..]);
            if ty.is_empty() || !ty.as_bytes()[0].is_ascii_uppercase() {
                continue;
            }
            let Some(ip) = instance_prop(f, f.elem(e), rest) else { continue };
            if ip.ty.kind != TypeKind::Handle || ip.ty.name != ty {
                continue;
            }
            let rest = rest.to_string();
            f.elem_mut(e).props[k].name = rest;
        }
    }

    /// `Card { title: root.title }`. The value becomes a call to the instance's generated
    /// setter, so it always gets a slot: there is no field to fold into the constructor.
    /// Whether it counts as geometry comes from the component's summary.
    pub fn instance_assignment(&mut self, f: &mut File, c: CompId, e: ElemId, k: usize, pi: usize) {
        let ic = f.elem(e).instance_of.expect("an instance");
        f.elem_mut(e).props[k].inst_prop = Some(comp_prop(ic, pi));
        let (iname, aloc, name) = (f.components[ic.idx()].name.clone(), f.elem(e).props[k].loc, f.elem(e).props[k].name.clone());
        let ip = &f.components[ic.idx()].props[pi];
        if ip.readonly {
            self.d.error(aloc, format!("'{name}' is readonly: {iname} decides it, so it cannot be set from outside"));
            return;
        }
        if ip.derived && !ip.givable {
            self.d.error(
                aloc,
                format!("'{name}' is computed inside {iname} from other values, so it has no setter; a value given here would be overwritten at its next recompute"),
            );
            return;
        }
        if !ip.bind_native.is_empty() {
            self.d.error(aloc, format!("'{name}' is bound to C++ inside {iname}, so it cannot be set here"));
            return;
        }
        let want = ip.ty.clone();

        let sink = self.scratch.sink();
        let mut env = Env { comp: Some(c), info: true, elem: Some(e), slot: Some(sink), ..Env::default() };
        let mut v = f.elem_mut(e).props[k].value.take().expect("an instance's assignment has a value");
        let got = self.check_assign(f, &mut v, &mut env, &want);
        // The number model: `model: 24` written where the component declares `model` as a
        // list of strings (Tumbler, ComboBox) is the rows "0" to "23". The emitter wraps the
        // int in a count of strings.
        if name == "model" && got == Type::of(TypeKind::Int) && want.kind == TypeKind::List && want.elem.as_deref() == Some(&Type::of(TypeKind::String)) {
            f.elem_mut(e).props[k].count_model = true;
        } else {
            self.require_assignable(f, &got, &want, v.loc, &format!("'{name}'"));
        }
        self.reject_percent(&v);
        f.elem_mut(e).props[k].value = Some(v);
        f.elem_mut(e).props[k].geometry = f.components[ic.idx()].affects_geometry(&name);
        let tmp = self.scratch.take_sink(sink);
        self.add_slot(e, k, f, tmp);
    }

    /// `property` written on an element that is neither the component's root nor the
    /// element a repeated block makes -- a child, or an instance of a component -- lowered
    /// onto storage that exists: see Element::local_props.
    pub fn lower_element_props(&mut self, f: &mut File, c: CompId) {
        let ci = c.idx();
        for e in self.info().elements.clone() {
            if f.elem(e).block_props.is_empty() || f.elem(e).repeat_owner.is_some() {
                continue; // the element a block makes keeps its own
            }
            // The element the block around it makes, if it is in one.
            let inside = f.elem(e).owning_repeat.and_then(|r| f.elem(r).children.first().copied());
            let mut names = BTreeSet::new();
            let bps = std::mem::take(&mut f.elem_mut(e).block_props);
            for mut bp in bps {
                if !names.insert(bp.name.clone()) {
                    self.d.error(bp.loc, format!("duplicate property '{}'", bp.name));
                    continue;
                }
                if bp.required {
                    self.d.error(
                        bp.loc,
                        format!(
                            "'{}' is required, but nothing gives this {} its properties: a `required property` is for a component, or for the element a repeated block makes, which the block fills from its row",
                            bp.name,
                            written_kind(f.elem(e))
                        ),
                    );
                    continue;
                }
                // An alias is the component's, under the element's name for it, as is allowed
                // any element declare one -- not inside a repeated block, where there is one
                // element per copy.
                if (bp.is_alias && inside.is_some()) || bp.is_default || bp.persist || !bp.bind_native.is_empty() {
                    self.d.error(bp.loc, "a property declared on a child element is a plain value: no alias (inside a repeated block), default, persist or bind");
                    continue;
                }
                let x = f.elem(e);
                if find_spec(kind_of(f, x), &bp.name).is_some() || matches!(bp.name.as_str(), "x" | "y" | "width" | "height") || instance_prop(f, x, &bp.name).is_some() {
                    self.d.error(bp.loc, format!("'{}' is already a property of {}", bp.name, written_kind(x)));
                    continue;
                }
                // What was written, and the name it is stored under: the element's own member
                // name (unique in the component) and it.
                let written = bp.name.clone();
                let lowered = format!("{}{written}", x.var);
                bp.name = lowered.clone();
                bp.scope_elem = Some(e);
                f.elem_mut(e).local_props.insert(written, lowered);
                if let Some(inside) = inside {
                    f.elem_mut(e).local_in = Some(inside);
                    f.elem_mut(inside).block_props.push(bp);
                } else {
                    // The component's own properties were resolved already.
                    let mut ty = std::mem::take(&mut bp.ty);
                    self.resolve(f, &mut ty, bp.loc);
                    bp.ty = ty;
                    if super::declare::holds_model(&bp.ty) {
                        self.d.error(bp.loc, "a property declared on a child cannot hold a model; give the component a model<T> property");
                    }
                    let alias = bp.is_alias;
                    f.components[ci].props.push(bp);
                    // The component's aliases were resolved just before this.
                    if alias {
                        let pi = f.components[ci].props.len() - 1;
                        self.resolve_alias(f, c, pi);
                    }
                }
            }
        }
    }

    /// `x` and `y` on an instance whose root is drawn over the screen -- a Popup, a Dialog,
    /// a Menu -- are where it opens, relative to the element it is written in
    /// them. They go to the component as dil_popupX and dil_popupY, with dil_placed saying
    /// they were given, for its open() to use. A component that takes neither refuses them.
    pub fn overlay_xy(&mut self, f: &mut File, e: ElemId, comp: CompId) {
        let mut placed = false;
        for k in 0..f.elem(e).props.len() {
            let a = &f.elem(e).props[k];
            if a.name != "x" && a.name != "y" {
                continue;
            }
            let to = if a.name == "x" { "dil_popupX" } else { "dil_popupY" };
            let cd = &f.components[comp.idx()];
            if !cd.props.iter().any(|p| p.name == to) {
                self.d.error(a.loc, format!("'{}' has no effect on a {}, which is drawn over the screen where it places itself", a.name, cd.name));
                continue;
            }
            f.elem_mut(e).props[k].name = to.into();
            placed = true;
        }
        if !placed {
            return;
        }
        let loc = f.elem(e).loc;
        let mut t = Expr::new(ExprKind::BoolLit, loc);
        t.bval = true;
        f.elem_mut(e).props.push(Assignment::new(loc, "dil_placed", Some(Box::new(t))));
    }

    /// `function` written on an element other than the component's root, lowered onto the
    /// component under the element's member name -- see Element::local_funcs -- and checked
    /// with that element as its scope.
    pub fn lower_element_funcs(&mut self, f: &mut File, c: CompId) {
        let ci = c.idx();
        for e in self.info().elements.clone() {
            if f.elem(e).local_func_decls.is_empty() {
                continue;
            }
            let fns = std::mem::take(&mut f.elem_mut(e).local_func_decls);
            if f.elem(e).owning_repeat.is_some() || f.elem(e).repeat_owner.is_some() {
                // One of the element per copy: each call is the body, inlined.
                for mut func in fns {
                    self.resolve_func_types(f, &mut func);
                    f.elem_mut(e).repeat_funcs.push(func);
                }
                continue;
            }
            for mut func in fns {
                if f.elem(e).local_funcs.contains_key(&func.name) {
                    self.d.error(func.loc, format!("duplicate function '{}'", func.name));
                    continue;
                }
                let written = func.name.clone();
                let lowered = format!("{}{written}", f.elem(e).var);
                self.resolve_func_types(f, &mut func);
                func.name = lowered.clone();
                func.scope_elem = Some(e);
                f.elem_mut(e).local_funcs.insert(written, lowered);
                f.components[ci].funcs.push(func);
            }
        }
    }

    /// A function's parameter and return types, resolved where it is declared.
    fn resolve_func_types(&mut self, f: &File, func: &mut FuncDecl) {
        for pm in &mut func.params {
            let mut ty = std::mem::take(&mut pm.ty);
            self.resolve(f, &mut ty, func.loc);
            pm.ty = ty;
        }
        let mut ret = std::mem::take(&mut func.ret);
        self.resolve(f, &mut ret, func.loc);
        func.ret = ret;
    }

    /// `Connections { target: first; onPicked: { ... } }`. Nothing but a place to write
    /// handlers for a component held somewhere else in the tree, so the screen can gather
    /// them instead of scattering them over the instances.
    pub fn connections(&mut self, f: &mut File, e: ElemId) {
        let mut target = None;
        for (i, a) in f.elem(e).props.iter().enumerate() {
            if a.name == "target" {
                target = Some(i);
            } else {
                self.d.error(a.loc, "'Connections' takes only `target` and a handler per signal");
            }
        }
        let tv = target.and_then(|i| f.elem(e).props[i].value.as_deref()).filter(|v| v.kind == ExprKind::Ident).map(|v| (v.text.clone(), v.loc));
        let Some((name, tloc)) = tv else {
            self.d.error(f.elem(e).loc, "'Connections' needs `target:` naming an element or a global by its name");
            f.elem_mut(e).handlers.clear(); // said once: no "has no handler" for each of them after it
            return;
        };
        if let Some(g) = self.find_global(&name) {
            f.elem_mut(e).conn_global = Some(g);
            return;
        }
        // As the Connections sees it: its own copy's ids first (dilc review 2026-10-19 E2-1).
        let Some(on) = find_id(f, self.info(), &name, Some(e)) else {
            let m = format!("no element or global named '{name}'{}", did_you_mean(&name, &self.id_candidates(f)));
            self.d.error(tloc, m);
            f.elem_mut(e).handlers.clear(); // said once
            return;
        };
        // `target: root`, the component's own root: its handlers are the root's, as if
        // written on it (dilc review 2026-10-19 I7).
        let comp = self.info().comp;
        if let Some(ic) = comp
            && f.components[ic.idx()].root == Some(on)
            && f.elem(on).instance_of.is_none()
        {
            // In a copy, root_connections_in_blocks() has moved what it hears onto the copy's
            // element; what is left names nothing the component has.
            if f.elem(e).owning_repeat.is_some() {
                let cname = f.components[ic.idx()].name.clone();
                for h in &f.elem(e).handlers {
                    self.d.error(h.loc, format!("'{}' names no signal of {cname} and no property's change", h.name));
                }
                f.elem_mut(e).handlers.clear();
                return;
            }
            let hs = std::mem::take(&mut f.elem_mut(e).handlers);
            for mut h in hs {
                // Its own signals too, heard as a component based on it hears its base's.
                h.from_derived = true;
                f.elem_mut(on).handlers.push(h);
            }
            return;
        }
        if f.elem(on).instance_of.is_none() {
            self.d.error(
                tloc,
                format!("'{name}' is a {}, which has no signals; Connections points at an instance of a component, or at a global", f.elem(on).kind),
            );
            f.elem_mut(e).handlers.clear(); // said once
            return;
        }
        f.elem_mut(e).conn_target = Some(on);
    }

    /// `font: control.font`, the whole font given at once. DIL keeps a font as its parts,
    /// so the one assignment becomes one per part, each reading the same part of the value:
    /// x.font, x a control (an instance): the font.* properties x's component declares,
    /// those the element takes too; anything else, a `font` value: its family, pixelSize,
    /// weight and italic. A part the element does not take is left out rather than refused.
    pub fn font_value_pass(&mut self, f: &mut File) {
        const PARTS: [&str; 7] = ["family", "pixelSize", "weight", "italic", "bold", "strikeout", "underline"];
        for e in self.info().elements.clone() {
            let x = f.elem(e);
            if x.repeat || x.pseudo || !x.props.iter().any(|a| a.name == "font" && a.value.is_some()) {
                continue;
            }
            // What the element takes.
            let takes = |f: &File, part: &str| {
                let n = format!("font.{part}");
                let x = f.elem(e);
                if x.instance_of.is_some() { instance_prop(f, x, &n).is_some() } else { find_spec(kind_of(f, x), &n).is_some() }
            };
            let comp = self.info().comp;
            let props = std::mem::take(&mut f.elem_mut(e).props);
            let mut out = Vec::new();
            for a in props {
                let Some(v) = a.value.as_deref().filter(|_| a.name == "font") else {
                    out.push(a);
                    continue;
                };
                // x.font on a control: what that control declares -- an instance's component,
                // or this component's own. Taken for a font value, it asked for strikeout and
                // underline, which no control declares.
                let (mut from, mut own) = (None, false);
                if v.kind == ExprKind::Member && v.text == "font" && v.a.len() == 1 && v.a[0].kind == ExprKind::Ident {
                    let fe = find_id(f, self.info(), &v.a[0].text, Some(e));
                    if let Some(fe) = fe.filter(|&x| f.elem(x).instance_of.is_some()) {
                        from = Some(fe);
                    } else if let (Some(fe), Some(ic)) = (fe, comp)
                        && f.components[ic.idx()].root == Some(fe)
                        && self.find_prop(f, ic, "font.pixelSize").is_some()
                    {
                        own = true;
                    }
                }
                for part in PARTS {
                    if !takes(f, part) {
                        continue;
                    }
                    let n = format!("font.{part}");
                    if let Some(fe) = from
                        && instance_prop(f, f.elem(fe), &n).is_none()
                    {
                        continue;
                    }
                    if own && self.find_prop(f, comp.expect("own"), &n).is_none() {
                        continue;
                    }
                    if from.is_none() && !own && part == "bold" {
                        continue; // a font value says bold with its weight
                    }
                    let mut m = Expr::new(ExprKind::Member, v.loc);
                    m.text = part.into();
                    m.a.push(clone_expr(v));
                    out.push(Assignment::new(a.loc, &n, Some(Box::new(m))));
                }
            }
            f.elem_mut(e).props = out;
        }
    }

    /// A name an element was given that it does not have, said as helpfully as it can be.
    pub fn unknown_property(&mut self, f: &File, loc: Loc, e: ElemId, name: &str) {
        let x = f.elem(e);
        if (name == "contentX" || name == "contentY") && flick_kind(kind_of(f, x)) {
            let id = if x.id.is_empty() { "flick" } else { &x.id };
            self.d.error(loc, format!("'{name}' is where the content is, which a finger changes; set it from a handler, as in Component.onCompleted: {{ {id}.{name} = 100 }}"));
            return;
        }
        // A dotted name one typo from a real one is answered with that one. The lists below
        // are for when nothing is that close.
        if name.contains('.') {
            let near = did_you_mean(name, &self.element_prop_candidates(f, e));
            if !near.is_empty() {
                self.d.error(loc, format!("there is no '{name}'{near}"));
                return;
            }
        }
        if name == "layoutDirection" && x.kind == "Column" {
            self.d.error(loc, "a Column has no layoutDirection, it is one line from top to bottom");
            return;
        }
        if name.starts_with("anchors.") {
            self.d.error(
                loc,
                format!(
                    "there is no '{name}'; anchors are left, right, horizontalCenter, top, bottom, verticalCenter, baseline, fill and centerIn, with margins, leftMargin, rightMargin, topMargin, bottomMargin, horizontalCenterOffset, verticalCenterOffset and baselineOffset"
                ),
            );
            return;
        }
        if name.starts_with("Layout.") {
            self.d.error(
                loc,
                format!(
                    "there is no attached property '{name}'; DIL has Layout.fillWidth, Layout.fillHeight, Layout.preferredWidth, Layout.preferredHeight, Layout.horizontalStretchFactor, Layout.verticalStretchFactor, Layout.minimumWidth, Layout.minimumHeight, Layout.maximumWidth, Layout.maximumHeight, Layout.margins and its four sides, Layout.alignment, Layout.row, Layout.column, Layout.rowSpan and Layout.columnSpan"
                ),
            );
            return;
        }
        if name.starts_with("LayoutMirroring.") {
            self.d.error(loc, format!("there is no '{name}'; LayoutMirroring has enabled and childrenInherit"));
            return;
        }
        if name.starts_with("Keys.") {
            self.d.error(
                loc,
                format!(
                    "there is no '{name}'; Keys has enabled, priority and forwardTo, and handlers: Keys.onPressed, Keys.onReleased, Keys.onShortcutOverride, and one for each of the named keys, as in Keys.onLeftPressed"
                ),
            );
            return;
        }
        if name.starts_with("KeyNavigation.") {
            self.d.error(loc, format!("there is no '{name}'; KeyNavigation has left, right, up, down, tab and backtab"));
            return;
        }
        if name.starts_with("Drag.") {
            self.d.error(
                loc,
                format!(
                    "there is no '{name}'; Drag has active, keys, hotSpot.x, hotSpot.y, dragType, mimeData, urls, supportedActions and proposedAction, and the handlers Drag.onActiveChanged and Drag.onDragFinished"
                ),
            );
            return;
        }
        if let Some(rest) = name.strip_prefix("Accessible.") {
            let has = kAccessible.iter().map(|p| &p.name[11..]).collect::<Vec<_>>().join(", ");
            self.d.error(loc, format!("Accessible has no property '{rest}'; it has {has}"));
            return;
        }
        if let Some(dot) = name.find('.')
            && !name.as_bytes()[0].is_ascii_lowercase()
        {
            // `ButtonGroup.group: g` on something that has no `group` is that control's
            // property written from outside, and what is wrong is the control, not the
            // spelling.
            let (ty, rest) = (&name[..dot], &name[dot + 1..]);
            if self.decl.components.contains_key(ty) {
                self.d.error(loc, format!("'{}' has no property '{rest}', which is what '{name}' sets", written_kind(x)));
                return;
            }
            self.d.error(loc, format!("'{ty}' attaches nothing; DIL's attached properties are Layout.*, LayoutMirroring.*, Drag.*, Keys.*, KeyNavigation.* and Accessible.*"));
            return;
        }
        if x.kind == "Item" && look(kPanel, name).is_some() {
            self.d.error(loc, format!("an Item paints nothing, so it has no '{name}'; a Rectangle holds children the same way and draws a fill behind them"));
            return;
        }
        let m = format!("'{}' has no property '{name}'{}", written_kind(x), did_you_mean(name, &self.element_prop_candidates(f, e)));
        self.d.error(loc, m);
    }
}
