//! Statements, second half (dil_sema.cpp 27648..28470): writable(), unwritable(),
//! row_place(), listmodel_row_write(), assign(), enum_number(), block_prop_write(); with
//! block_label() (40404).

use super::blocks::clone_expr;
use super::declare::enum_type;
use super::did_you_mean::did_you_mean;
use super::element_tables::find_spec;
use super::elements::*;
use super::env::Env;
use super::functions::Written;
use super::lookup::find_id;
use super::lower_popups::popup_call;
use super::members::{block_prop, comp_prop, prop_decl};
use super::read_element::{anchor_edge_index, block_prop_owner, sees_block_element};
use super::run::Sema;
use super::statements::{describe_path, path_root};
use super::tail::{enum_family, enum_word_of_number, spec_type, unreadable_sink};
use super::views::{delegate_view, row_block};
use super::{PropSpec, Sink};
use crate::ast::*;
use crate::diag::Loc;

/// What a repeated block is called in a message.
pub fn block_label(f: &File, rep: ElemId) -> String {
    let r = f.elem(rep);
    if !r.id.is_empty() {
        return r.id.clone();
    }
    if r.in_view {
        return format!("a {}'s delegate", r.parent.map_or("ListView", |p| f.elem(p).kind.as_str()));
    }
    if r.repeat_element && r.kind == "Instantiator" {
        return "an Instantiator".into();
    }
    if r.repeat_element {
        return "a Repeater".into();
    }
    if r.loader_choice {
        let c = r.children.first().map(|&c| f.elem(c).from_component.as_str()).filter(|s| !s.is_empty()).unwrap_or("Component");
        return format!("a Loader's {c}");
    }
    if r.kind == "Instantiator" {
        return "an Instantiator".into();
    }
    if !r.creatable.is_empty() {
        return format!("Component {}", r.creatable);
    }
    if r.kind == "if" {
        return if r.branch > 0 { "an else branch" } else { "an if block" }.into();
    }
    format!("for {}", if r.repeat_row.is_empty() { &r.repeat_var } else { &r.repeat_row })
}

pub fn writable(f: &File, el: &Element, n: &str) -> bool {
    let k = kind_of(f, el);
    if el.instance_of.is_none() && flick_kind(k) && (n == "contentX" || n == "contentY") {
        return true;
    }
    if el.instance_of.is_none() && k == "ScrollView" && n == "offset" {
        return true;
    }
    if instance_prop(f, el, n).is_some() {
        return true;
    }
    let Some(spec) = find_spec(k, n) else { return false };
    // An edge's line, chosen while running (anchor_choice()); fill and centerIn stay fixed.
    if spec.sink == Sink::Anchor {
        let f0 = spec.field.as_bytes().first().copied().unwrap_or(0);
        return f0 != b'F' && f0 != b'C';
    }
    // An enum with a mapping is written as its word, worked out while running (dilc review
    // 2026-10-21b #2); one without stays literal.
    spec.sink != Sink::Poll && spec.sink != Sink::Accepted && spec.sink != Sink::ImageDecode && !unreadable_sink(spec.sink)
}

impl Sema<'_> {
    /// `name` can be read on `on` but not written.
    pub fn unwritable(&mut self, f: &File, loc: Loc, on: ElemId, name: &str, full: &str) {
        let k = kind_of(f, f.elem(on));
        if let Some(s) = find_spec(k, name) {
            if s.sink == Sink::Poll {
                self.d.error(loc, format!("'{full}' is what {} reports; it cannot be assigned", written_kind(f.elem(on))));
                return;
            }
            if s.sink == Sink::Accepted || s.sink == Sink::ImageDecode {
                self.d.error(loc, format!("'{full}' cannot be assigned: DIL accepts it as written on the element, but keeps no value for it while running"));
                return;
            }
        }
        if find_spec(k, name).is_some() {
            self.d.error(loc, format!("'{full}' only takes a literal, written on the element itself"));
        } else {
            self.d.error(loc, format!("'{full}' is worked out by layout and cannot be assigned"));
        }
    }

    /// A row of a repeated block, or a path below it, written in that block: `t` becomes the
    /// row's place in its list (row_target()). False when `t` is no row there -- a local, an
    /// id or a property of that name hides it.
    pub fn row_place(&mut self, f: &mut File, t: &mut Option<Box<Expr>>, env: &mut Env) -> bool {
        let Some(te) = t.as_deref() else { return false };
        let Some(me) = env.elem else { return false };
        if f.elem(me).owning_repeat.is_none() || !env.info {
            return false;
        }
        let root = path_root(te);
        if root.kind != ExprKind::Ident || self.is_local_or_param(env, &root.text) {
            return false;
        }
        let rtext = root.text.clone();
        let Some(owner) = row_block(f, env.elem, &rtext) else { return false };
        if self.current_info.as_ref().and_then(|i| find_id(f, i, &rtext, env.elem)).is_some() {
            return false;
        }
        let mut r = f.elem(me).owning_repeat;
        while let Some(x) = r
            && x != owner
        {
            if let Some(&c) = f.elem(x).children.first()
                && f.elem(c).block_props.iter().any(|bp| bp.name == rtext)
            {
                return false; // a delegate's own property of that name
            }
            r = f.elem(x).owning_repeat;
        }
        if rtext == "model" && te.kind == ExprKind::Member && std::ptr::eq(&te.a[0], root) && te.text == "index" {
            self.d.error(te.loc, "'model.index' is the row's index, which the view decides; it cannot be assigned");
            *t = None;
            return true;
        }
        let mk = f.elem(owner).model_kind;
        if mk == b'i' || mk == b'r' {
            let m = format!("the rows of {} are its indexes, a count, so there is no row to write back", block_label(f, owner));
            self.d.error(te.loc, m);
            *t = None;
            return true;
        }
        let mut blocks = Vec::new();
        let mut r = f.elem(me).owning_repeat;
        while let Some(x) = r {
            blocks.push(x);
            r = f.elem(x).owning_repeat;
        }
        let te = clone_expr(t.as_deref().expect("checked"));
        let Some(place) = self.row_target(f, &te, &blocks, 0, false) else { return false };
        *t = Some(Box::new(place));
        true
    }

    /// `todos[i].done = v` with `todos` a ListModel -- what row_place() makes of
    /// `model.done = v` in its delegate: setProperty(i, "done", v).
    pub fn listmodel_row_write(&mut self, f: &mut File, s: &mut Stmt, env: &mut Env) -> bool {
        let Some(t) = s.target.as_deref() else {
            return true; // row_place() has said why
        };
        let at = if t.kind == ExprKind::Member { &t.a[0] } else { t };
        if at.kind != ExprKind::Index || at.a[0].kind != ExprKind::Ident || !env.info {
            return false;
        }
        let Some(lm) = self.current_info.as_ref().and_then(|i| find_id(f, i, &at.a[0].text, env.elem)) else { return false };
        if f.elem(lm).kind != "ListModel" {
            return false;
        }
        if t.kind != ExprKind::Member {
            self.d.error(t.loc, "a ListModel's row is written one role at a time, as model.<role> = v");
            return true;
        }
        let loc = s.loc;
        let mut t = s.target.take().expect("checked");
        let role = t.text.clone();
        let mut at = std::mem::take(&mut t.a[0]);
        let mut call = Expr::new(ExprKind::Call, loc);
        call.text = "setProperty".into();
        call.qual = at.a[0].text.clone();
        let index = at.a.remove(1);
        call.object = Some(Box::new(at.a.remove(0)));
        call.a.push(index);
        let mut name = Expr::new(ExprKind::StringLit, loc);
        name.text = role;
        call.a.push(name);
        call.a.push(*s.value.take().expect("an assignment's value"));
        s.kind = StmtKind::Expr;
        s.value = Some(Box::new(call));
        self.stmt(f, s, env);
        true
    }

    /// An assignment, in a handler or a function. The target resolves innermost first, as a
    /// read does: a local, then the element the handler is on, then the component, whose
    /// properties and root element share one namespace.
    // `name` is set by each arm of dilc's if / else if, as it writes it
    #[allow(clippy::needless_late_init)]
    pub fn assign(&mut self, f: &mut File, s: &mut Stmt, env: &mut Env) {
        if s.target.is_none() || s.value.is_none() {
            return;
        }

        // `dialog.visible = v` on a popup opens or closes it: the instance's
        // root item is not what is up (member() reads it as `opened`). A literal is the one
        // call; anything else picks at run time.
        {
            let t = s.target.as_deref().expect("checked");
            if t.kind == ExprKind::Member && t.text == "visible" && t.a.len() == 1 && t.a[0].kind == ExprKind::Ident && s.op == "=" && env.info && !self.is_local_or_param(env, &t.a[0].text) {
                let id = t.a[0].text.clone();
                if let Some(on) = self.element_named(f, &id, env)
                    && let Some(ic) = f.elem(on).instance_of
                    && self.is_popup(f, ic.idx())
                {
                    let loc = s.loc;
                    s.target = None;
                    let v = s.value.as_deref().expect("checked");
                    if v.kind == ExprKind::BoolLit {
                        let call = popup_call(&id, v.bval, loc);
                        s.kind = StmtKind::Expr;
                        s.value = call.value;
                    } else {
                        s.kind = StmtKind::If;
                        s.body.push(popup_call(&id, true, loc));
                        s.else_body.push(popup_call(&id, false, loc));
                    }
                    self.stmt(f, s, env);
                    return;
                }
            }
        }

        // `pane.SplitView.preferredWidth = w`: an attached property written through the
        // element's id is the element's own dotted property. So is a group's,
        // `card.anchors.left = parent.left`, when the element has that dotted property --
        // or a component's own grouped property, on an instance of it: `range.first.value =
        // 3`, `box.font.bold = true` (review 2026-11-11c).
        {
            let t = s.target.as_deref().expect("checked");
            if t.kind == ExprKind::Member && t.a.len() == 1 && t.a[0].kind == ExprKind::Member && t.a[0].a.len() == 1 && t.a[0].a[0].kind == ExprKind::Ident && !t.a[0].text.is_empty() && !self.is_local_or_param(env, &t.a[0].a[0].text) {
                let dotted = format!("{}.{}", t.a[0].text, t.text);
                if let Some(on) = self.current_info.as_ref().and_then(|i| find_id(f, i, &t.a[0].a[0].text, env.elem))
                    && (t.a[0].text.as_bytes()[0].is_ascii_uppercase() || find_spec(kind_of(f, f.elem(on)), &dotted).is_some() || instance_prop(f, f.elem(on), &dotted).is_some())
                {
                    let t = s.target.as_deref_mut().expect("checked");
                    let id = t.a[0].a.remove(0);
                    t.text = dotted;
                    t.a[0] = id;
                }
            }
        }
        // `anchors.left = undefined` in a handler on the element itself: the element's
        // dotted property, as a bare name.
        {
            let t = s.target.as_deref().expect("checked");
            if t.kind == ExprKind::Member
                && t.a.len() == 1
                && t.a[0].kind == ExprKind::Ident
                && t.a[0].text == "anchors"
                && !self.is_local_or_param(env, "anchors")
                && let Some(el) = env.elem
                && find_spec(kind_of(f, f.elem(el)), &format!("anchors.{}", t.text)).is_some()
            {
                let t = s.target.as_deref_mut().expect("checked");
                t.kind = ExprKind::Ident;
                t.text = format!("anchors.{}", t.text);
                t.a.clear();
            }
        }

        // `DelegateModel.inSelected = true`, in a delegate's handler.
        {
            let t = s.target.as_deref().expect("checked");
            if t.kind == ExprKind::Member
                && t.a[0].kind == ExprKind::Ident
                && t.a[0].text == "DelegateModel"
                && !self.is_local_or_param(env, "DelegateModel")
                && self.current_info.as_ref().filter(|_| env.info).and_then(|i| find_id(f, i, "DelegateModel", env.elem)).is_none()
            {
                let (tloc, ttext) = (t.loc, t.text.clone());
                let full = format!("'DelegateModel.{ttext}'");
                let Some(blk) = self.dm_block(f, env.elem) else {
                    self.d.error(tloc, format!("{full} is a DelegateModel delegate's"));
                    return;
                };
                let dm = f.elem(blk).dm_model.expect("a delegate's DelegateModel");
                let (ok, bit, what) = self.attached_group(f, dm, &ttext);
                if !ok || what != b'i' {
                    self.d.error(tloc, format!("a delegate assigns DelegateModel.in<Group>; {full} cannot be"));
                    return;
                }
                if bit == 0 {
                    self.d.error(tloc, format!("every row is in items; {full} cannot be assigned"));
                    return;
                }
                if s.op != "=" {
                    self.d.error(s.loc, format!("{full} is assigned with ="));
                    return;
                }
                s.tgt = Target::DelegateGroup;
                s.elem = Some(blk);
                s.group_bit = bit;
                self.wrote(env, "changes a row's groups");
                self.check_value(f, s, env, &Type::of(TypeKind::Bool), &full, true);
                return;
            }
        }

        // `ListView.delayRemove = true`, in a delegate's handler.
        {
            let t = s.target.as_deref().expect("checked");
            if t.kind == ExprKind::Member && t.text == "delayRemove" && t.a[0].kind == ExprKind::Ident && view_kind(&t.a[0].text) && !self.is_local_or_param(env, &t.a[0].text) {
                let Some(blk) = delegate_view(f, env.elem) else {
                    self.d.error(t.loc, "'ListView.delayRemove' is a ListView delegate's");
                    return;
                };
                s.tgt = Target::ViewDelay;
                s.elem = Some(blk);
                self.wrote(env, "holds a row's copy back");
                self.check_value(f, s, env, &Type::of(TypeKind::Bool), "'ListView.delayRemove'", true);
                return;
            }
        }

        // `row.done = v`, `model.done = v`, `modelData = v` in a delegate: the row written
        // back into its list, as written (dilc review 2026-10-19 S2-5/S4-10) -- a
        // ListModel's through setProperty.
        let mut tgt = s.target.take();
        let placed = self.row_place(f, &mut tgt, env);
        s.target = tgt;
        if placed {
            if !self.listmodel_row_write(f, s, env) {
                self.assign(f, s, env);
            }
            return;
        }
        // ...and what a `<=>` on such a row was linked to.
        if self.listmodel_row_write(f, s, env) {
            return;
        }

        // `window.x = ...`, through a Window. `card.title = ...` and `card.parent = board`,
        // through a handle.
        {
            let t = s.target.as_deref().expect("checked");
            if t.kind == ExprKind::Member {
                let base = clone_expr(&t.a[0]);
                let pk = self.peek_type(f, &base, env).kind;
                if pk == TypeKind::Element {
                    self.through_write(f, s, env);
                    return;
                }
                if pk == TypeKind::Handle {
                    self.handle_write(f, s, env);
                    return;
                }
            }
        }

        if self.is_path_target(f, s.target.as_deref().expect("checked"), env) {
            let mut t = s.target.take().expect("checked");
            let want = self.lvalue_path(f, &mut t, env, s, false);
            s.target = Some(t);
            if s.tgt != Target::Path {
                return;
            }
            let what = format!("'{}'", describe_path(s.target.as_deref().expect("checked")));
            self.check_value(f, s, env, &want, &what, true);
            return;
        }

        let c = env.comp.expect("a component");
        let root = f.components[c.idx()].root.expect("a component's root");
        let mut prop: Option<PropRef> = None;
        let mut el: Option<ElemId> = None;
        let name: String;
        let (tkind, tloc) = {
            let t = s.target.as_deref().expect("checked");
            (t.kind, t.loc)
        };

        if tkind == ExprKind::Ident {
            let mut nm = s.target.as_deref().expect("checked").text.clone();
            let sc = env.scope.expect("statements without a scope");
            if let Some(idx) = self.scratch.scopes[sc].iter().rev().find(|l| l.0 == nm).map(|l| l.1) {
                let l = &self.locals_mut(env)[idx as usize];
                if l.readonly {
                    self.d.error(tloc, format!("'{nm}' is a loop variable and cannot be assigned"));
                    return;
                }
                // As JavaScript: a const is not assigned again (S3-15); what it holds may
                // still change, `xs.push(1)`.
                if l.is_const {
                    self.d.error(tloc, format!("'{nm}' is a const and cannot be assigned again; declare it with let"));
                    return;
                }
                // Not `used`: a local that is only ever assigned is still one C++ would warn
                // about.
                let (lty, inferred) = (l.ty.clone(), l.inferred);
                s.tgt = Target::Local;
                s.local = idx;
                let v = s.value.as_deref_mut().expect("checked");
                let got = self.check_assign(f, v, env, &lty);
                self.reject_percent(v);
                // `var x;` takes the type of what is first assigned to it.
                if inferred && lty.kind == TypeKind::Unknown {
                    if got.kind == TypeKind::Unknown || got.kind == TypeKind::Void {
                        self.d.error(v.loc, format!("the type of '{nm}' cannot be told from this; declare it with a type, as in let {nm}: int"));
                    } else {
                        self.locals_mut(env)[idx as usize].ty = got;
                    }
                    return;
                }
                let vloc = v.loc;
                self.require_assignable(f, &got, &lty, vloc, &format!("'{nm}'"));
                self.warn_cut(s, env, idx as usize);
                return;
            }
            if let Some(ps) = env.params.clone()
                && let Some(p) = ps.iter().find(|p| p.name == nm)
            {
                // A Keys handler's `accepted`, which goes straight back into the key event.
                if p.writable {
                    s.tgt = Target::Param;
                    self.check_value(f, s, env, &p.ty, &format!("'{nm}'"), true);
                    return;
                }
                // A Keys handler's `text` is the key's, not the element's.
                if env.keys_params
                    && let Some(me) = env.elem
                    && find_spec(kind_of(f, f.elem(me)), &nm).is_some()
                {
                    let id = if f.elem(me).id.is_empty() { "<id>".to_string() } else { f.elem(me).id.clone() };
                    self.d.error(tloc, format!("'{nm}' in a Keys handler is the key's {nm}, which cannot be assigned; the element's own is {id}.{nm}"));
                } else {
                    self.d.error(tloc, format!("'{nm}' is a parameter and cannot be assigned; copy it into a let"));
                }
                return;
            }

            // `state = muted`: the assigned state, which is not the property `state` itself
            // but what it falls back to.
            if nm == "state" && f.elem(root).machine >= 0 {
                let m = f.elem(root).machine;
                self.state_assignment(f, s, env, m);
                return;
            }

            // A property the element itself declared (lowered: local_props).
            if let Some(me) = env.elem
                && let Some(lp) = f.elem(me).local_props.get(&nm).cloned()
            {
                if let Some(li) = f.elem(me).local_in {
                    self.block_prop_write(f, s, env, li, &lp);
                    return;
                }
                nm = lp;
                s.target.as_deref_mut().expect("checked").text = nm.clone();
            }

            // A property of the element a block around here makes.
            if let Some(at) = block_prop_owner(f, env.elem, &nm) {
                self.block_prop_write(f, s, env, at, &nm);
                return;
            }

            if let Some(me) = env.elem
                && writable(f, f.elem(me), &nm)
            {
                el = Some(me);
            } else {
                prop = self.find_prop(f, c, &nm).map(|i| comp_prop(c, i));
                if prop.is_none() && writable(f, f.elem(root), &nm) {
                    el = Some(root);
                }
            }

            // Scoping, outwards: an enclosing element's property.
            if prop.is_none()
                && el.is_none()
                && !env.elem.is_some_and(|me| readable_name(f, f.elem(me), &nm))
                && !readable_name(f, f.elem(root), &nm)
                && let Some(owner) = self.enclosing_owner(f, env, &nm)
            {
                let mut t = s.target.take().expect("checked");
                self.scope_to(f, &mut t, owner);
                s.target = Some(t);
                self.assign(f, s, env);
                return;
            }

            if prop.is_none() && el.is_none() {
                if let Some(me) = env.elem.filter(|&me| readable_name(f, f.elem(me), &nm)) {
                    self.unwritable(f, tloc, me, &nm, &nm);
                } else if readable_name(f, f.elem(root), &nm) {
                    self.unwritable(f, tloc, root, &nm, &nm);
                } else {
                    let m = format!("unknown name '{nm}'{}", did_you_mean(&nm, &self.value_candidates(f, env)));
                    self.d.error(tloc, m);
                }
                return;
            }
            name = nm;
        } else if tkind == ExprKind::Member && s.target.as_deref().expect("checked").a[0].kind == ExprKind::Ident {
            let t = s.target.as_deref().expect("checked");
            let nm = t.text.clone();
            let (q, qloc) = (t.a[0].text.clone(), t.a[0].loc);

            // A grouped property this component declares.
            if !self.is_local_or_param(env, &q)
                && self.current_info.as_ref().and_then(|i| find_id(f, i, &q, env.elem)).is_none()
                && let Some(gi) = self.find_prop(f, c, &format!("{q}.{nm}"))
            {
                let gp = comp_prop(c, gi);
                s.tgt = Target::Prop;
                s.prop = Some(gp);
                self.assigned.push((s.loc, gp));
                self.wrote(env, &format!("assigns '{q}.{nm}'"));
                let ty = prop_decl(f, gp).ty.clone();
                self.check_value(f, s, env, &ty, &format!("'{q}.{nm}'"), true);
                return;
            }

            let on;
            if q == "parent" {
                let Some(me) = env.elem else {
                    self.d.error(qloc, "'parent' is not in scope in a function, which belongs to the component; name the element by its id");
                    return;
                };
                let Some(p) = f.elem(me).parent else {
                    self.d.error(qloc, "the root element has no parent in DIL");
                    return;
                };
                on = p;
            } else if q == f.components[c.idx()].name || f.elem(root).has_id(&q) {
                on = root;
            } else if let Some(g) = self.find_global(&q) {
                self.global_assignment(f, s, env, g, &nm, tloc);
                return;
            } else if let Some(x) = self.current_info.as_ref().and_then(|i| find_id(f, i, &q, env.elem)) {
                on = x;
            } else {
                let m = format!("no element with id '{q}'{}", did_you_mean(&q, &self.id_candidates(f)));
                self.d.error(qloc, m);
                return;
            }

            // `swatch.picked = ...`, a property the element declared (lowered:
            // local_props).
            if let Some(lp) = f.elem(on).local_props.get(&nm).cloned() {
                if let Some(li) = f.elem(on).local_in {
                    if !sees_block_element(f, env, on) {
                        let m = format!(
                            "'{}' is inside a repeated block, and there is one of it per copy; it can only be changed from inside that block",
                            element_name(f.elem(on))
                        );
                        self.d.error(tloc, m);
                        return;
                    }
                    self.block_prop_write(f, s, env, li, &lp);
                    return;
                }
                if let Some(li) = self.find_prop(f, c, &lp) {
                    let lpd = comp_prop(c, li);
                    s.tgt = Target::Prop;
                    s.prop = Some(lpd);
                    self.assigned.push((s.loc, lpd));
                    self.wrote(env, &format!("assigns '{q}.{nm}'"));
                    let ty = prop_decl(f, lpd).ty.clone();
                    self.check_value(f, s, env, &ty, &format!("'{q}.{nm}'"), true);
                    return;
                }
            }

            // `card.title = ...`, where card is the element a block makes.
            if f.elem(on).block_props.iter().any(|bp| bp.name == nm) {
                if !sees_block_element(f, env, on) {
                    let m = format!(
                        "'{}' is inside a repeated block, and there is one of it per copy; it can only be changed from inside that block",
                        element_name(f.elem(on))
                    );
                    self.d.error(tloc, m);
                    return;
                }
                self.block_prop_write(f, s, env, on, &nm);
                return;
            }

            // `g.state = "on"`, for a StateGroup, and `root.state = open`.
            if nm == "state" && f.elem(on).machine >= 0 {
                let m = f.elem(on).machine;
                self.state_assignment(f, s, env, m);
                return;
            }

            if on == root {
                prop = self.find_prop(f, c, &nm).map(|i| comp_prop(c, i));
            }
            if prop.is_none() && writable(f, f.elem(on), &nm) {
                el = Some(on);
            }

            if prop.is_none() && el.is_none() {
                if readable_name(f, f.elem(on), &nm) {
                    self.unwritable(f, tloc, on, &nm, &format!("{q}.{nm}"));
                } else {
                    let m = format!("'{q}' ({}) has no property '{nm}'{}", f.elem(on).kind, did_you_mean(&nm, &self.element_prop_candidates(f, on)));
                    self.d.error(tloc, m);
                }
                return;
            }
            name = nm;
        } else {
            self.d.error(tloc, "only a name or <id>.<property> can be assigned");
            return;
        }

        if let Some(p) = prop {
            let pd = prop_decl(f, p);
            if !pd.bind_native.is_empty() {
                self.d.error(tloc, format!("'{name}' is bound to C++ and cannot be assigned here"));
                return;
            }
            // An alias of something that cannot be written has no setter.
            if pd.is_alias && pd.readonly {
                let why = if pd.is_default {
                    ": it is where an instance's children go".to_string()
                } else {
                    format!(": {}.{}{}", pd.alias_obj, pd.alias_prop, if pd.alias_geom != 0 { " is worked out by layout" } else { " cannot be written from here" })
                };
                self.d.error(tloc, format!("'{name}' is a read-only alias{why}, so it cannot be assigned"));
                return;
            }
            // One side of a `<=>` between two properties of this component: writing it
            // writes the other, and the binding brings the value back, so the link is never
            // broken.
            if let Some(other) = self.twoway_p.get(&p) {
                s.target = Some(Box::new(clone_expr(other)));
                self.assign(f, s, env);
                return;
            }
            s.tgt = Target::Prop;
            s.prop = Some(p);
            self.assigned.push((s.loc, p));
            self.wrote(env, &format!("assigns '{name}'"));
            let ty = prop_decl(f, p).ty.clone();
            self.check_value(f, s, env, &ty, &format!("'{name}'"), true);
            return;
        }

        let el = el.expect("an element when no property");
        // One side of a `<=>`: writing it writes the other side, and the binding brings the
        // value back, so the link is never broken.
        let key = (el, name.clone());
        if let Some(other) = self.twoway_w.get(&key).map(clone_expr) {
            if !self.twoway_busy.insert(key.clone()) {
                // A ring is said once, at the first of its links reached.
                if self.twoway_ring_said.insert(key.clone()) {
                    let x = f.elem(el);
                    let who = if x.made_id { x.kind.clone() } else { element_name(x) };
                    let ring = if self.twoway_busy.len() > 1 { ", through a ring of links" } else { "" };
                    self.d.error(other.loc, format!("'{who}.{name}' is linked with <=> back to itself{ring}; the other side of a <=> has to be something else"));
                }
                let busy: Vec<_> = self.twoway_busy.iter().cloned().collect();
                self.twoway_ring_said.extend(busy);
                return;
            }
            s.target = Some(Box::new(other));
            s.elem = None;
            self.assign(f, s, env);
            self.twoway_busy.remove(&key);
            return;
        }

        s.elem = Some(el);
        if !sees_block_element(f, env, el) {
            let m = format!("'{}' is inside a repeated block, and there is one of it per copy; it can only be changed from inside that block", element_name(f.elem(el)));
            self.d.error(tloc, m);
            return;
        }

        // A property of a component held here: its own setter dirties whatever inside it
        // depends on the value, so there is nothing to break.
        if let Some(ic) = f.elem(el).instance_of
            && let Some(pi) = f.components[ic.idx()].props.iter().position(|p| p.name == name || (!p.dotted.is_empty() && p.dotted == name))
        {
            self.assign_instance_prop(f, s, env, el, ic, pi, &name, tloc);
            return;
        }

        // contentX and contentY take the element-property path below, through their
        // ContentTo (find_spec()): a write moves the content and replaces a binding, as a
        // handler's does.

        let k = kind_of(f, f.elem(el)).to_string();
        if k == "ScrollView" && name == "offset" {
            s.tgt = Target::Scroll;
            let w = format!("scrolls '{}'", element_name(f.elem(el)));
            self.wrote(env, &w);
            let mut len = env.clone();
            len.length = true;
            let v = s.value.as_deref_mut().expect("checked");
            let got = self.check_assign(f, v, &mut len, &Type::of(TypeKind::Real));
            let vloc = v.loc;
            self.require_assignable(f, &got, &Type::of(TypeKind::Real), vloc, "'offset'");
            self.reject_percent(s.value.as_deref().expect("checked"));
            return;
        }

        if self.effect_u_overwrite(f, el, &name, tloc) {
            return;
        }

        let mut spec = find_spec(&k, &name);

        // `anchors.left = parent.left`, `= undefined`, `= wide ? a.right : undefined`: the
        // edge's line chosen while running, as a binding's ternary chooses it.
        if let Some(sp) = spec
            && sp.sink == Sink::Anchor
        {
            let which = sp.field.as_bytes().first().copied().unwrap_or(0);
            if !env.info || self.anchor_choice(f, c, el, &name, &mut s.value, which, true) != 1 {
                return;
            }
            spec = self.anchor_pick_spec(anchor_edge_index(which));
        }

        // `decode` is an instruction to dilc about how to carry the picture, not something
        // the running screen has.
        if spec.is_some_and(|sp| sp.sink == Sink::ImageDecode) {
            self.d.error(tloc, "'decode' tells dilc how to carry the picture into the binary; there is nothing to set while running");
            return;
        }

        let spec = spec.expect("a writable element property has a spec");
        s.tgt = Target::ElemProp;
        s.spec = Some(spec);
        self.written.push(Written { stmt_loc: Some(s.loc), elem: el, spec });
        let w = format!("assigns '{}.{name}'", element_name(f.elem(el)));
        self.wrote(env, &w);

        let v = s.value.as_deref_mut().expect("checked");
        if spec.sink == Sink::Size {
            if v.kind == ExprKind::Ident && (v.text == "content" || v.text == "fill") {
                v.r#ref = Ref::Keyword;
                return;
            }
            let mut len = env.clone();
            len.length = true;
            let got = self.check_assign(f, v, &mut len, &Type::of(TypeKind::Real));
            let vloc = v.loc;
            self.require_assignable(f, &got, &Type::of(TypeKind::Real), vloc, &format!("'{name}'"));
            self.affine(s.value.as_deref_mut().expect("checked")); // reports a percentage used other than linearly
            return;
        }

        let mut sub = env.clone();
        sub.length = spec.length;
        // Before check_assign(), which writes a number out as text.
        if !self.enum_number(Some(spec), v, &name, true) {
            return;
        }
        // spec_type(), not the bare kind: a list's elements are part of what it takes
        // (review 2026-11-14).
        let want = spec_type(f, spec);
        let got = self.check_assign(f, v, &mut sub, &want);
        let vloc = v.loc;
        self.require_assignable(f, &got, &want, vloc, &format!("'{name}'"));
        self.reject_percent(s.value.as_deref().expect("checked"));
    }

    /// assign()'s write of an instance's own property.
    #[allow(clippy::too_many_arguments)]
    fn assign_instance_prop(&mut self, f: &mut File, s: &mut Stmt, env: &mut Env, el: ElemId, ic: CompId, pi: usize, name: &str, tloc: Loc) {
        let ip = &f.components[ic.idx()].props[pi];
        let ipr = comp_prop(ic, pi);
        let cname = f.components[ic.idx()].name.clone();
        // `card.state = "lit"`: the state the instance's handlers would
        // assign, through its set_state() (a `when` still wins over it, as inside).
        if ip.is_state && f.components[ic.idx()].root.is_some() && ip.name == "state" {
            let Some(&en) = self.decl.enums.get(&ip.ty.name) else { return };
            let want = enum_type(f, en);
            // "lit", and each arm of `c ? "lit" : ""`.
            fn names(s: &mut Sema, f: &File, v: &mut Expr, want: &Type) {
                if v.kind == ExprKind::StringLit {
                    s.state_literal(f, v, want);
                } else if v.kind == ExprKind::Ternary && v.a.len() == 3 {
                    names(s, f, &mut v.a[1], want);
                    names(s, f, &mut v.a[2], want);
                }
            }
            names(self, f, s.value.as_deref_mut().expect("checked"), &want);
            let v = s.value.as_deref().expect("checked");
            if v.kind == ExprKind::Ident && v.r#ref == Ref::EnumValue {
                let iroot = f.components[ic.idx()].root.expect("checked");
                for st in &f.elem(iroot).states {
                    if st.name == v.text && st.has_when {
                        self.d.error(v.loc, format!("'{}' is active while its `when` holds, so it cannot be assigned; assign a state that has no `when`", st.name));
                    }
                }
            }
            s.tgt = Target::InstProp;
            s.prop = Some(ipr);
            let w = format!("assigns '{}.state'", element_name(f.elem(el)));
            self.wrote(env, &w);
            let v = s.value.as_deref_mut().expect("checked");
            let got = self.check_assign(f, v, env, &want);
            let vloc = v.loc;
            self.require_assignable(f, &got, &want, vloc, "'state'");
            return;
        }
        // (One side of a `<=>` with another of the instance's properties is a binding too,
        // but its setter gives the value to the other side.)
        if ip.readonly || (ip.derived && ip.linked.is_none()) {
            let how = if ip.derived { "computed inside " } else { "readonly in " };
            self.d.error(tloc, format!("'{name}' is {how}{cname}, so it cannot be assigned here"));
            return;
        }
        if !ip.bind_native.is_empty() {
            self.d.error(tloc, format!("'{name}' is bound to C++ inside {cname} and cannot be assigned here"));
            return;
        }
        let ty = ip.ty.clone();
        s.tgt = Target::InstProp;
        s.prop = Some(ipr);
        if !f.elem(el).inst_written.contains(&ipr) {
            f.elem_mut(el).inst_written.push(ipr);
        }
        let w = format!("assigns '{}.{name}'", element_name(f.elem(el)));
        self.wrote(env, &w);
        // (dilc checks, requires, then rejects a percent here)
        self.check_value(f, s, env, &ty, &format!("'{name}'"), false);
        self.reject_percent(s.value.as_deref().expect("checked"));
    }

    /// The common tail of an assignment: the value checked as given to `want`, required to
    /// be assignable to it as `what`, and -- with `percent` -- refused a percentage.
    pub fn check_value(&mut self, f: &mut File, s: &mut Stmt, env: &mut Env, want: &Type, what: &str, percent: bool) {
        let v = s.value.as_deref_mut().expect("an assignment's value");
        let got = self.check_assign(f, v, env, want);
        if percent {
            self.reject_percent(v);
        }
        let vloc = v.loc;
        self.require_assignable(f, &got, want, vloc, what);
    }

    /// A number written out for an enum with a family stands for the word of that number,
    /// `t.elide = 1` for ElideRight (dilc review 2026-10-21d #1); with `to_word`, `v` becomes
    /// that word, known from here on. False, having said so, when it stands for none.
    pub fn enum_number(&mut self, spec: Option<&PropSpec>, v: &mut Expr, name: &str, to_word: bool) -> bool {
        let Some(fam) = spec.and_then(|s| enum_family(s.sink)) else { return true };
        if v.kind != ExprKind::Number || v.unit != Unit::None {
            return true;
        }
        let whole = v.num == (v.num as i64) as f64;
        let w = if whole { enum_word_of_number(fam, v.num as i64) } else { String::new() };
        if !w.is_empty() {
            if to_word {
                v.kind = ExprKind::StringLit;
                v.text = w;
                v.a.clear();
            }
            return true;
        }
        let known: Vec<String> = fam.nums.iter().map(|n| format!("{} ({})", n.n, n.word)).collect();
        let num = if whole { (v.num as i64).to_string() } else { "that is not whole".into() };
        let example = if spec.expect("checked").sink == Sink::AlignEnum {
            "Dil.AlignHCenter".to_string()
        } else {
            let scope = fam.scope.split('|').next().unwrap_or("");
            format!("{scope}.{}", fam.nums[1].word)
        };
        self.d.error(v.loc, format!("'{name}' has no value {num}; the numbers for it are {}. Or write the name, as in {example}", known.join(", ")));
        false
    }

    pub fn block_prop_write(&mut self, f: &mut File, s: &mut Stmt, env: &mut Env, root: ElemId, name: &str) {
        let Some(i) = f.elem(root).block_props.iter().position(|bp| bp.name == name) else { return };
        let bp = block_prop(root, i);
        s.tgt = Target::BlockProp;
        s.elem = Some(root);
        s.prop = Some(bp);
        self.assigned.push((s.loc, bp));
        self.wrote(env, &format!("assigns '{name}'"));
        let ty = f.elem(root).block_props[i].ty.clone();
        self.check_value(f, s, env, &ty, &format!("'{name}'"), true);
    }
}
