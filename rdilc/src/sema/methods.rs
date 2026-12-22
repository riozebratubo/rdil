//! An element's methods (dil_sema.cpp 32872..33488): drag_method(), focus_method(),
//! map_global_method(), element_method(), canvas_method(), table_method(), view_method(),
//! document_method(); with find_func() (28470).

use super::declare::handle_type;
use super::element_tables::native_kind;
use super::elements::*;
use super::env::Env;
use super::read_element::{copy_handle_type, in_binding, sees_block_element};
use super::run::Sema;
use super::watches::can_take_focus;
use crate::ast::*;

pub fn find_func(c: &Component, n: &str) -> Option<usize> {
    c.funcs.iter().position(|x| x.name == n)
}

/// A parameter of a builtin's signature.
pub fn param(name: &str, ty: Type) -> Param {
    Param { name: name.into(), ty, ..Param::default() }
}

fn k(kind: TypeKind) -> Type {
    Type::of(kind)
}

fn unknown(e: &mut Expr) -> Type {
    e.ty = Type::default();
    e.ty.clone()
}

fn set(e: &mut Expr, t: Type) -> Type {
    e.ty = t;
    e.ty.clone()
}

/// The last block a view shows its rows with (`in_view`), as dilc's loops leave it.
fn view_block(f: &File, on: ElemId) -> Option<ElemId> {
    f.elem(on).children.iter().rev().copied().find(|&ch| f.elem(ch).in_view)
}

impl Sema<'_> {
    pub fn drag_method(&mut self, f: &mut File, e: &mut Expr, on: ElemId, env: &mut Env) -> Type {
        if e.text != "drop" && e.text != "cancel" {
            self.d.error(e.loc, format!("'Drag.{}' is not something DIL does; it has Drag.drop() and Drag.cancel()", e.text));
            self.check_args(f, e, env, None);
            return unknown(e);
        }
        f.elem_mut(on).has_drag = true;
        e.callee = Callee::ElementMethod;
        e.ref_elem = Some(on);
        e.ref_what = b'D'; // a Drag method, not a Timer's
        self.check_args(f, e, env, None);
        if !e.a.is_empty() {
            self.d.error(e.loc, format!("'Drag.{}' takes no arguments", e.text));
        }
        if env.fn_ >= 0 {
            let w = format!("calls '{}.Drag.{}()'", element_name(f.elem(on)), e.text);
            self.wrote(env, &w);
        } else if env.slot.is_some() {
            self.d.error(e.loc, "a binding cannot drop what is being dragged; do it from a handler");
        }
        set(e, k(TypeKind::Void))
    }

    /// `field.forceActiveFocus()`, or `forceActiveFocus()` alone in a handler on the
    /// element. Handler-only, like a Timer's methods: it changes what the frame does.
    pub fn focus_method(&mut self, f: &mut File, e: &mut Expr, on: ElemId, env: &mut Env) -> Type {
        if !can_take_focus(f, f.elem(on)) {
            self.d.error(e.loc, format!("'{}' is a {}, which cannot take focus", element_name(f.elem(on)), written_kind(f.elem(on))));
            self.check_args(f, e, env, None);
            return unknown(e);
        }
        e.callee = Callee::ElementMethod;
        e.ref_elem = Some(on);
        e.ref_what = b'F';
        self.check_args(f, e, env, None);
        if !e.a.is_empty() {
            self.d.error(e.loc, "'forceActiveFocus' takes no arguments");
        }
        if env.fn_ >= 0 {
            let w = format!("calls '{}.forceActiveFocus()'", element_name(f.elem(on)));
            self.wrote(env, &w);
        } else if env.slot.is_some() {
            self.d.error(e.loc, "a binding cannot move focus; do it from a handler");
        }
        set(e, k(TypeKind::Void))
    }

    /// `item.mapToGlobal(x, y)` and `mapFromGlobal(x, y)`: a point in the item's own
    /// dp to the screen's, and back. Where the item is now, so only a handler may ask.
    pub fn map_global_method(&mut self, f: &mut File, e: &mut Expr, on: ElemId, env: &mut Env) -> Type {
        // An item has a place; a pointer handler, a Timer or a Shortcut has none (review
        // 2026-11-13b).
        if !can_take_focus(f, f.elem(on)) {
            self.d.error(
                e.loc,
                format!("'{}' is a {}, which has no place on the screen; ask the item it is written in", element_name(f.elem(on)), written_kind(f.elem(on))),
            );
            self.check_args(f, e, env, None);
            return unknown(e);
        }
        e.callee = Callee::ElementMethod;
        e.ref_elem = Some(on);
        e.ref_what = if e.text == "mapToGlobal" { b'>' } else { b'<' }; // 'G' and 'g' are a group's
        let ps = vec![param("x", k(TypeKind::Real)), param("y", k(TypeKind::Real))];
        self.check_args(f, e, env, Some(&ps));
        let name = element_name(f.elem(on));
        if in_binding(env) {
            self.d.error(e.loc, format!("a binding cannot ask where '{name}' is on the screen, since nothing would tell it the item moved; ask from a handler"));
        } else {
            // Handler-only, as a write is, and it reads the frame's context.
            self.wrote(env, &format!("asks where '{name}' is"));
        }
        let t = self.struct_named(f, "point");
        set(e, t)
    }

    pub fn element_method(&mut self, f: &mut File, e: &mut Expr, on: ElemId, env: &mut Env) -> Type {
        if !sees_block_element(f, env, on) {
            self.d.error(
                e.loc,
                format!("'{}' is inside a repeated block, and there is one of it per copy; its methods can only be called from inside that block", element_name(f.elem(on))),
            );
            self.check_args(f, e, env, None);
            return unknown(e);
        }
        let kind = f.elem(on).kind.clone();
        if kind == "ListModel" {
            return self.list_model_method(f, e, on, env);
        }
        if kind == "DelegateModel" {
            // A tree's: the path of row i of what it shows, and of what it shows the
            // children of -- what rootIndex takes.
            if e.text == "modelIndex" || e.text == "parentModelIndex" {
                self.resolve_dm(f, on, env);
                e.callee = Callee::ElementMethod;
                e.ref_elem = Some(on);
                e.ref_what = b'M';
                let ps = if e.text == "modelIndex" { vec![param("index", k(TypeKind::Int))] } else { Vec::new() };
                self.check_args(f, e, env, Some(&ps));
                if !f.elem(on).dm_tree {
                    self.d.error(e.loc, format!("'{}' is a tree's; '{}' is not over a tree<T>", e.text, f.elem(on).id));
                }
                let rs = f.elem(on).dm_root_slot;
                if let Some(at) = env.slot
                    && rs >= 0
                {
                    self.slot_mut(at).deps.push(rs);
                }
                // A path is where a row IS: rows moving changes it, not only rootIndex, so
                // the binding follows the model and groups too, as get(i) does (dilc review
                // 2026-10-18).
                self.group_deps(f, on, env);
                return set(e, Type::list_of(k(TypeKind::Int)));
            }
            self.d.error(
                e.loc,
                format!("a DelegateModel's rows are read through its groups, as in {}.items.get(i); it has modelIndex(i) and parentModelIndex() over a tree", f.elem(on).id),
            );
            self.check_args(f, e, env, None);
            return unknown(e);
        }
        if kind == "SortFilterModel" {
            if let Some(mut o) = e.object.take() {
                self.sort_filter_value(f, &mut o, on, env);
                e.object = Some(o);
            }
            if e.text == "get" {
                let row = f.elem(on).sf_row.clone();
                if row.kind == TypeKind::Unknown {
                    self.check_args(f, e, env, None);
                    return unknown(e);
                }
                return self.model_get(f, e, env, &row);
            }
            if e.text == "mapToSource" || e.text == "mapFromSource" {
                e.callee = Callee::ElementMethod;
                e.ref_elem = Some(on);
                e.ref_what = b'S';
                let ps = vec![param("index", k(TypeKind::Int))];
                self.check_args(f, e, env, Some(&ps));
                let rs = f.elem(on).list_rev_slot;
                if let Some(at) = env.slot
                    && rs >= 0
                {
                    self.slot_mut(at).deps.push(rs);
                }
                return set(e, k(TypeKind::Int));
            }
            self.d.error(e.loc, format!("a SortFilterModel has get(i), mapToSource(i) and mapFromSource(i); not '{}'", e.text));
            self.check_args(f, e, env, None);
            return unknown(e);
        }
        let pushed = self.stack_push_created(f, e, env, on);
        if pushed != 0 {
            return if pushed == 1 { e.ty.clone() } else { unknown(e) };
        }
        let o = f.elem(on);
        let inst = o.instance_of;
        if o.attached_as == "animation" {
            return self.animation_method(f, e, on, env);
        }
        if e.text == "forceActiveFocus" {
            return self.focus_method(f, e, on, env);
        }
        if (e.text == "mapToGlobal" || e.text == "mapFromGlobal") && o.attached_as.is_empty() && !o.pseudo && !inst.is_some_and(|c| find_func(&f.components[c.idx()], &e.text).is_some()) {
            return self.map_global_method(f, e, on, env);
        }
        if inst.is_none() {
            if kind == "TextInput" || kind == "TextEdit" {
                return self.text_input_method(f, e, on, env);
            }
            if kind == "Text" && e.text == "linkAt" {
                return self.text_link_at_method(f, e, on, env);
            }
            if kind == "Canvas" {
                return self.canvas_method(f, e, on, env);
            }
            if table_kind(&kind) {
                return self.table_method(f, e, on, env);
            }
            if delegate_view_kind(&kind) {
                return self.view_method(f, e, on, env);
            }
            if kind == "DocumentPage" {
                return self.document_method(f, e, on, env);
            }
            if native_kind(&kind).is_some() {
                return self.native_method(f, e, on, env);
            }
        }

        // A function the instance's component declares.
        if let Some(ic) = inst
            && let Some(fi) = find_func(&f.components[ic.idx()], &e.text)
        {
            let cname = f.components[ic.idx()].name.clone();
            if in_binding(env) {
                self.d.error(e.loc, format!("a binding cannot call '{}.{}', a function of {cname}; call it from a handler", e.qual, e.text));
                self.check_args(f, e, env, None);
                return unknown(e);
            }
            if !sees_block_element(f, env, on) {
                self.d.error(e.loc, format!("'{}' is inside a repeated block, and there is one of it per copy; call it from inside that block", e.qual));
                self.check_args(f, e, env, None);
                return unknown(e);
            }
            let fr = super::members::comp_func(ic, fi);
            e.callee = Callee::InstanceMethod;
            e.ref_elem = Some(on);
            e.func = Some(fr);
            let ps = f.components[ic.idx()].funcs[fi].params.clone();
            self.check_args(f, e, env, Some(&ps));
            let fd = &f.components[ic.idx()].funcs[fi];
            let (w, ret) = (format!("calls '{}.{}'", e.qual, fd.name), fd.ret.clone());
            self.wrote(env, &w);
            return set(e, ret);
        }

        let timer = inst.is_none() && kind == "Timer";
        let known = matches!(e.text.as_str(), "start" | "stop" | "restart");

        // A Request's two, which are the same shape: they change what is happening, so a
        // binding cannot call them.
        let request = inst.is_none() && kind == "Request";
        let req_call = e.text == "send" || e.text == "cancel";

        // A Canvas's requestPaint() (F2): asks for a repaint, so app code
        // changing something outside any binding it reads still gets drawn.
        let canvas = inst.is_none() && kind == "Canvas";
        let canvas_call = e.text == "requestPaint";

        // A Query's: run() and cancel(), which change what is happening too.
        let query = inst.is_none() && kind == "Query";
        let qry_call = e.text == "run" || e.text == "cancel";

        if (!timer || !known) && (!request || !req_call) && (!canvas || !canvas_call) && (!query || !qry_call) {
            let m = if timer {
                format!("a Timer has no method '{}'; it has start, stop and restart", e.text)
            } else if request {
                format!("a Request has no method '{}'; it has send and cancel", e.text)
            } else if query {
                format!("a Query has no method '{}'; it has run and cancel", e.text)
            } else if canvas {
                format!("a Canvas has no method '{}'; it has requestPaint", e.text)
            } else if let Some(ic) = inst.filter(|c| !f.components[c.idx()].funcs.is_empty()) {
                format!("'{}.{}' cannot be called: {} has no function '{}'", e.qual, e.text, f.components[ic.idx()].name, e.text)
            } else {
                let what = match inst {
                    Some(ic) => format!("an instance of {}", f.components[ic.idx()].name),
                    None => format!("a {kind}"),
                };
                format!("'{0}.{1}' cannot be called: '{0}' is {what}, which has no methods", e.qual, e.text)
            };
            self.d.error(e.loc, m);
            self.check_args(f, e, env, None);
            return unknown(e);
        }

        if (request && e.text == "send" && !self.sendable(f, on)) || (query && e.text == "run" && f.elem(on).qry.is_none()) {
            self.check_args(f, e, env, None);
            return set(e, k(TypeKind::Void));
        }

        e.callee = Callee::ElementMethod;
        e.ref_elem = Some(on);
        self.check_args(f, e, env, None);
        if !e.a.is_empty() {
            self.d.error(e.loc, format!("'{}' takes no arguments", e.text));
        }

        if env.fn_ >= 0 {
            let w = format!("calls '{}.{}()'", element_name(f.elem(on)), e.text);
            self.wrote(env, &w);
        } else if env.slot.is_some() {
            let m = if request {
                "a binding cannot send or cancel a request; do it from a handler"
            } else if query {
                "a binding cannot run or cancel a query; do it from a handler"
            } else if canvas {
                "a binding cannot request a repaint; do it from a handler"
            } else {
                "a binding cannot start or stop a timer; do it from a handler"
            };
            self.d.error(e.loc, m);
        }
        set(e, k(TypeKind::Void))
    }

    /// A Canvas's. requestAnimationFrame takes the name of a function of this
    /// component, of no parameters or one real -- the time in ms -- as Dil.callLater takes
    /// one.
    pub fn canvas_method(&mut self, f: &mut File, e: &mut Expr, on: ElemId, env: &mut Env) -> Type {
        e.callee = Callee::ElementMethod;
        e.ref_elem = Some(on);
        e.ref_what = b'C';
        let m = e.text.clone();
        let mut params = Vec::new();
        let mut ret = k(TypeKind::Void);
        let mut reads = false; // fine from a binding
        if m == "requestAnimationFrame" {
            let mut fi = None;
            if e.a.len() == 1
                && e.a[0].kind == ExprKind::Ident
                && let Some(c) = env.comp
            {
                fi = f.components[c.idx()].funcs.iter().rposition(|x| x.name == e.a[0].text).map(|i| (c, i));
            }
            let ok = fi.is_some_and(|(c, i)| {
                let ps = &f.components[c.idx()].funcs[i].params;
                ps.len() <= 1 && (ps.len() != 1 || ps[0].ty.kind == TypeKind::Real || ps[0].ty.kind == TypeKind::Int)
            });
            if !ok {
                self.d.error(
                    e.loc,
                    "'requestAnimationFrame' takes the name of a function of this component that takes nothing, or the time in ms, as in requestAnimationFrame(step)",
                );
                return set(e, k(TypeKind::Int));
            }
            let (c, i) = fi.expect("checked");
            e.a[0].r#ref = Ref::None;
            e.a[0].ty = k(TypeKind::Void);
            e.func = Some(super::members::comp_func(c, i));
            if env.fn_ >= 0 {
                let w = format!("schedules '{}' with requestAnimationFrame", f.components[c.idx()].funcs[i].name);
                self.wrote(env, &w);
            } else if env.slot.is_some() {
                self.d.error(e.loc, "a binding cannot schedule work; call it from a handler");
            }
            return set(e, k(TypeKind::Int));
        }
        match m.as_str() {
            "getContext" => {
                params.push(param("contextId", k(TypeKind::String)));
                ret = self.struct_named(f, "canvasctx");
            }
            "requestPaint" => {}
            "markDirty" => params.push(param("area", self.struct_named(f, "rect"))),
            "loadImage" | "unloadImage" => params.push(param("url", k(TypeKind::String))),
            "isImageLoaded" | "isImageLoading" | "isImageError" => {
                params.push(param("url", k(TypeKind::String)));
                ret = k(TypeKind::Bool);
                reads = true;
            }
            "cancelRequestAnimationFrame" => params.push(param("handle", k(TypeKind::Int))),
            "toDataURL" => {
                if !e.a.is_empty() {
                    params.push(param("mimeType", k(TypeKind::String)));
                }
                ret = k(TypeKind::String);
            }
            "save" => {
                params.push(param("filename", k(TypeKind::String)));
                ret = k(TypeKind::Bool);
            }
            _ => {
                self.d.error(
                    e.loc,
                    format!(
                        "a Canvas has no method '{m}'; it has getContext, requestPaint, markDirty, loadImage, unloadImage, isImageLoaded, isImageLoading, isImageError, requestAnimationFrame, cancelRequestAnimationFrame, toDataURL and save"
                    ),
                );
                self.check_args(f, e, env, None);
                return unknown(e);
            }
        }
        self.check_args(f, e, env, Some(&params));
        if !reads {
            let name = element_name(f.elem(on));
            if env.fn_ >= 0 {
                self.wrote(env, &format!("calls '{name}.{m}()'"));
            } else if env.slot.is_some() {
                self.d.error(e.loc, format!("a binding cannot call '{name}.{m}()'; call it from a handler"));
            }
        }
        set(e, ret)
    }

    /// A TableView's methods, in dp as bindings write sizes.
    pub fn table_method(&mut self, f: &mut File, e: &mut Expr, on: ElemId, env: &mut Env) -> Type {
        e.callee = Callee::ElementMethod;
        e.ref_elem = Some(on);
        e.ref_what = b'T';
        let mut params = Vec::new();
        let mut ret = k(TypeKind::Void);
        let p = |n: &str, t: TypeKind| param(n, k(t));
        let m = e.text.clone();
        let tree = f.elem(on).kind == "TreeView";
        use TypeKind::*;
        match m.as_str() {
            "positionViewAtCell" => params.extend([p("column", Int), p("row", Int), p("mode", Int)]),
            "positionViewAtRow" | "positionViewAtColumn" => {
                params.extend([p(if m == "positionViewAtRow" { "row" } else { "column" }, Int), p("mode", Int)]);
            }
            "forceLayout" | "clearColumnWidths" | "clearRowHeights" | "clearSelection" | "selectAll" | "closeEditor" | "commit" => {}
            "setCurrentCell" | "select" | "toggleSelected" | "extendSelection" | "edit" | "isSelected" => {
                params.extend([p("row", Int), p("column", Int)]);
                if m == "isSelected" {
                    ret = k(Bool);
                }
            }
            "isRowSelected" | "isColumnSelected" => {
                params.push(p(if m == "isRowSelected" { "row" } else { "column" }, Int));
                ret = k(Bool);
            }
            "selectRange" => params.extend([p("row0", Int), p("column0", Int), p("row1", Int), p("column1", Int)]),
            "columnWidth" | "explicitColumnWidth" | "implicitColumnWidth" => {
                params.push(p("column", Int));
                ret = k(Real);
            }
            "rowHeight" | "explicitRowHeight" | "implicitRowHeight" => {
                params.push(p("row", Int));
                ret = k(Real);
            }
            "setColumnWidth" => params.extend([p("column", Int), p("width", Real)]),
            "setRowHeight" => params.extend([p("row", Int), p("height", Real)]),
            "isColumnLoaded" | "isRowLoaded" => {
                params.push(p(if m == "isRowLoaded" { "row" } else { "column" }, Int));
                ret = k(Bool);
            }
            "cellAtPosition" => {
                params.extend([p("x", Real), p("y", Real)]);
                ret = self.struct_named(f, "point");
            }
            "expand" | "collapse" | "toggleExpanded" | "isExpanded" | "depth" | "hasChildren" if tree => {
                params.push(p("row", Int));
                ret = match m.as_str() {
                    "depth" => k(Int),
                    "isExpanded" | "hasChildren" => k(Bool),
                    _ => k(Void),
                };
            }
            "expandRecursively" | "collapseRecursively" if tree => {
                // Defaults: every row, every level.
                let want = if m == "expandRecursively" { 2 } else { 1 };
                while e.a.len() < want {
                    let mut d = Expr::new(ExprKind::Number, e.loc);
                    d.num = -1.0;
                    d.is_int = true;
                    e.a.push(d);
                }
                params.push(p("row", Int));
                if want == 2 {
                    params.push(p("depth", Int));
                }
            }
            "expandToPath" if tree => {
                // A node, named by the child indexes that lead to it from the top.
                params.push(param("path", Type::list_of(k(Int))));
            }
            "itemAtCell" => {
                params.extend([p("column", Int), p("row", Int)]);
                ret = view_block(f, on).map_or_else(|| handle_type("Item", None), |b| copy_handle_type(f, b));
            }
            _ => {
                let tail = if tree {
                    "; and expand, collapse, toggleExpanded, isExpanded, depth, hasChildren, expandRecursively, collapseRecursively and expandToPath"
                } else {
                    ""
                };
                self.d.error(
                    e.loc,
                    format!(
                        "a {} has no method '{m}'; it has positionViewAtCell, positionViewAtRow, positionViewAtColumn, forceLayout, columnWidth, rowHeight, setColumnWidth, setRowHeight, clearColumnWidths, clearRowHeights, explicitColumnWidth, explicitRowHeight, implicitColumnWidth, implicitRowHeight, isColumnLoaded, isRowLoaded, cellAtPosition, itemAtCell, setCurrentCell, select, toggleSelected, extendSelection, selectRange, selectAll, clearSelection, isSelected, isRowSelected, isColumnSelected, edit, commit and closeEditor{tail}",
                        f.elem(on).kind
                    ),
                );
                self.check_args(f, e, env, None);
                return unknown(e);
            }
        }
        self.check_args(f, e, env, Some(&params));
        if in_binding(env) {
            self.d.error(e.loc, format!("a binding cannot call '{m}': what it reports depends on the layout; call it from a handler"));
        } else {
            let w = format!("calls '{}.{m}()'", element_name(f.elem(on)));
            self.wrote(env, &w);
        }
        set(e, ret)
    }

    /// A ListView's: positionViewAtIndex(i, mode), positionViewAtBeginning(),
    /// positionViewAtEnd(), indexAt(x, y) and itemAtIndex(i). From handlers: what they
    /// report depends on where the content is, which no binding follows.
    pub fn view_method(&mut self, f: &mut File, e: &mut Expr, on: ElemId, env: &mut Env) -> Type {
        let path = f.elem(on).kind == "PathView";
        if path && (e.text == "positionViewAtBeginning" || e.text == "positionViewAtEnd") {
            self.d.error(
                e.loc,
                format!("a PathView has no method '{}'; it has positionViewAtIndex, indexAt, itemAtIndex, incrementCurrentIndex and decrementCurrentIndex", e.text),
            );
            self.check_args(f, e, env, None);
            return unknown(e);
        }
        e.callee = Callee::ElementMethod;
        e.ref_elem = Some(on);
        e.ref_what = b'V';
        let mut params = Vec::new();
        let mut ret = k(TypeKind::Void);
        let p = |n: &str, t: TypeKind| param(n, k(t));
        match e.text.as_str() {
            "positionViewAtIndex" => params.extend([p("index", TypeKind::Int), p("mode", TypeKind::Int)]),
            // forceLayout(): "Lay out now"; DIL's next layout is this frame's, which it
            // asks for (dil::request_layout()).
            "positionViewAtBeginning" | "positionViewAtEnd" | "incrementCurrentIndex" | "decrementCurrentIndex" | "forceLayout" => {}
            "indexAt" => {
                params.extend([p("x", TypeKind::Real), p("y", TypeKind::Real)]);
                ret = k(TypeKind::Int);
            }
            "itemAtIndex" => {
                params.push(p("index", TypeKind::Int));
                ret = view_block(f, on).map_or_else(|| handle_type("Item", None), |b| copy_handle_type(f, b));
            }
            _ => {
                let m = if path {
                    format!("a PathView has no method '{}'; it has positionViewAtIndex, indexAt, itemAtIndex, incrementCurrentIndex and decrementCurrentIndex", e.text)
                } else {
                    format!(
                        "a {} has no method '{}'; it has positionViewAtIndex, positionViewAtBeginning, positionViewAtEnd, indexAt, itemAtIndex, incrementCurrentIndex and decrementCurrentIndex",
                        f.elem(on).kind,
                        e.text
                    )
                };
                self.d.error(e.loc, m);
                self.check_args(f, e, env, None);
                return unknown(e);
            }
        }
        self.check_args(f, e, env, Some(&params));
        if in_binding(env) {
            self.d.error(e.loc, format!("a binding cannot call '{}': what it reports depends on where the content is; call it from a handler", e.text));
        } else {
            let w = format!("calls '{}.{}()'", element_name(f.elem(on)), e.text);
            self.wrote(env, &w);
        }
        set(e, ret)
    }

    /// A DocumentPage's: linkAt(x, y), imageAt(x, y), anchorAt(name) -- all three read the
    /// current layout, which a handler follows (a tap), not a binding.
    pub fn document_method(&mut self, f: &mut File, e: &mut Expr, on: ElemId, env: &mut Env) -> Type {
        e.callee = Callee::ElementMethod;
        e.ref_elem = Some(on);
        e.ref_what = b'P';
        let m = e.text.clone();
        let (params, ret) = match m.as_str() {
            "linkAt" | "imageAt" => (vec![param("x", k(TypeKind::Real)), param("y", k(TypeKind::Real))], k(TypeKind::String)),
            "anchorAt" => (vec![param("name", k(TypeKind::String))], k(TypeKind::Int)),
            _ => {
                self.d.error(e.loc, format!("a DocumentPage has no method '{m}'; it has linkAt, imageAt and anchorAt"));
                self.check_args(f, e, env, None);
                return unknown(e);
            }
        };
        self.check_args(f, e, env, Some(&params));
        if in_binding(env) {
            self.d.error(e.loc, format!("a binding cannot call '{m}': what it reports depends on the layout; call it from a handler"));
        } else {
            let w = format!("calls '{}.{m}()'", element_name(f.elem(on)));
            self.wrote(env, &w);
        }
        set(e, ret)
    }
}
