//! `a.b` (dil_sema.cpp 31462..32870): member(), value_member(), math_constant(),
//! global_prop(), note_global_read() (ident.rs), global_slot(), component_scope(),
//! keyed_slot(), language_slot(), item_backed(), platform_read(), reads_language(),
//! platform_slot(), enum_value(); with find_block() (12337), can_create_into() (34756),
//! material_attached() (15187) and builtin_shadowed() (36186).

use super::blocks::clone_expr;
use super::check::note_platform_read;
use super::declare::{enum_type, find_field, global_prop_candidates};
use super::did_you_mean::did_you_mean;
use super::element_tables::{find_spec, is_animation, is_platform_ns, is_pointer_handler, is_transform_step, native_kind, platform_prop, platform_props_of};
use super::elements::*;
use super::env::Env;
use super::info::{GeoRead, Info, MemberKey, Slot, ThroughRead};
use super::lookup::find_id;
use super::lower::id_generation;
use super::read_element::{in_binding, sees_block_element};
use super::run::Sema;
use super::tables::{kImhNames, kPlatform, kDilNumbers};
use super::tail::is_content_child;
use super::types::is_regex_match;
use super::views::{delegate_view, path_view_block};
use super::{LANGUAGE_INPUT, PlatformProp};
use super::builtins::{BUILTIN_BASE, builtin_structs};
use crate::ast::*;
use crate::parser::type_name;

/// The first block of that id, looked up as find_id() looks elements up.
pub fn find_block(f: &File, info: &Info, id: &str) -> Option<ElemId> {
    if id.is_empty() {
        return None;
    }
    if info.block_by_id_size.get() != info.repeats.len() || info.block_by_id_gen.get() != id_generation() {
        let mut m = info.block_by_id.borrow_mut();
        m.clear();
        for &r in &info.repeats {
            let id = &f.elem(r).id;
            if !id.is_empty() {
                m.entry(id.clone()).or_insert(r);
            }
        }
        info.block_by_id_size.set(info.repeats.len());
        info.block_by_id_gen.set(id_generation());
    }
    info.block_by_id.borrow().get(id).copied()
}

/// The fact's type as a .dil sees it.
pub fn platform_type(p: &PlatformProp) -> Type {
    if let Some(vt) = p.value_type
        && let Some(i) = builtin_structs().iter().position(|d| d.name == vt)
    {
        let t = Type { kind: TypeKind::Struct, name: vt.into(), st: Some(StructId(BUILTIN_BASE + i as u32)), ..Type::default() };
        return if p.ty == TypeKind::List { Type::list_of(t) } else { t };
    }
    if p.ty == TypeKind::List { Type::list_of(Type::of(p.elem)) } else { Type::of(p.ty) }
}

pub fn can_create_into(e: &Element) -> bool {
    e.instance_of.is_none() && !e.repeat && !e.pseudo && e.kind != "Loader" && !delegate_view_kind(&e.kind) && is_container(&e.kind)
}

pub fn material_attached(n: &str) -> bool {
    matches!(n, "accent" | "foreground" | "background" | "primary" | "theme" | "elevation")
}

/// Whether this element's runtime class derives dil::Item, so a pointer to it can stand in
/// emit's $ITEM slot. The kinds here become plain structs or non-item classes (defs,
/// animations, handlers, path steps, validators).
pub fn item_backed(e: &Element) -> bool {
    let k = e.kind.as_str();
    if k == "ShaderEffect" || k.starts_with("ShaderEffect#") {
        return false;
    }
    if is_animation(k) || is_pointer_handler(k) || is_transform_step(k) {
        return false;
    }
    const NOT: &[&str] = &[
        "Behavior",
        "Gradient",
        "GradientStop",
        "GridMesh",
        "LayerMultiEffect",
        "Path",
        "PathMove",
        "PathLine",
        "PathQuad",
        "PathCubic",
        "PathArc",
        "PathSvg",
        "PathAngleArc",
        "PathRectangle",
        "PathPolyline",
        "PathMultiline",
        "PathCurve",
        "PathText",
        "PathAttribute",
        "PathPercent",
        "ShapeLinearGradient",
        "ShapeRadialGradient",
        "ShapeConicalGradient",
        "Matrix4x4",
        "IntValidator",
        "DoubleValidator",
        "RegularExpressionValidator",
    ];
    !NOT.contains(&k)
}

/// Whether a checked expression can be evaluated where a component polls its keyed reads
/// (dil_emit.cpp's keyed_rev(), at component scope): it names nothing that only a function
/// body, a block binding or one copy of a repeated block has.
pub fn component_scope(f: &File, e: &Expr) -> bool {
    if e.kind == ExprKind::Stmts || e.block.is_some() {
        return false;
    }
    if matches!(
        e.r#ref,
        Ref::Param
            | Ref::Local
            | Ref::RepeatVar
            | Ref::ModelRow
            | Ref::BlockProp
            | Ref::StateSet
            | Ref::ViewTransition
            | Ref::ViewCurrent
            | Ref::ViewDelay
            | Ref::ViewSection
            | Ref::DelegateGroup
            | Ref::PathPlace
            | Ref::TableCell
            | Ref::ReqResult
            | Ref::QryResult
    ) {
        return false;
    }
    if let Some(r) = e.ref_elem
        && (f.elem(r).owning_repeat.is_some() || f.elem(r).repeat)
    {
        return false;
    }
    if let Some(o) = e.object.as_deref()
        && !component_scope(f, o)
    {
        return false;
    }
    e.a.iter().all(|x| component_scope(f, x)) && e.parts.iter().all(|p| p.expr.as_deref().is_none_or(|x| component_scope(f, x)))
}

/// A Number literal of `v` in place of `e`.
fn number(e: &mut Expr, v: f64) -> Type {
    e.kind = ExprKind::Number;
    e.num = v;
    e.is_int = true;
    e.a.clear();
    e.ty = Type::of(TypeKind::Int);
    e.ty.clone()
}

fn unknown(e: &mut Expr) -> Type {
    e.ty = Type::default();
    e.ty.clone()
}

/// `e.a[0]` as a plain name (Ident), or None.
fn base_ident(e: &Expr) -> Option<&str> {
    let b = &e.a[0];
    (b.kind == ExprKind::Ident).then_some(b.text.as_str())
}

impl Sema<'_> {
    /// Toast, SystemToast, Notification, Work: builtin namespaces an app's own component or
    /// global of the same name wins over -- an app has a Notification as often as a
    /// Toast.
    pub fn builtin_shadowed(&self, name: &str) -> bool {
        if !matches!(name, "Toast" | "SystemToast" | "Notification" | "Work") {
            return false;
        }
        self.decl.components.contains_key(name) || self.decl.all_components.contains(name) || self.decl.globals.contains_key(name)
    }

    pub fn toast_shadowed(&self) -> bool {
        self.builtin_shadowed("Toast")
    }

    fn find_id_here(&self, f: &File, env: &Env, n: &str) -> Option<ElemId> {
        if !env.info {
            return None;
        }
        find_id(f, self.current_info.as_ref()?, n, env.elem)
    }

    pub fn member(&mut self, f: &mut File, e: &mut Expr, env: &mut Env) -> Type {
        if self.testcase_inner_read(f, e, env) {
            return e.ty.clone();
        }

        // Nav.Route.book: a value of the enum a .nav's routes are, which dilc declares as
        // NavRoute.
        {
            let b = &e.a[0];
            if b.kind == ExprKind::Member
                && b.text == "Route"
                && b.a.len() == 1
                && b.a[0].kind == ExprKind::Ident
                && !self.is_local_or_param(env, &b.a[0].text)
                && self.find_id_here(f, env, &b.a[0].text).is_none()
                && let Some(g) = self.find_global(&b.a[0].text)
                && f.globals[g.idx()].routes
            {
                let en = format!("{}Route", f.globals[g.idx()].name);
                let b = &mut e.a[0];
                b.kind = ExprKind::Ident;
                b.text = en;
                b.a.clear();
            }
        }

        // Dil.application.state, Dil.application.screens: Application's, as
        // is spelled them.
        {
            let b = &e.a[0];
            if b.kind == ExprKind::Member
                && b.text == "application"
                && b.a.len() == 1
                && b.a[0].kind == ExprKind::Ident
                && b.a[0].text == "Dil"
                && !self.is_local_or_param(env, "Dil")
                && self.find_id_here(f, env, "Dil").is_none()
            {
                if let Some(pp) = platform_prop("Application", &e.text) {
                    return self.platform_read(f, e, pp, env);
                }
                self.d.error(e.loc, format!("'Dil.application' has no '{}'; DIL has Dil.application.{}", e.text, platform_props_of("Application")));
                return unknown(e);
            }
        }

        // Dil.platform.os, Dil.platform.os: a platform fact (kPlatform). An element with the
        // id Dil wins, as one named Screen does.
        {
            let b = &e.a[0];
            if b.kind == ExprKind::Member
                && b.text == "platform"
                && b.a.len() == 1
                && b.a[0].kind == ExprKind::Ident
                && b.a[0].text == "Dil"
                && !self.is_local_or_param(env, &b.a[0].text)
                && self.find_id_here(f, env, &b.a[0].text).is_none()
            {
                if let Some(pp) = platform_prop("$platform", &e.text) {
                    return self.platform_read(f, e, pp, env);
                }
                let q = b.a[0].text.clone();
                self.d.error(e.loc, format!("'{q}.platform' has no '{}'; DIL has {q}.platform.{}", e.text, platform_props_of("$platform")));
                return unknown(e);
            }
        }

        // `control.indicator && ...`: a control's slot read as a value, which may be tested for
        // null. A DIL slot always holds its item, so it is true. (Its size is the control's
        // `indicator.width` and the like.)
        if let Some(bn) = base_ident(e).map(str::to_string)
            && !self.is_local_or_param(env, &bn)
            && env.info
            && let Some(on) = self.element_named(f, &bn, env)
        {
            let o = f.elem(on);
            let via_inst = o.instance_of.is_some_and(|ic| f.components[ic.idx()].find_slot(&e.text).is_some()) && instance_prop(f, o, &e.text).is_none();
            let via_root = env.comp.is_some_and(|c| {
                let cc = &f.components[c.idx()];
                cc.root == Some(on) && cc.find_slot(&e.text).is_some()
            }) && !env.comp.is_some_and(|c| self.find_prop(f, c, &e.text).is_some());
            if via_inst || via_root {
                let at = e.loc;
                *e = Expr::new(ExprKind::BoolLit, at);
                e.bval = true;
                e.ty = Type::of(TypeKind::Bool);
                return e.ty.clone();
            }
        }

        // `dialog.visible` read on a popup -- a Popup, a Dialog, a Menu, a Drawer, a
        // MessageDialog -- is whether it is up. The instance's root item is
        // always "visible", so read as an item's it would always be true. A popup is a
        // component with a bool `opened` and open() and close().
        if e.text == "visible"
            && let Some(bn) = base_ident(e).map(str::to_string)
            && !self.is_local_or_param(env, &bn)
            && env.info
            && let Some(on) = self.element_named(f, &bn, env)
            && let Some(ic) = f.elem(on).instance_of
            && self.is_popup(f, ic.idx())
        {
            e.text = "opened".into();
        }

        // childrenRect: the box an item's children cover, which for
        // children placed by x and y is what the item measures to with no size of its own
        // -- its implicit size. Read so, it is no layout cycle: `height:
        // childrenRect.height` is allowed.
        {
            let b = &e.a[0];
            let owner = if b.kind == ExprKind::Ident && b.text == "childrenRect" && !self.is_local_or_param(env, &b.text) {
                env.elem.or_else(|| if env.func.is_none() { env.comp.and_then(|c| f.components[c.idx()].root) } else { None })
            } else if b.kind == ExprKind::Member && b.text == "childrenRect" && b.a.len() == 1 && b.a[0].kind == ExprKind::Ident && !self.is_local_or_param(env, &b.a[0].text) {
                let n = b.a[0].text.clone();
                self.element_named(f, &n, env)
            } else {
                None
            };
            if let Some(owner) = owner {
                if e.text == "x" || e.text == "y" {
                    e.kind = ExprKind::Number;
                    e.num = 0.0;
                    e.is_int = false;
                    e.a.clear();
                    e.ty = Type::of(TypeKind::Real);
                    return e.ty.clone();
                }
                if e.text != "width" && e.text != "height" {
                    self.d.error(e.loc, "childrenRect has x, y, width and height");
                    return unknown(e);
                }
                e.r#ref = Ref::Implicit;
                e.ref_elem = Some(owner);
                e.ref_what = if e.text == "width" { b'w' } else { b'h' };
                if let Some(at) = env.slot {
                    let s = self.slot_mut(at);
                    s.implicit_reads.push(owner);
                    s.deps.push(0);
                }
                e.ty = Type::of(TypeKind::Real);
                return e.ty.clone();
            }
        }

        // `result.<member>` inside a Request's handler: what the .req said the answer maps
        // into. Only the parts whose declared type DIL has are here, and an object, a list or an untyped document is C++'s to read.
        // ...and a Query's, which reads the row a `returns: one` came back with, or the
        // scalar.
        if base_ident(e) == Some("result")
            && !self.is_local_or_param(env, "result")
            && let Some(el) = env.elem
            && self.find_id_here(f, env, "result").is_none()
        {
            let k = kind_of(f, f.elem(el)).to_string();
            if k == "Request" {
                return self.request_result(f, e, el, env);
            }
            if k == "Query" {
                return self.query_result(f, e, el, env);
            }
        }

        // `ListView.view.width` in a delegate: the view it is in. And `PathView.view.width`
        // in a PathView's.
        {
            let b = &e.a[0];
            if b.kind == ExprKind::Member && b.text == "view" && !b.a.is_empty() && b.a[0].kind == ExprKind::Ident {
                let n = b.a[0].text.clone();
                if (view_kind(&n) || n == "PathView" || n == "TableView" || n == "TreeView") && !self.is_local_or_param(env, &n) {
                    let path = n == "PathView";
                    let table = n == "TableView" || n == "TreeView";
                    let blk = if path {
                        path_view_block(f, env.elem)
                    } else if table {
                        self.table_block(f, env.elem)
                    } else {
                        delegate_view(f, env.elem)
                    };
                    let Some(view) = blk.and_then(|b| f.elem(b).parent) else {
                        let m = if path {
                            "'PathView.view' is read in a PathView's delegate"
                        } else if table {
                            "'TableView.view' is read in a TableView's delegate"
                        } else {
                            "'ListView.view' is read in a ListView's delegate"
                        };
                        self.d.error(e.loc, m);
                        return unknown(e);
                    };
                    let t = e.text.clone();
                    if self.read_element(f, e, view, &t, env) {
                        return e.ty.clone();
                    }
                    self.d.error(e.loc, format!("a {} has no property '{}'", f.elem(view).kind, e.text));
                    return unknown(e);
                }
            }
        }

        // A property two groups deep on the element this code is on, as the handlers
        // have them: `centroid.position.x` inside a PinchHandler.
        if let Some(el) = env.elem {
            let b = &e.a[0];
            if b.kind == ExprKind::Member && b.a[0].kind == ExprKind::Ident {
                let first = b.a[0].text.clone();
                let dotted = format!("{first}.{}.{}", b.text, e.text);
                if !self.is_local_or_param(env, &first)
                    && self.find_id_here(f, env, &first).is_none()
                    && find_spec(kind_of(f, f.elem(el)), &dotted).is_some()
                    && self.read_element(f, e, el, &dotted, env)
                {
                    return e.ty.clone();
                }
            }
        }

        // A grouped property read through its element: `band.border.color`, and
        // `list.font.pixelSize`. Two dots, so the base is itself a Member.
        {
            let b = &e.a[0];
            if b.kind == ExprKind::Member && b.a[0].kind == ExprKind::Ident && !self.is_local_or_param(env, &b.a[0].text) {
                let (first, dotted) = (b.a[0].text.clone(), format!("{}.{}", b.text, e.text));
                if let Some(on) = self.element_named(f, &first, env) {
                    // The component's own grouped property, through its root's id:
                    // `control.font.pixelSize`, `control.indicator.width` in a component
                    // based on a control.
                    if env.comp.is_some_and(|c| f.components[c.idx()].root == Some(on)) && self.component_prop(f, e, env, &dotted) {
                        return e.ty.clone();
                    }
                    if (find_spec(&f.elem(on).kind, &dotted).is_some() || instance_prop(f, f.elem(on), &dotted).is_some()) && self.read_element(f, e, on, &dotted, env) {
                        return e.ty.clone();
                    }
                }
            }
        }

        // Two groups deep through its element: `dh.centroid.position.x`, as the handlers'
        // tables spell the event point.
        {
            let b = &e.a[0];
            if b.kind == ExprKind::Member && b.a.len() == 1 && b.a[0].kind == ExprKind::Member && b.a[0].a.len() == 1 && b.a[0].a[0].kind == ExprKind::Ident {
                let first = b.a[0].a[0].text.clone();
                let dotted = format!("{}.{}.{}", b.a[0].text, b.text, e.text);
                if !self.is_local_or_param(env, &first)
                    && let Some(on) = self.element_named(f, &first, env)
                    && find_spec(kind_of(f, f.elem(on)), &dotted).is_some()
                    && self.read_element(f, e, on, &dotted, env)
                {
                    return e.ty.clone();
                }
            }
        }

        // Material.accent, and root.Material.accent: an attached property, inherited down
        // the tree (material_pre_pass()).
        if material_attached(&e.text) && !self.is_local_or_param(env, "Material") {
            let b = &e.a[0];
            if b.kind == ExprKind::Ident && b.text == "Material" && self.find_id_here(f, env, "Material").is_none() {
                return self.material_read(f, e, env, env.elem);
            }
            if b.kind == ExprKind::Member && b.text == "Material" && !b.a.is_empty() && b.a[0].kind == ExprKind::Ident && !self.is_local_or_param(env, &b.a[0].text) {
                let n = b.a[0].text.clone();
                if let Some(on) = self.element_named(f, &n, env) {
                    return self.material_read(f, e, env, Some(on));
                }
            }
        }
        // `root.Material.Dark`: a constant, the same through any element.
        {
            let b = &e.a[0];
            if !material_attached(&e.text)
                && b.kind == ExprKind::Member
                && b.text == "Material"
                && b.a.len() == 1
                && b.a[0].kind == ExprKind::Ident
                && !self.is_local_or_param(env, &b.a[0].text)
                && !self.is_local_or_param(env, "Material")
                && self.element_named(f, &b.a[0].text.clone(), env).is_some()
            {
                let b = &mut e.a[0];
                b.kind = ExprKind::Ident;
                b.a.clear();
                return self.member(f, e, env);
            }
        }

        // ToolTip.text, and `it.ToolTip.text`: what the element itself wrote for it.
        if matches!(e.text.as_str(), "text" | "visible" | "delay" | "timeout") && !self.is_local_or_param(env, "ToolTip") {
            let b = &e.a[0];
            let on = if b.kind == ExprKind::Ident && b.text == "ToolTip" && self.find_id_here(f, env, "ToolTip").is_none() {
                env.elem
            } else if b.kind == ExprKind::Member && b.text == "ToolTip" && !b.a.is_empty() && b.a[0].kind == ExprKind::Ident && !self.is_local_or_param(env, &b.a[0].text) {
                let n = b.a[0].text.clone();
                self.element_named(f, &n, env)
            } else {
                None
            };
            if let Some(on) = on {
                let Some(w) = find_assignment(f.elem(on), &format!("ToolTip.{}", e.text)).and_then(|a| a.value.as_deref()).map(clone_expr) else {
                    self.d.error(e.loc, format!("'ToolTip.{}' is read where the element wrote it; nothing did here", e.text));
                    return unknown(e);
                };
                if !sees_block_element(f, env, on) {
                    self.d.error(
                        e.loc,
                        format!(
                            "'{}' is inside a repeated block, and there is one of it per copy; its ToolTip can only be read from inside that block",
                            element_name(f.elem(on))
                        ),
                    );
                    return unknown(e);
                }
                let loc = e.loc;
                *e = w;
                e.loc = loc;
                // The value is read where it was written: its names are the element's, not
                // the reader's locals or the reader's own properties (review 2026-11-08).
                let mut at = env.clone();
                at.elem = Some(on);
                at.scope = None;
                at.body = None;
                at.params = None;
                at.func = None;
                return self.check(f, e, &mut at, Type::default());
            }
        }

        // ViewTransition.index and the rest, inside a positioner's transition.
        if base_ident(e) == Some("ViewTransition")
            && !self.is_local_or_param(env, "ViewTransition")
            && !(env.info && self.current_info.as_ref().and_then(|i| find_id(f, i, "ViewTransition", None)).is_some())
        {
            return self.view_transition(f, e, env);
        }

        // A DelegateModel group's count, by its id or as `vm.items`.
        if let Some((dm, bit)) = self.group_ref(f, &e.a[0], env) {
            return self.group_member(f, e, dm, bit, env);
        }

        // A field of a delegate's row.
        if self.row_member(f, e, env) {
            return e.ty.clone();
        }

        // `band.first.value`, a grouped property of an instance, which is one flat property
        // under a name written with a dot.
        {
            let b = &e.a[0];
            if b.kind == ExprKind::Member && b.a[0].kind == ExprKind::Ident && env.info && !self.is_local_or_param(env, &b.a[0].text) {
                let (first, dotted) = (b.a[0].text.clone(), format!("{}.{}", b.text, e.text));
                if let Some(on) = self.find_id_here(f, env, &first)
                    && f.elem(on).instance_of.is_some()
                    && instance_prop(f, f.elem(on), &dotted).is_some()
                    && self.read_element(f, e, on, &dotted, env)
                {
                    return e.ty.clone();
                }
            }
        }

        // A value's member -- a struct's field, a list's length -- when the base is not a
        // plain name, or names a local or a parameter.
        let Some(bt) = base_ident(e).map(str::to_string) else { return self.value_member(f, e, env) };
        if self.is_local_or_param(env, &bt) || Sema::is_global_sibling(f, env, &bt) {
            return self.value_member(f, e, env);
        }

        // A ListModel's or a Repeater's count.
        if env.info {
            if let Some(lm) = self.find_id_here(f, env, &bt)
                && matches!(f.elem(lm).kind.as_str(), "SortFilterModel" | "DelegateModel")
            {
                if e.text != "count" {
                    let m = if f.elem(lm).kind == "SortFilterModel" {
                        format!("a SortFilterModel has count, get(i), mapToSource(i) and mapFromSource(i); not '{}'", e.text)
                    } else {
                        format!("a DelegateModel has count, and items and its groups have theirs, as in {}.items.count; not '{}'", f.elem(lm).id, e.text)
                    };
                    self.d.error(e.loc, m);
                    return unknown(e);
                }
                let mut b = std::mem::take(&mut e.a[0]);
                self.sort_filter_value(f, &mut b, lm, env);
                e.a[0] = b;
                return self.model_count(f, e, env);
            }
            if let Some(lm) = self.find_id_here(f, env, &bt)
                && f.elem(lm).kind == "ListModel"
            {
                if e.text != "count" {
                    self.d.error(e.loc, format!("a ListModel has count, and get(i) for a row; not '{}'", e.text));
                    return unknown(e);
                }
                let mut b = std::mem::take(&mut e.a[0]);
                self.list_model_value(f, &mut b, lm, env);
                e.a[0] = b;
                return self.model_count(f, e, env);
            }
            if let Some(blk) = self.current_info.as_ref().and_then(|i| find_block(f, i, &bt)) {
                if e.text != "count" {
                    self.d.error(e.loc, format!("a Repeater has count; not '{}'", e.text));
                    return unknown(e);
                }
                e.r#ref = Ref::ModelCount;
                e.ref_elem = Some(blk);
                e.ref_what = b'r';
                let rcs = f.elem(blk).repeat_count_slot;
                if let Some(at) = env.slot
                    && rcs >= 0
                {
                    self.slot_mut(at).deps.push(rcs);
                }
                e.ty = Type::of(TypeKind::Int);
                return e.ty.clone();
            }
        }

        // A grouped property of the element this binding is on: `border.color`.
        if let Some(el) = env.elem {
            let dotted = format!("{bt}.{}", e.text);
            if find_spec(&f.elem(el).kind, &dotted).is_some() && self.read_element(f, e, el, &dotted, env) {
                return e.ty.clone();
            }
        }

        if let Some(t) = self.member_constant(f, e, env, &bt) {
            return t;
        }

        // Screen.width, Application.state, Clipboard.text -- the platform, read the way a
        // global's property is. An element with one of those ids wins, the way it does for
        // Loader and Animation above, so a screen that already had a `Screen` of its own
        // still compiles.
        if is_platform_ns(&bt) && !self.builtin_shadowed(&bt) && self.find_id_here(f, env, &bt).is_none() {
            if let Some(pp) = platform_prop(&bt, &e.text) {
                return self.platform_read(f, e, pp, env);
            }
            self.d.error(e.loc, format!("'{bt}' has no '{}'; DIL has {bt}.{}", e.text, platform_props_of(&bt)));
            return unknown(e);
        }

        // Popup.CloseOnEscape: a value of an enum a component declares, which is its
        // number. An element with that id wins, as it does above.
        if let Some(sc) = self.decl.scope_consts.get(&bt)
            && self.find_id_here(f, env, &bt).is_none()
        {
            let Some(&v) = sc.get(&e.text) else {
                let names: Vec<String> = sc.keys().cloned().collect();
                self.d.error(e.loc, format!("'{bt}' has no value '{}'{}", e.text, did_you_mean(&e.text, &names)));
                return unknown(e);
            };
            return number(e, v as f64);
        }

        // Font.Bold and the other weights, outside Text's own font.weight (which reads them
        // by name): a control's font.weight, a comparison -- a font's numbers.
        // Unless the app has a Font of its own.
        if bt == "Font" && !self.builtin_shadowed(&bt) && self.find_id_here(f, env, &bt).is_none() && self.find_global("Font").is_none() {
            const WEIGHTS: &[(&str, i32)] = &[
                ("Thin", 100),
                ("ExtraLight", 200),
                ("Light", 300),
                ("Normal", 400),
                ("Medium", 500),
                ("DemiBold", 600),
                ("Bold", 700),
                ("ExtraBold", 800),
                ("Black", 900),
            ];
            if let Some(&(_, v)) = WEIGHTS.iter().find(|w| w.0 == e.text) {
                return number(e, v as f64);
            }
        }

        // Toast.Short and Toast.Long, what Toast.show() takes -- unless the app has a Toast
        // of its own.
        if (bt == "Toast" || bt == "SystemToast") && !self.builtin_shadowed(&bt) && self.find_id_here(f, env, &bt).is_none() && (e.text == "Short" || e.text == "Long") {
            return number(e, if e.text == "Long" { 1.0 } else { 0.0 });
        }

        // Theme.accent
        if let Some(g) = self.find_global(&bt) {
            return self.global_prop(f, e, g, env);
        }

        // Direction.Up
        if let Some(&en) = self.decl.enums.get(&bt) {
            return self.enum_value(f, e, en);
        }
        // Nothing is in scope: a global's initial value, which is a constant.
        let Some(ci) = env.comp else {
            self.d.error(e.a[0].loc, format!("'{bt}' is not in scope here"));
            return unknown(e);
        };

        // A copy: read_element() may fold the read into a literal and free `base`
        // (layoutDirection, flow), and q is read after it (dilc review 2026-11-01).
        let q = bt;
        let root = f.components[ci.idx()].root.expect("a component's root");
        let target;

        // A component's root -- the root element, or one of the component's own
        // properties, which are put on it -- reads what holds it while it runs: its size,
        // watched as geometry is.
        if q == "parent" && env.func.is_none() && (env.elem.is_none() || (env.elem == Some(root) && f.elem(root).parent.is_none())) {
            if e.text != "width" && e.text != "height" {
                self.d.error(e.loc, format!("a component's root reads its parent's width and height; '{}' is not one of them", e.text));
                return unknown(e);
            }
            e.r#ref = Ref::ParentGeom;
            e.ref_elem = Some(root);
            e.ref_what = if e.text == "width" { b'w' } else { b'h' };
            if let Some(at) = env.slot {
                let w = e.ref_what;
                let s = self.slot_mut(at);
                s.geo_reads.push(GeoRead { elem: Some(root), what: w, of_parent: true, ..GeoRead::default() });
                s.deps.push(0); // converted to dp
            }
            e.ty = Type::of(TypeKind::Real);
            return e.ty.clone();
        }
        if q == "parent" {
            let Some(el) = env.elem else {
                let m = if env.func.is_some() {
                    "'parent' is not in scope in a function, which belongs to the component; name the element by its id"
                } else {
                    "'parent' only means something inside an element"
                };
                self.d.error(e.a[0].loc, m);
                return unknown(e);
            };
            let Some(p) = f.elem(el).parent else {
                self.d.error(e.a[0].loc, "the root element has no parent in DIL");
                return unknown(e);
            };
            target = p;
        } else if q == f.components[ci.idx()].name || f.elem(root).has_id(&q) {
            target = root;
        } else if let Some(t) = self.current_info.as_ref().and_then(|i| find_id(f, i, &q, env.elem)) {
            target = t;
        } else {
            // A grouped property of this component, as in icon.source.
            let dotted = format!("{q}.{}", e.text);
            if self.component_prop(f, e, env, &dotted) {
                return e.ty.clone();
            }
            // Not an element, so a value: a component property's field, say.
            return self.value_member(f, e, env);
        }

        // The root element and the component share one namespace.
        if target == root {
            let t = e.text.clone();
            if self.component_prop(f, e, env, &t) {
                return e.ty.clone();
            }
        }

        // A property the element declared (lowered: local_props).
        if let Some(lp) = f.elem(target).local_props.get(&e.text).cloned() {
            if let Some(li) = f.elem(target).local_in {
                if !sees_block_element(f, env, target) {
                    self.d.error(
                        e.loc,
                        format!("'{}' is inside a repeated block, and there is one of it per copy; it can only be read from inside that block", element_name(f.elem(target))),
                    );
                    return unknown(e);
                }
                return self.block_prop_read(f, e, li, &lp, env);
            }
            if self.component_prop(f, e, env, &lp) {
                return e.ty.clone();
            }
        }

        // What was created into a container.
        if (e.text == "count" || e.text == "children") && can_create_into(f.elem(target)) && find_spec(kind_of(f, f.elem(target)), &e.text).is_none() {
            return self.created_read(f, e, env, target);
        }

        // `monthGrid.month`: what the grid was given, as written.
        if f.elem(target).cal_month.is_some() && (e.text == "month" || e.text == "year") {
            let t = f.elem(target);
            let given = if e.text == "month" { t.cal_month.as_deref() } else { t.cal_year.as_deref() };
            *e = clone_expr(given.expect("a calendar's month and year"));
            return self.check(f, e, env, Type::of(TypeKind::Int));
        }

        // A content child's parent is the instance's content item, its contentItem: its
        // width and height are what layout gave that item -- inside a Dialog's padding --
        // never the instance's own implicit or bound size, which is the whole card
        // (`TextField { width: parent.width }` in a Dialog ran past its edges).
        let content_child = env.elem.is_some_and(|el| is_content_child(f, f.elem(el)));
        if q == "parent" && content_child && (e.text == "width" || e.text == "height") {
            e.r#ref = Ref::Geom;
            e.ref_elem = Some(target);
            e.ref_what = if e.text == "width" { b'w' } else { b'h' };
            e.ref_content = true;
            if let Some(at) = env.slot {
                let w = e.ref_what;
                let s = self.slot_mut(at);
                s.geo_reads.push(GeoRead { elem: Some(target), what: w, ..GeoRead::default() });
                s.deps.push(0); // converted to dp
            }
            e.ty = Type::of(TypeKind::Real);
            return e.ty.clone();
        }

        let t = e.text.clone();
        if self.read_element(f, e, target, &t, env) {
            if q == "parent" && e.r#ref == Ref::Geom && content_child {
                e.ref_content = true;
            }
            return e.ty.clone();
        }

        let m = format!("'{q}' ({}) has no property '{}'{}", f.elem(target).kind, e.text, did_you_mean(&e.text, &self.element_prop_candidates(f, target)));
        self.d.error(e.loc, m);
        unknown(e)
    }

    /// member()'s named constants, from `Math.PI` to `Drag.XAxis` and `Dil.Key_Left`: the
    /// part of it between a grouped property of the element and the platform's names.
    fn member_constant(&mut self, f: &mut File, e: &mut Expr, env: &mut Env, bt: &str) -> Option<Type> {
        // Math.PI
        if bt == "Math" {
            return Some(self.math_constant(e));
        }

        // PathView's names.
        if bt == "PathView" && !self.id_here(f, env, bt) {
            return Some(self.path_view_name(f, e, env));
        }

        // ObjectModel.index, in one of its items: where it is.
        if bt == "ObjectModel" && !self.id_here(f, env, bt) {
            let mut item = env.elem;
            while let Some(i) = item
                && f.elem(i).object_index < 0
            {
                item = f.elem(i).parent;
            }
            if e.text != "index" {
                self.d.error(e.loc, format!("ObjectModel has index, in one of its items; not '{}'", e.text));
                return Some(unknown(e));
            }
            let Some(item) = item else {
                self.d.error(e.loc, "'ObjectModel.index' is read in one of an ObjectModel's items");
                return Some(unknown(e));
            };
            return Some(number(e, f.elem(item).object_index as f64));
        }

        // Material.Red ... Material.BlueGrey, Material.Shade50 ... Material.ShadeA700,
        // Material.Light / Dark / System: the numbers Material.color() and Material.shade()
        // take, in order.
        if bt == "Material" && (!env.info || !self.id_here(f, env, bt)) {
            const NAMES: &[(&str, i32)] = &[
                ("Red", 0),
                ("Pink", 1),
                ("Purple", 2),
                ("DeepPurple", 3),
                ("Indigo", 4),
                ("Blue", 5),
                ("LightBlue", 6),
                ("Cyan", 7),
                ("Teal", 8),
                ("Green", 9),
                ("LightGreen", 10),
                ("Lime", 11),
                ("Yellow", 12),
                ("Amber", 13),
                ("Orange", 14),
                ("DeepOrange", 15),
                ("Brown", 16),
                ("Grey", 17),
                ("BlueGrey", 18),
                ("Shade50", 0),
                ("Shade100", 1),
                ("Shade200", 2),
                ("Shade300", 3),
                ("Shade400", 4),
                ("Shade500", 5),
                ("Shade600", 6),
                ("Shade700", 7),
                ("Shade800", 8),
                ("Shade900", 9),
                ("ShadeA100", 10),
                ("ShadeA200", 11),
                ("ShadeA400", 12),
                ("ShadeA700", 13),
                ("Light", 0),
                ("Dark", 1),
                ("System", 2),
                // Material.roundedScale's, in numbers.
                ("NotRounded", 0),
                ("ExtraSmallScale", 4),
                ("SmallScale", 8),
                ("MediumScale", 12),
                ("LargeScale", 16),
                ("ExtraLargeScale", 28),
                ("FullScale", 1000),
            ];
            if let Some(&(_, v)) = NAMES.iter().find(|n| n.0 == e.text) {
                return Some(number(e, v as f64));
            }
            // The read-only palette -- Material.hintTextColor, dividerColor,
            // secondaryTextColor and the rest -- is the style's Theme, under the same
            // names.
            if let Some(theme) = self.find_global("Theme")
                && f.globals[theme.idx()].props.iter().any(|p| p.name == e.text)
            {
                e.a[0].text = "Theme".into();
                return Some(self.member(f, e, env));
            }
            let names: Vec<&str> = NAMES.iter().map(|n| n.0).collect();
            self.d.error(e.loc, format!("Material has no '{}'{}", e.text, did_you_mean(&e.text, &names)));
            return Some(unknown(e));
        }

        // PointerDevice.Mouse | PointerDevice.Stylus, for acceptedDevices.
        if bt == "PointerDevice" && (!env.info || !self.id_here(f, env, bt)) {
            const NAMES: &[(&str, i32)] = &[
                ("Unknown", 1),
                ("Mouse", 2),
                ("TouchScreen", 4),
                ("TouchPad", 8),
                ("Puck", 16),
                ("Stylus", 32),
                ("Airbrush", 64),
                ("AllDevices", 0x7f),
            ];
            if let Some(&(_, v)) = NAMES.iter().find(|n| n.0 == e.text) {
                return Some(number(e, v as f64));
            }
            let names: Vec<&str> = NAMES.iter().map(|n| n.0).collect();
            self.d.error(e.loc, format!("PointerDevice has no '{}'{}", e.text, did_you_mean(&e.text, &names)));
            return Some(unknown(e));
        }

        // TableView's positions, for positionViewAtCell.
        if bt == "TableView" && !self.id_here(f, env, bt) {
            const NAMES: &[(&str, i32)] = &[
                ("AlignLeft", 0x1),
                ("AlignRight", 0x2),
                ("AlignHCenter", 0x4),
                ("AlignTop", 0x20),
                ("AlignBottom", 0x40),
                ("AlignVCenter", 0x80),
                ("AlignCenter", 0x84),
                ("Visible", 0x1000),
                ("Contain", 0x2000),
                // selectionBehavior, selectionMode and editTriggers
                ("SelectionDisabled", 0),
                ("SelectCells", 1),
                ("SelectRows", 2),
                ("SelectColumns", 3),
                ("SingleSelection", 0),
                ("ContiguousSelection", 1),
                ("ExtendedSelection", 2),
                ("NoEditTriggers", 0),
                ("SingleTapped", 1),
                ("DoubleTapped", 2),
                ("SelectedTapped", 4),
                ("EditKeyPressed", 8),
                ("AnyKeyPressed", 16),
            ];
            if let Some(&(_, v)) = NAMES.iter().find(|n| n.0 == e.text) {
                return Some(number(e, v as f64));
            }
            self.d.error(
                e.loc,
                format!(
                    "TableView names positions -- AlignLeft, AlignRight, AlignHCenter, AlignTop, AlignBottom, AlignVCenter, AlignCenter, Visible and Contain -- selection behaviors (SelectionDisabled, SelectCells, SelectRows, SelectColumns), selection modes (SingleSelection, ContiguousSelection, ExtendedSelection) and edit triggers (NoEditTriggers, SingleTapped, DoubleTapped, SelectedTapped, EditKeyPressed, AnyKeyPressed) -- and in a delegate view; not '{}'",
                    e.text
                ),
            );
            return Some(unknown(e));
        }

        // DelegateModel.inSelected, in a delegate.
        if bt == "DelegateModel" && !self.id_here(f, env, bt) {
            return Some(self.delegate_attached(f, e, env));
        }

        // ListView.Beginning ... ListView.SnapPosition, for positionViewAtIndex.
        if view_kind(bt) && !self.id_here(f, env, bt) && e.text != "Horizontal" && e.text != "Vertical" {
            const NAMES: &[(&str, i32)] = &[
                ("Beginning", 0),
                ("Center", 1),
                ("End", 2),
                ("Visible", 3),
                ("Contain", 4),
                ("SnapPosition", 5),
                ("NoHighlightRange", 0),
                ("ApplyRange", 1),
                ("StrictlyEnforceRange", 2),
                ("NoSnap", 0),
                ("SnapToItem", 1),
                ("SnapOneItem", 2),
                ("SnapToRow", 1), // GridView's names for the same two
                ("SnapOneRow", 2),
                ("InlineHeader", 0),
                ("OverlayHeader", 1),
                ("PullBackHeader", 2),
                ("InlineFooter", 0),
                ("OverlayFooter", 1),
                ("PullBackFooter", 2),
                ("FlowLeftToRight", 0),
                ("FlowTopToBottom", 1),
            ];
            let v = NAMES.iter().rev().find(|n| n.0 == e.text).map_or(-1, |n| n.1);
            if v < 0 && e.text == "isCurrentItem" {
                return Some(self.view_current(f, e, env));
            }
            if v < 0 && e.text == "delayRemove" {
                let Some(blk) = delegate_view(f, env.elem) else {
                    self.d.error(e.loc, "'ListView.delayRemove' is a ListView delegate's");
                    return Some(unknown(e));
                };
                if in_binding(env) {
                    self.d.error(e.loc, "a binding cannot read ListView.delayRemove; read it in a handler");
                }
                e.kind = ExprKind::Ident;
                e.a.clear();
                e.r#ref = Ref::ViewDelay;
                e.ref_elem = Some(blk);
                e.ty = Type::of(TypeKind::Bool);
                return Some(e.ty.clone());
            }
            if v < 0 && matches!(e.text.as_str(), "section" | "previousSection" | "nextSection") {
                return Some(self.view_section_read(f, e, env));
            }
            if v < 0 {
                self.d.error(
                    e.loc,
                    format!(
                        "ListView has no '{}': it names positions (Beginning ... SnapPosition), ranges, snap modes, header and footer placements, Horizontal and Vertical, and in a delegate isCurrentItem and view",
                        e.text
                    ),
                );
                return Some(unknown(e));
            }
            return Some(number(e, v as f64));
        }

        // Image.Null, Image.Ready, Image.Loading, Image.Error: numbers for an Image's
        // `status`, the same four Loader has. Image's other constants
        // (Image.PreserveAspectFit...) are read elsewhere.
        if (bt == "Image" || bt == "AnimatedImage") && !self.id_here(f, env, bt) && matches!(e.text.as_str(), "Null" | "Ready" | "Loading" | "Error") {
            let v = match e.text.as_str() {
                "Null" => 0.0,
                "Ready" => 1.0,
                "Loading" => 2.0,
                _ => 3.0,
            };
            return Some(number(e, v));
        }

        // Loader.Null, Loader.Ready, Loader.Loading, Loader.Error: numbers.
        if bt == "Loader" && !self.id_here(f, env, "Loader") {
            let v = match e.text.as_str() {
                "Null" => 0,
                "Ready" => 1,
                "Loading" => 2,
                "Error" => 3,
                _ => -1,
            };
            if v < 0 {
                self.d.error(e.loc, format!("Loader has Null, Ready, Loading and Error, not '{}'", e.text));
                return Some(unknown(e));
            }
            return Some(number(e, v as f64));
        }

        // Animation.Infinite: loops that never end, -2.
        if bt == "Animation" && e.text == "Infinite" && !self.id_here(f, env, "Animation") {
            return Some(number(e, -2.0));
        }

        // Locale.LongFormat, Locale.ShortFormat, Locale.NarrowFormat: numbers for what a
        // date or a name is written as, taken by Dil.formatDate and Date.*Name.
        if bt == "Locale" && !self.id_here(f, env, "Locale") && matches!(e.text.as_str(), "LongFormat" | "ShortFormat" | "NarrowFormat") {
            let v = match e.text.as_str() {
                "LongFormat" => 0.0,
                "ShortFormat" => 1.0,
                _ => 2.0,
            };
            return Some(number(e, v));
        }

        // Flow.LeftToRight, Grid.TopToBottom, GridLayout.TopToBottom: what a read `flow`
        // compares with, numbers.
        if matches!(bt, "Flow" | "Grid" | "GridLayout") && (e.text == "LeftToRight" || e.text == "TopToBottom") && self.find_id_here(f, env, bt).is_none() {
            return Some(number(e, if e.text == "TopToBottom" { 1.0 } else { 0.0 }));
        }

        // Drag.XAxis, Drag.YAxis, Drag.XAndYAxis: a MouseArea's drag.axis; and Drag.None,
        // Drag.Automatic, Drag.Internal: Drag.dragType.
        if bt == "Drag" && matches!(e.text.as_str(), "XAxis" | "YAxis" | "XAndYAxis" | "None" | "Automatic" | "Internal") && self.find_id_here(f, env, bt).is_none() {
            let v = match e.text.as_str() {
                "XAxis" => 1.0,
                "YAxis" => 2.0,
                "XAndYAxis" => 3.0,
                "Automatic" => 1.0,
                "Internal" => 2.0,
                _ => 0.0,
            };
            return Some(number(e, v));
        }

        // Dil.Key_Left, Dil.ControlModifier: numbers, which a Keys handler compares `key`
        // and `modifiers` with. The name becomes the number.
        if bt == "Dil" {
            return self.dil_constant(f, e, env);
        }
        None
    }

    /// `Dil.<name>` as a value: member()'s Dil part.
    fn dil_constant(&mut self, f: &File, e: &mut Expr, env: &Env) -> Option<Type> {
        let named = rdil_core::keys::NAMED;
        if let Some(k) = named.iter().find(|k| k.name == e.text) {
            return Some(number(e, k.code as f64));
        }
        // Window flags, which ApplicationWindow.flags takes.
        const FLAGS: &[(&str, i32)] = &[
            ("Widget", 0x0),
            ("Window", 0x1),
            ("Dialog", 0x3),
            ("Sheet", 0x5),
            ("Popup", 0x9),
            ("Tool", 0xB),
            ("SplashScreen", 0xF),
            ("FramelessWindowHint", 0x800),
            ("WindowTitleHint", 0x1000),
            ("WindowSystemMenuHint", 0x2000),
            ("WindowMinimizeButtonHint", 0x4000),
            ("WindowMaximizeButtonHint", 0x8000),
            ("WindowCloseButtonHint", 0x8000000),
            ("WindowStaysOnTopHint", 0x40000),
            ("MaximizeUsingFullscreenGeometryHint", 0x400000),
            ("WindowModal", 1),
            ("ApplicationModal", 2),
            ("NonModal", 0),
            ("Horizontal", 1),
            ("Vertical", 2),
            // The layout directions, what a read layoutDirection compares with
            ("LeftToRight", 0),
            ("RightToLeft", 1),
            ("LayoutDirectionAuto", 2),
            // The date formats, which Dil.formatDate and its kin take: numbered apart from
            // Locale.LongFormat & co., which are ints too (dil::DateFormat in dil_date.h).
            ("TextDate", 256),
            ("ISODate", 257),
            ("RFC2822Date", 264),
            ("ISODateWithMs", 265),
        ];
        if let Some(&(_, v)) = FLAGS.iter().find(|x| x.0 == e.text) {
            return Some(number(e, v as f64));
        }
        // Dil.LeftButton and its kin as values -- what a MouseArea handler's `button` (a
        // MouseEvent's) is compared with -- numbers.
        if matches!(e.text.as_str(), "NoButton" | "LeftButton" | "RightButton" | "MiddleButton" | "AllButtons") {
            let v = match e.text.as_str() {
                "LeftButton" => 1.0,
                "RightButton" => 2.0,
                "MiddleButton" => 4.0,
                "AllButtons" => 134217727.0,
                _ => 0.0,
            };
            return Some(number(e, v));
        }
        // Dil.Unchecked, Dil.PartiallyChecked, Dil.Checked: a CheckBox's checkState.
        if matches!(e.text.as_str(), "Unchecked" | "PartiallyChecked" | "Checked") {
            let v = match e.text.as_str() {
                "Unchecked" => 0.0,
                "PartiallyChecked" => 1.0,
                _ => 2.0,
            };
            return Some(number(e, v));
        }
        // Dil.ImhUrlCharactersOnly and the rest: the input method hints' numbers, so a
        // control can pass `inputMethodHints` through as an int to the TextInput it holds.
        if let Some(im) = kImhNames.iter().find(|im| im.name == e.text) {
            return Some(number(e, im.value as f64));
        }
        if e.text.starts_with("Imh") {
            let names: Vec<&str> = kImhNames.iter().map(|im| im.name).collect();
            self.d.error(
                e.loc,
                format!(
                    "'inputMethodHints' takes Imh flags, as in Dil.ImhDigitsOnly | Dil.ImhNoPredictiveText; there is no Dil.{}{}",
                    e.text,
                    did_you_mean(&e.text, &names)
                ),
            );
            return Some(unknown(e));
        }
        // Dil.AlignRight, Dil.ElideRight, Dil.PointingHandCursor, ... as values outside the
        // property that takes them by name -- a control's int passed on, a comparison,
        // `flags | Dil.AlignVCenter` -- are numbers. Where a string is
        // wanted they were read as the name already (text_enum_as_string).
        if let Some(q) = kDilNumbers.iter().find(|q| q.name == e.text) {
            return Some(number(e, q.value as f64));
        }
        // Anything else under Dil is not a value DIL knows (S4-7).
        if !self.is_local_or_param(env, "Dil") && self.find_id_here(f, env, "Dil").is_none() && self.find_global("Dil").is_none() {
            let mut names: Vec<&str> = named.iter().map(|k| k.name).collect();
            names.extend(kDilNumbers.iter().map(|q| q.name));
            names.extend([
                "Widget",
                "Window",
                "Dialog",
                "Popup",
                "Horizontal",
                "Vertical",
                "LeftToRight",
                "RightToLeft",
                "LeftButton",
                "RightButton",
                "MiddleButton",
                "Unchecked",
                "PartiallyChecked",
                "Checked",
            ]);
            self.d.error(e.loc, format!("Dil has no value '{}' here{}", e.text, did_you_mean(&e.text, &names)));
            return Some(unknown(e));
        }
        None
    }

    /// A member of a value: a struct's field, or a list's length.
    pub fn value_member(&mut self, f: &mut File, e: &mut Expr, env: &mut Env) -> Type {
        let mut sub = env.clone();
        sub.length = false;
        let bt = self.check(f, &mut e.a[0], &mut sub, Type::default());
        if bt.kind == TypeKind::Unknown {
            return unknown(e);
        }
        if bt.kind == TypeKind::Handle {
            return self.handle_read(f, e, env, &bt);
        }
        if bt.kind == TypeKind::Element {
            return self.through_read(f, e, env, &bt);
        }
        if bt.kind == TypeKind::Struct
            && let Some(st) = bt.st
        {
            let sd = super::declare::struct_decl(f, st);
            if let Some(fd) = find_field(sd, &e.text) {
                let index = sd.fields.iter().position(|x| std::ptr::eq(x, fd)).expect("a field of its struct");
                e.r#ref = Ref::Field;
                e.field = Some(FieldRef { st, index: index as u32 });
                e.ty = fd.ty.clone();
                return e.ty.clone();
            }
            // A match read as JavaScript's array: m.length is how many captures.
            if is_regex_match(f, &bt) && e.text == "length" {
                self.wrap_captures(f, e);
                e.r#ref = Ref::Length;
                e.ty = Type::of(TypeKind::Int);
                return e.ty.clone();
            }
            if is_regex_match(f, &bt) && e.text == "groups" {
                self.d.error(
                    e.loc,
                    "m.groups.<name> is read where the pattern is written out, so its names are known; here it is not (a property, or one made while running): read m.group(\"name\")",
                );
                return unknown(e);
            }
            self.d.error(e.loc, format!("'{}' has no field '{}'", bt.name, e.text));
            return unknown(e);
        }
        // `count` too, as a nested ListModel role is read in a .dil.
        if (bt.kind == TypeKind::List || bt.kind == TypeKind::Map) && (e.text == "length" || (bt.kind == TypeKind::List && e.text == "count")) {
            e.r#ref = Ref::Length;
            e.ty = Type::of(TypeKind::Int);
            return e.ty.clone();
        }
        if bt.kind == TypeKind::Tree {
            self.d.error(e.loc, "a tree<T> is read through the TreeView that shows it");
            return unknown(e);
        }
        if bt.kind == TypeKind::Table {
            self.d.error(e.loc, "a table<T> is read through the TableView that shows it: its rows and columns");
            return unknown(e);
        }
        if bt.kind == TypeKind::Model {
            if e.text == "count" {
                return self.model_count(f, e, env);
            }
            self.d.error(e.loc, format!("a model has count, and get(i) for a row; not '{}'", e.text));
            return unknown(e);
        }
        if bt.kind == TypeKind::String && e.text == "length" {
            // Code points, so a string's length is the number of characters a reader would
            // count.
            e.r#ref = Ref::Builtin;
            e.builtin = Builtin::Length;
            e.ty = Type::of(TypeKind::Int);
            return e.ty.clone();
        }
        // Slint's is-empty and character-count; the second counts grapheme clusters, what a
        // reader would call characters.
        if bt.kind == TypeKind::String && (e.text == "isEmpty" || e.text == "characterCount") {
            e.r#ref = Ref::Builtin;
            let empty = e.text == "isEmpty";
            e.builtin = if empty { Builtin::IsEmpty } else { Builtin::CharacterCount };
            e.ty = Type::of(if empty { TypeKind::Bool } else { TypeKind::Int });
            return e.ty.clone();
        }
        // A Locale's properties (Dil.locale("de").decimalPoint): a Locale is its name, a
        // string, to DIL.
        if bt.kind == TypeKind::String {
            const LOCALE: &[(&str, Builtin, bool)] = &[
                ("decimalPoint", Builtin::LocaleDecimalPoint, false),
                ("groupSeparator", Builtin::LocaleGroupSeparator, false),
                ("percent", Builtin::LocalePercent, false),
                ("zeroDigit", Builtin::LocaleZeroDigit, false),
                ("exponential", Builtin::LocaleExponential, false),
                ("amText", Builtin::LocaleAmText, false),
                ("pmText", Builtin::LocalePmText, false),
                ("firstDayOfWeek", Builtin::LocaleFirstDayOfWeek, true),
                ("textDirection", Builtin::LocaleTextDirection, true),
                ("name", Builtin::LocaleNameOf, false),
            ];
            if let Some(&(_, id, num)) = LOCALE.iter().find(|p| p.0 == e.text) {
                e.r#ref = Ref::Builtin;
                e.builtin = id;
                e.ty = Type::of(if num { TypeKind::Int } else { TypeKind::String });
                return e.ty.clone();
            }
        }
        // A native object's property, through a pointer to it: see
        // -
        if bt.kind == TypeKind::Native
            && let Some(nt) = bt.nt
            && let Some(n) = native_kind(&f.native_types[nt.idx()].name)
            && n.decl.object
        {
            for d in &n.chain {
                for (pi, p) in d.props.iter().enumerate() {
                    if p.name == e.text && pi < d.access.len() && !d.access[pi].getter.is_empty() {
                        e.r#ref = Ref::Through;
                        e.ref_what = b'N';
                        e.through_getter = d.access[pi].getter.clone();
                        e.ty = p.ty.clone();
                        if let Some(at) = env.slot {
                            let b = &e.a[0];
                            let key = match b.r#ref {
                                Ref::Prop => format!("p:{}", b.text),
                                Ref::ElemRef => format!("e:{}", b.text),
                                Ref::Global => format!("g:{}", b.text),
                                _ => String::new(),
                            };
                            if key.is_empty() {
                                self.d.error(e.loc, "a binding reads a native object's property through a property of the component that holds it; read this one in a handler");
                            } else {
                                let tr = ThroughRead { key, base: Some(Box::new(clone_expr(b))), what: b'N', window: false, getter: e.through_getter.clone(), ty: e.ty.clone() };
                                self.slot_mut(at).through_reads.push(tr);
                            }
                        }
                        return e.ty.clone();
                    }
                }
            }
        }
        if bt.kind == TypeKind::Color && e.text.len() == 1 && matches!(e.text.as_bytes()[0], b'r' | b'g' | b'b' | b'a') {
            // color.r .g .b .a, each 0..1.
            e.r#ref = Ref::Builtin;
            e.builtin = match e.text.as_bytes()[0] {
                b'r' => Builtin::ColorR,
                b'g' => Builtin::ColorG,
                b'b' => Builtin::ColorB,
                _ => Builtin::ColorA,
            };
            e.ty = Type::of(TypeKind::Real);
            return e.ty.clone();
        }
        let tail = match bt.kind {
            TypeKind::List => "; a list has length".to_string(),
            TypeKind::String => format!("; a string has length, isEmpty and characterCount{}", did_you_mean(&e.text, &["length", "isEmpty", "characterCount"])),
            _ => String::new(),
        };
        self.d.error(e.loc, format!("a {} has no member '{}'{tail}", type_name(&bt), e.text));
        unknown(e)
    }

    pub fn math_constant(&mut self, e: &mut Expr) -> Type {
        if e.text == "PI" {
            e.r#ref = Ref::Builtin;
            e.builtin = Builtin::PI;
            e.ty = Type::of(TypeKind::Real);
            return e.ty.clone();
        }
        // JavaScript's other Math constants, each the number it is.
        const CONSTS: &[(&str, f64)] = &[
            ("E", std::f64::consts::E),
            ("LN2", std::f64::consts::LN_2),
            ("LN10", std::f64::consts::LN_10),
            ("LOG2E", std::f64::consts::LOG2_E),
            ("LOG10E", std::f64::consts::LOG10_E),
            ("SQRT2", std::f64::consts::SQRT_2),
            ("SQRT1_2", std::f64::consts::FRAC_1_SQRT_2),
        ];
        if let Some(&(_, v)) = CONSTS.iter().find(|k| k.0 == e.text) {
            e.kind = ExprKind::Number;
            e.num = v;
            e.is_int = false;
            e.unit = Unit::None;
            e.a.clear();
            e.ty = Type::of(TypeKind::Real);
            return e.ty.clone();
        }
        self.d.error(e.loc, format!("'Math.{}' is not a value; DIL has Math.PI, Math.E, Math.LN2, Math.LN10, Math.LOG2E, Math.LOG10E, Math.SQRT2 and Math.SQRT1_2", e.text));
        unknown(e)
    }

    /// Theme.accent. A component that reads one gets a slot for it, dirtied in sync() when
    /// the global's version says it changed since the last frame.
    pub fn global_prop(&mut self, f: &File, e: &mut Expr, g: GlobalId, env: &Env) -> Type {
        let gd = &f.globals[g.idx()];
        if let Some(i) = gd.props.iter().position(|p| p.name == e.text) {
            let ty = gd.props[i].ty.clone();
            // No component in scope means this is a global's own binding, which records
            // what it reads.
            if env.comp.is_none() {
                if env.global_reads.is_none() {
                    self.d.error(e.loc, format!("'{}.{}' cannot be read here", gd.name, gd.props[i].name));
                    return unknown(e);
                }
                self.note_global_read(env, g, i as i32);
                e.r#ref = Ref::Global;
                e.global = Some(g);
                e.prop_index = i as i32;
                e.ty = ty;
                return e.ty.clone();
            }
            e.r#ref = Ref::Global;
            e.global = Some(g);
            e.prop_index = i as i32;
            if let Some(at) = env.slot
                && env.info
            {
                let s = self.global_slot(g, i as i32);
                self.slot_mut(at).deps.push(s);
            }
            e.ty = ty;
            return e.ty.clone();
        }
        self.d.error(e.loc, format!("global '{}' has no property '{}'{}", gd.name, e.text, did_you_mean(&e.text, &global_prop_candidates(gd))));
        unknown(e)
    }

    /// The slot standing for one global property inside this component, created the first
    /// time something reads it.
    pub fn global_slot(&mut self, g: GlobalId, prop: i32) -> i32 {
        let info = self.current_info.as_mut().expect("no component is being checked");
        let key = (MemberKey::Global(g.0), prop);
        if let Some(&s) = info.global_slots.get(&key) {
            return s;
        }
        let index = info.slots.len() as i32;
        info.global_slots.insert(key, index);
        info.slots.push(Slot { index, is_global: true, global: Some(g), global_prop: prop, ..Slot::default() });
        index
    }

    /// The slot standing for one call to a keyed native global function (F4,
    /// An app's port), with this particular key expression, inside this component --
    /// created the first time this exact call is checked. Every call with no key of its own
    /// shares one slot: they all read the same every-key counter.
    pub fn keyed_slot(&mut self, g: GlobalId, func: FuncRef, key_expr: Option<&Expr>) -> i32 {
        let info = self.current_info.as_mut().expect("no component is being checked");
        if key_expr.is_none() {
            let key = (MemberKey::Global(g.0), MemberKey::Member(func));
            if let Some(&s) = info.keyed_slots.get(&key) {
                return s;
            }
            info.keyed_slots.insert(key, info.slots.len() as i32);
        }
        let index = info.slots.len() as i32;
        info.slots.push(Slot {
            index,
            is_keyed: true,
            keyed_global: Some(g),
            keyed_func: Some(func),
            // checked already: kept with what sema resolved, unlike clone_expr()'s copy
            keyed_key_expr: key_expr.map(|x| Box::new(x.clone())),
            ..Slot::default()
        });
        index
    }

    /// The slot standing for the active language inside this component, created the first
    /// time a dTr()/dTranslate() is checked here. One per component.
    pub fn language_slot(&mut self) -> i32 {
        let info = self.current_info.as_mut().expect("no component is being checked");
        if info.language_slot >= 0 {
            return info.language_slot;
        }
        let index = info.slots.len() as i32;
        info.language_slot = index;
        // translated text measures differently; RTL mirrors the layout
        info.slots.push(Slot { index, is_language: true, geometry: true, ..Slot::default() });
        index
    }

    /// One platform fact, read. Recorded exactly like a global property: the expression
    /// carries the table row, and the binding that read it gets a slot compared against
    /// that fact's version counter in sync().
    pub fn platform_read(&mut self, f: &File, e: &mut Expr, p: &'static PlatformProp, env: &Env) -> Type {
        let row = kPlatform.iter().position(|x| std::ptr::eq(x, p)).expect("a row of kPlatform") as i32;
        if env.comp.is_none() {
            // A global's own binding: recorded as one of its inputs, which the generated
            // refresh compares against the fact's version counter. Anywhere else outside a
            // component there is nothing to dirty.
            let Some(pr) = env.platform_reads else {
                self.d.error(e.loc, format!("'{}.{}' cannot be read here; read it in a component or a global", p.ns, p.name));
                return unknown(e);
            };
            note_platform_read(&mut self.scratch.int_lists[pr], row);
            e.r#ref = Ref::Platform;
            e.prop_index = row;
            e.ty = platform_type(p);
            return e.ty.clone();
        }
        e.r#ref = Ref::Platform;
        e.prop_index = row;
        // The item reading it, for a fact of the screen its window is on:
        // the nearest enclosing element that IS an item, else the component's root. A
        // gradient stop or an animation has no dil::Item behind it (dilc review
        // 2026-10-18).
        let mut at = env.elem;
        while let Some(x) = at
            && !item_backed(f.elem(x))
        {
            at = f.elem(x).parent;
        }
        e.ref_elem = at.or_else(|| env.comp.and_then(|c| f.components[c.idx()].root));
        e.ref_what = b'c';
        if let Some(s) = env.slot
            && env.info
        {
            let ps = self.platform_slot(row);
            self.slot_mut(s).deps.push(ps);
        }
        e.ty = platform_type(p);
        e.ty.clone()
    }

    /// What reads the active language: a component's binding depends on its language slot;
    /// a global's initialiser is worked out again when the language changes, as on a
    /// platform fact (dilc review 2026-10-29 #8).
    pub fn reads_language(&mut self, env: &Env) {
        if let Some(at) = env.slot
            && env.info
        {
            let s = self.language_slot();
            self.slot_mut(at).deps.push(s);
        } else if env.comp.is_none()
            && let Some(pr) = env.platform_reads
        {
            note_platform_read(&mut self.scratch.int_lists[pr], LANGUAGE_INPUT);
        }
    }

    /// The slot standing for one platform fact inside this component, created the first
    /// time something reads it -- one per fact rather than one per namespace so a screen
    /// reading only Screen.darkMode is not relaid out when the clipboard changes.
    pub fn platform_slot(&mut self, prop: i32) -> i32 {
        let info = self.current_info.as_mut().expect("no component is being checked");
        if let Some(&s) = info.platform_slots.get(&prop) {
            return s;
        }
        let index = info.slots.len() as i32;
        info.platform_slots.insert(prop, index);
        info.slots.push(Slot { index, is_platform: true, platform_prop: prop, geometry: kPlatform[prop as usize].geometry, ..Slot::default() });
        index
    }

    pub fn enum_value(&mut self, f: &File, e: &mut Expr, d: EnumId) -> Type {
        let ed = &f.enums[d.idx()];
        if ed.items.iter().any(|it| it.name == e.text) {
            e.r#ref = Ref::EnumValue;
            e.ty = enum_type(f, d);
            return e.ty.clone();
        }
        let names: Vec<&str> = ed.items.iter().map(|it| it.name.as_str()).collect();
        self.d.error(e.loc, format!("enum '{}' has no value '{}'{}", ed.name, e.text, did_you_mean(&e.text, &names)));
        unknown(e)
    }
}
