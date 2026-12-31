//! component() (dil_sema.cpp 9804..11917): one component checked whole -- its elements'
//! kinds and shapes, ids, slots, functions, handlers, bindings, states, anchors, the layout
//! model and the dependency graph, in dilc's order; with in_overlay().
//!
//! The Info being built is `Sema::current_info` (dilc's `info` argument and
//! `current_info_`), put there by run() and taken back after.

use super::declare::{find_field, holds_model, struct_decl};
use super::did_you_mean::did_you_mean;
use super::element_tables::*;
use super::elements::*;
use super::elements::flick_kind;
use super::env::Env;
use super::functions::{merge, params_pending_of};
use super::info::Slot;
use super::lookup::{find_id, in_template};
use super::members::comp_prop;
use super::methods::find_func;
use super::run::Sema;
use super::tail::chain_prev;
use super::types::persistable;
use crate::ast::*;
use crate::diag::Loc;
use crate::parser::type_name;
use std::collections::{BTreeMap, BTreeSet};

/// One anchor as written. resolve_anchors() applies fill, centerIn and the precedence once
/// every anchor on the element has been seen.
#[derive(Clone, Debug, Default)]
pub struct RawAnchor {
    pub target: Option<ElemId>,
    /// on the target; 0 for fill and centerIn
    pub line: u8,
    pub loc: Loc,
    /// "anchors.left", as written
    pub name: String,
}

/// Moves what a scratch slot recorded into a slot of the Info (dilc's six moves).
pub fn take_reads(into: &mut Slot, tmp: Slot) {
    into.deps = tmp.deps;
    into.geo_reads = tmp.geo_reads;
    into.prop_reads = tmp.prop_reads;
    into.implicit_reads = tmp.implicit_reads;
    into.enabled_reads = tmp.enabled_reads;
    into.shown_reads = tmp.shown_reads;
    into.poll_reads = tmp.poll_reads;
    into.through_reads = tmp.through_reads;
}

impl Sema<'_> {
    pub fn info(&self) -> &super::info::Info {
        self.current_info.as_ref().expect("no component is being checked")
    }

    pub fn info_mut(&mut self) -> &mut super::info::Info {
        self.current_info.as_mut().expect("no component is being checked")
    }

    /// Whether an element is drawn above the screen rather than placed by what it is written
    /// in -- its own `overlay: true`, or an instance of a component whose root says it.
    /// Asked before the element that says so has been reached, so the component is looked
    /// up by name.
    pub fn in_overlay(&self, f: &File, e: ElemId) -> bool {
        let el = f.elem(e);
        el.overlay || self.decl.components.get(&el.kind).is_some_and(|c| f.components[c.idx()].root_overlay)
    }

    /// An Env for a binding of component `c` recording into a fresh scratch slot.
    fn binding_env(&mut self, c: CompId, elem: Option<ElemId>) -> Env {
        let sink = self.scratch.sink();
        Env { comp: Some(c), info: true, elem, slot: Some(sink), ..Env::default() }
    }

    pub fn component(&mut self, f: &mut File, c: CompId) {
        let ci = c.idx();
        self.d.mute(f.components[ci].imported);
        self.decl.current_comp = Some(c);
        self.raw_anchors.clear();
        self.scroll_slot.clear();
        self.assigned.clear();
        self.given.clear();
        self.fns.clear();
        self.written.clear();

        let (base, cname, cloc) = (f.components[ci].base.clone(), f.components[ci].name.clone(), f.components[ci].loc);
        if runtime_class(&base).is_none() {
            let m = format!("unknown base element '{base}'{}", did_you_mean(&base, &self.element_candidates()));
            self.d.error(cloc, m);
            return;
        }
        if base == "ScrollBar" || base == "ScrollIndicator" {
            self.d.error(cloc, format!("a component cannot be a {base}: a scroll bar is attached to what it scrolls, as in ScrollBar.vertical: {base} {{ }}"));
            return;
        }
        if is_pointer_handler(&base) {
            self.d.error(cloc, format!("a component cannot be a {base}: a handler is written inside the element it watches, so write one inside {cname} instead"));
            return;
        }
        if runtime_class(&cname).is_some() {
            self.d.error(cloc, format!("'{cname}' is a built-in element; a component needs a name of its own, as in `Card : {cname} {{ }}`"));
            return;
        }

        let root = f.components[ci].root.expect("a component's root");
        self.lower_stack_transitions(f, root);
        self.lower_edit_delegates(f, root);
        self.lower_spies(f, c, root);
        self.slot_values(f, c, root);
        // What slot_values() made from a slot's literal is an element now: its
        // on<Prop>Changed handlers watch as any other's.
        self.builtin_watches(f, ci);
        let mut elements = Vec::new();
        self.flatten(f, Some(root), None, &mut elements, None);
        self.info_mut().elements = elements;

        // Animator types are animations of one property each: lowered before anything
        // asks what kind an element is.
        for e in self.info().elements.clone() {
            self.lower_animator(f, e);
        }

        self.mark_kinds(f);
        self.check_ids(f, c);

        for (i, &e) in self.info().elements.clone().iter().enumerate() {
            let el = f.elem_mut(e);
            el.index = i as i32;
            el.var = if el.id.is_empty() { format!("n{i}_") } else { format!("n_{}_", el.id) };
        }

        self.check_unique_decls(f, c);
        self.collect_states(f, c);
        self.declare_machines(f, c);

        // Element kinds and nesting, checked before properties: an unknown element would
        // otherwise also report every property it sets. A repeated block is not in
        // `elements`, so it is checked on its own.
        for rep in self.info().repeats.clone() {
            let r = f.elem(rep);
            if r.children.len() != 1 && !self.said_at(r.loc) && !(r.repeat_element && r.children.is_empty()) {
                // repeater() said why for an empty Repeater
                let m = if r.repeat_cond.is_some() || r.kind == "if" { "an if block holds exactly one element" } else { "a repeated block holds exactly one element" };
                self.d.error(r.loc, m);
            }
        }
        // A handler is attached to the element it is written in, and an `if` or a `for`
        // makes elements: one written straight in a block was taken and came out as C++
        // that did not compile.
        for rep in self.info().repeats.clone() {
            let r = f.elem(rep);
            if r.children.len() == 1 {
                let ch = f.elem(r.children[0]);
                if ch.instance_of.is_none() && is_pointer_handler(&ch.kind) {
                    self.d.error(
                        ch.loc,
                        format!(
                            "a {0} cannot be the thing a block makes: a handler belongs to an element; write it inside an Item in the block (Item {{ anchors.fill: parent; {0} {{ }} }})",
                            ch.kind
                        ),
                    );
                }
            }
        }

        for e in self.info().elements.clone() {
            self.element_shape(f, c, e);
        }

        self.check_root_names(f, c);
        self.check_slots(f, c);
        self.resolve_fed_blocks(f);
        self.theme_scroll_bars(f, c);
        self.theme_texts(f, c);
        self.bar_buttons(f);
        self.bar_labels(f);

        // `overlay: true`, which takes the element out of its parent's layout. Written
        // literally, so what is in the overlay is known here rather than only while it runs.
        for e in self.info().elements.clone() {
            let mut i = 0;
            while i < f.elem(e).props.len() {
                let a = &f.elem(e).props[i];
                if a.name != "overlay" {
                    i += 1;
                    continue;
                }
                let Some(b) = a.value.as_deref().filter(|v| v.kind == ExprKind::BoolLit).map(|v| v.bval) else {
                    self.d.error(a.loc, "'overlay' says whether an element is drawn above the screen, and is written true or false");
                    i += 1;
                    continue;
                };
                // A component whose root says it: every instance of it is one, which is
                // what a Popup is -- written where it belongs in the screen, drawn wherever
                // it is opened.
                if f.elem(e).parent.is_none() {
                    f.components[ci].root_overlay = b;
                }
                let el = f.elem_mut(e);
                el.overlay = b;
                el.props.remove(i);
            }
        }

        // Connections early: its handlers are resolved against the component it points at,
        // and the handler loop needs that settled first.
        for e in self.info().elements.clone() {
            if f.elem(e).pseudo && f.elem(e).kind == "Connections" {
                self.connections(f, e);
            }
        }

        // Types as written become the enums and structs they name.
        for pi in 0..f.components[ci].props.len() {
            if !f.components[ci].props[pi].is_alias {
                let loc = f.components[ci].props[pi].loc;
                let mut t = std::mem::take(&mut f.components[ci].props[pi].ty);
                self.resolve(f, &mut t, loc);
                f.components[ci].props[pi].ty = t;
            }
        }

        // An alias is another name for a read or a write on something else, so it has no
        // storage and no slot: reading one reads the target, and writing one writes it.
        // Resolved here, before anything reads it.
        for pi in 0..f.components[ci].props.len() {
            if f.components[ci].props[pi].is_alias {
                self.resolve_alias(f, c, pi);
            }
        }
        for ki in 0..f.components[ci].callbacks.len() {
            let loc = f.components[ci].callbacks[ki].loc;
            for pi in 0..f.components[ci].callbacks[ki].params.len() {
                let mut t = std::mem::take(&mut f.components[ci].callbacks[ki].params[pi].ty);
                self.resolve(f, &mut t, loc);
                f.components[ci].callbacks[ki].params[pi].ty = t;
            }
        }
        for fi in 0..f.components[ci].funcs.len() {
            let loc = f.components[ci].funcs[fi].loc;
            for pi in 0..f.components[ci].funcs[fi].params.len() {
                let mut t = std::mem::take(&mut f.components[ci].funcs[fi].params[pi].ty);
                self.resolve(f, &mut t, loc);
                f.components[ci].funcs[fi].params[pi].ty = t;
            }
            let mut t = std::mem::take(&mut f.components[ci].funcs[fi].ret);
            self.resolve(f, &mut t, loc);
            f.components[ci].funcs[fi].ret = t;
        }

        self.check_model_holders(f, c);

        // Properties on any element. The element a block makes keeps its own
        // (one per copy); any other is lowered -- see Element::local_props -- before anything
        // reads it.
        self.lower_element_props(f, c);
        self.lower_element_funcs(f, c);
        // What that added may have moved the properties the state machines (declared above)
        // point at.
        let n = self.info().machines.len();
        for mi in 0..n {
            let (pi, owner) = (self.info().machines[mi].prop_index, self.info().machines[mi].owner);
            let p = comp_prop(c, pi as usize);
            self.info_mut().machines[mi].prop = Some(p);
            if owner == Some(root) {
                self.info_mut().state_prop = Some(p);
            }
        }

        self.check_block_props(f, c);

        // Direction.Up and band.color are told apart by name, so a type's name cannot be an
        // id, and a struct or list property cannot share one.
        for e in self.info().elements.clone() {
            let id = f.elem(e).id.clone();
            if id.is_empty() {
                continue;
            }
            if self.decl.enums.contains_key(&id) || self.decl.structs.contains_key(&id) {
                self.d.error(f.elem(e).loc, format!("'{id}' is the name of a type and cannot be an id"));
            }
            if let Some(pi) = self.find_prop(f, c, &id) {
                let p = &f.components[ci].props[pi];
                if matches!(p.ty.kind, TypeKind::Struct | TypeKind::List | TypeKind::Model | TypeKind::Table | TypeKind::Tree) {
                    self.d.error(p.loc, format!("property '{0}' has the name of an element's id, so '{0}.' could mean either; rename one of them", p.name));
                }
            }
        }

        self.make_slots(f, c);
        self.check_ranges(f, c);
        self.view_sections(f);
        self.table_columns(f);
        self.required_from_rows(f);

        // Functions first: a binding that calls one depends on everything it reads, through
        // every call it makes, and that must be known before any binding is checked. A
        // native body sees every element by its id, next to `self` and `c`.
        let mut any_native = f.components[ci].funcs.iter().any(|x| x.natives().next().is_some());
        for &e in &self.info().elements {
            any_native = any_native || f.elem(e).handlers.iter().any(|h| h.has_native());
        }
        if any_native {
            for e in self.info().elements.clone() {
                let (id, loc) = (f.elem(e).id.clone(), f.elem(e).loc);
                if !id.is_empty() {
                    self.native_name(&id, loc, "an element id");
                }
            }
        }

        // A `rows`-driven test is never called from anywhere in the .test.dil itself (the
        // runner calls it), so it has no call site for the usual "untyped parameters are
        // inferred from the first call" rule to work from. It needs its parameters typed up
        // front instead, checked here.
        if base == "TestCase" {
            self.resolve_spies(f, c);
            for r in &f.components[ci].rows {
                if let Some(fi) = find_func(&f.components[ci], &r.func) {
                    let fd = &f.components[ci].funcs[fi];
                    for p in &fd.params {
                        if p.inferred && p.ty.kind == TypeKind::Unknown {
                            self.d.error(
                                fd.loc,
                                format!(
                                    "'{0}' needs its parameters typed, as in {0}({1}: int): a row cannot tell dilc what '{1}' is the way a call would",
                                    fd.name, p.name
                                ),
                            );
                        }
                    }
                }
            }
        }

        // A function whose parameters were written without types is checked when it is first
        // called, since that call is where its types come from; a function calling another
        // that has not been checked yet checks it first, so a return type left to the body is
        // known to every caller.
        let nf = f.components[ci].funcs.len();
        self.fns = vec![super::read_element::FnInfo::default(); nf];
        self.fncheck.fn_state = vec![0; nf];
        for i in 0..nf {
            if !params_pending_of(&f.components[ci].funcs[i]) {
                self.ensure_function(f, c, i as i32);
            }
        }
        self.close_functions(f, c);
        self.fncheck.fns_ready = true;

        if base == "TestCase" {
            self.check_testcase(f, c);
        }

        // What the blocks' ranges and models called, now that it is known.
        for d in std::mem::take(&mut self.fncheck.deferred_calls) {
            let fi = d.fn_ as usize;
            if params_pending_of(&f.components[ci].funcs[fi])
                && let Some(call) = &d.call
            {
                let fr = super::members::comp_func(c, fi);
                self.infer_params(f, fr, call);
                self.ensure_function(f, c, d.fn_);
                self.close_lazy(f, c, d.fn_);
            }
            let fd = &f.components[ci].funcs[fi];
            let fii = &self.fns[fi];
            if fd.is_native && !fd.has_reads {
                self.d.error(d.loc, format!("'{}' is native C++ with no reads(...), so a block's model cannot call it; list what it reads", fd.name));
            } else if !fii.all_writes.is_empty() {
                let m = format!("'{}' {}, so a block's model cannot call it", fd.name, fii.all_writes);
                self.d.error(d.loc, m);
            }
            let all = self.fns[fi].all.clone();
            merge(&mut self.info_mut().slots[d.slot as usize], &all);
        }

        self.provider_and_filter_reads(f, c);

        // Handlers before bindings too: an element property a handler writes needs a slot
        // even when nothing in the .dil binds it.
        let mut hi = 0;
        for e in self.info().elements.clone() {
            for k in 0..f.elem(e).handlers.len() {
                f.elem_mut(e).handlers[k].index = hi;
                hi += 1;
                self.handler(f, c, e, k);
            }
        }
        for rep in self.info().repeats.clone() {
            for k in 0..f.elem(rep).handlers.len() {
                f.elem_mut(rep).handlers[k].index = hi;
                hi += 1;
                self.block_handler(f, c, rep, k);
            }
        }
        self.handler_targets(f, c, &mut hi);
        self.mark_written(f);

        // What each animation element moves. Before any element binding is checked, since a
        // property something animates may need a slot added.
        self.animation_targets(f, c);

        // Every `required property` of a component has to be given a value wherever one is
        // instantiated.
        for e in self.info().elements.clone() {
            let el = f.elem(e);
            let Some(ic) = el.instance_of else { continue };
            for p in &f.components[ic.idx()].props {
                if p.required && find_assignment(el, &p.name).is_none() {
                    self.d.error(el.loc, format!("{} requires '{}' to be set wherever it is used", f.components[ic.idx()].name, p.name));
                }
            }
        }

        self.check_inits(f, c);

        self.material_pre_pass(f);
        self.layout_anchor_pass(f);
        self.font_value_pass(f);

        // Element property assignments.
        for e in self.info().elements.clone() {
            let el = f.elem(e);
            if el.repeat || el.pseudo || (el.instance_of.is_none() && runtime_class(&el.kind).is_none()) {
                continue;
            }
            for k in 0..f.elem(e).props.len() {
                self.assignment(f, c, e, k);
            }
        }

        self.markup(f);

        // Now that every anchor on every element is known: fill, centerIn and the
        // precedence, the warnings for what they override, and loops.
        self.resolve_anchors(f);

        // `Binding` needs every element binding to have its slot first: it depends on the
        // one it overrides.
        for e in self.info().elements.clone() {
            if f.elem(e).pseudo && f.elem(e).kind == "Binding" {
                self.binding_element(f, c, e);
            }
        }

        // After Binding for the same reason: a state's override depends on the element's own
        // binding, so that has to have its slot.
        self.animations_and_states(f, c);

        if self.d.failed() {
            return;
        }

        self.polled_slots(f);
        self.resolve_reads(f);

        // Whatever reads a component property the states change reads it after the states
        // have written it.
        let overrides = self.info().overrides.clone();
        for o in &overrides {
            let Some(p) = o.prop else { continue };
            let pslot = super::members::prop_decl(f, p).slot;
            for s in &mut self.info_mut().slots {
                if s.index != o.slot && s.deps.contains(&pslot) {
                    s.deps.push(o.slot);
                }
            }
        }

        self.derived_and_persisted(f, c);

        // A function whose parameters were written without types and that nothing called:
        // there was no call to take the types from, and nothing has checked its body.
        for i in 0..f.components[ci].funcs.len().min(self.fncheck.fn_state.len()) {
            if self.fncheck.fn_state[i] != 0 {
                continue;
            }
            let fd = &f.components[ci].funcs[i];
            let (mut names, mut first) = (String::new(), String::new());
            for p in &fd.params {
                if p.inferred && p.ty.kind == TypeKind::Unknown {
                    names += &format!("{}'{}'", if names.is_empty() { "" } else { ", " }, p.name);
                    if first.is_empty() {
                        first = p.name.clone();
                    }
                }
            }
            self.d.error(fd.loc, format!("'{}' is never called, so the type of {names} cannot be worked out; write it, as in {first}: int", fd.name));
        }

        if self.d.failed() {
            return;
        }

        self.layout_model(f);
        self.build_graph(f);
        self.summarise(f, c);
    }

    /// component()'s first walk over the elements: an animation element is a member of the
    /// component and never an item, and nothing about states is either -- marked before
    /// anything asks what an element's children are.
    fn mark_kinds(&mut self, f: &mut File) {
        for e in self.info().elements.clone() {
            let at = f.elem(e).attached_as.clone();
            let kind = f.elem(e).kind.clone();
            let eloc = f.elem(e).loc;
            let list_slot = matches!(at.as_str(), "remove" | "displaced" | "addDisplaced" | "removeDisplaced" | "moveDisplaced");
            let view_slot = matches!(at.as_str(), "add" | "move" | "populate") || list_slot;
            let parent = f.elem(e).parent;
            if kind == "Transition" {
                if view_slot {
                    // A positioner's, or a ListView's: what it plays for each item it places.
                    let role = match at.as_str() {
                        "addDisplaced" => b'A',
                        "removeDisplaced" => b'R',
                        "moveDisplaced" => b'M',
                        _ => at.as_bytes()[0],
                    };
                    f.elem_mut(e).view_role = role;
                    let list = parent.is_some_and(|p| f.elem(p).instance_of.is_none() && view_kind(&f.elem(p).kind));
                    let placed_by = parent.filter(|&p| !(list_slot && !list) && (list || is_positioner(&f.elem(p).kind)));
                    if let Some(p) = placed_by {
                        for &sib in &f.elem(p).children {
                            if sib == e {
                                break;
                            }
                            if f.elem(sib).view_role == role {
                                self.d.error(eloc, format!("'{at}' is given twice"));
                            }
                        }
                    } else {
                        let m = if list_slot {
                            format!("'{at}' is a transition a ListView plays for its rows")
                        } else {
                            format!("'{at}' is a transition a Row, a Column, a Flow or a Grid plays for the items it places, and a ListView for its rows")
                        };
                        self.d.error(eloc, m);
                    }
                } else if at != "transitions" {
                    self.d.error(eloc, "a Transition is written in a `transitions: [ ]` list");
                }
                f.elem_mut(e).attached_as = "animation".into();
            } else if view_slot {
                self.d.error(eloc, format!("'{at}' takes a Transition, not a {kind}"));
                let el = f.elem_mut(e);
                el.attached_as = "stateItem".into();
                el.pseudo = true;
            } else if at == "transitions" {
                self.d.error(eloc, format!("'transitions' takes Transition blocks, not a {kind}"));
                let el = f.elem_mut(e);
                el.attached_as = "stateItem".into();
                el.pseudo = true;
            } else if is_animation(&kind) {
                f.elem_mut(e).attached_as = "animation".into();
            } else if kind == "Behavior" {
                f.elem_mut(e).attached_as = "behavior".into();
            } else if kind == "State" {
                if at != "states" {
                    self.d.error(eloc, "a State is written in a `states: [ ]` list");
                }
                let el = f.elem_mut(e);
                el.attached_as = "states".into();
                el.pseudo = true;
            } else if at == "states" {
                self.d.error(eloc, format!("'states' takes State blocks, not a {kind}"));
                let el = f.elem_mut(e);
                el.attached_as = "stateItem".into();
                el.pseudo = true;
            } else if is_state_item(&kind) {
                if !parent.is_some_and(|p| f.elem(p).kind == "State") {
                    self.d.error(eloc, format!("a {kind} is written inside a State"));
                }
                let el = f.elem_mut(e);
                el.attached_as = "stateItem".into();
                el.pseudo = true;
            } else if kind == "StateGroup" {
                if parent.is_none() {
                    self.d.error(eloc, "a component cannot be a StateGroup; write one inside it");
                }
                f.elem_mut(e).pseudo = true;
            }
            // A Component is a template for the element it holds, compiled where its id is
            // used.
            else if kind == "Component" {
                if parent.is_none() {
                    self.d.error(eloc, "a component cannot be a Component; declare it as `Name : Base { }`");
                }
                let el = f.elem(e);
                let held = el.children.iter().filter(|&&ch| f.elem(ch).attached_as.is_empty()).count();
                if held != 1 {
                    self.d.error(eloc, "a Component holds exactly one element");
                }
                if el.id.is_empty() && el.attached_as.is_empty() {
                    self.d.error(eloc, "a Component is used by its id, as in delegate: card; give this one an id");
                }
                for a in &el.props {
                    self.d.error(a.loc, format!("a Component takes an id and the element it holds; '{}' is not something it has", a.name));
                }
                f.elem_mut(e).pseudo = true;
            }
            // Rows, not items. A ListModel is a member of the component and its ListElements
            // are what it starts with.
            else if kind == "SortFilterModel" {
                let el = f.elem(e);
                if parent.is_none() {
                    self.d.error(eloc, "a component cannot be a SortFilterModel; write one inside it");
                }
                if el.owning_repeat.is_some() {
                    self.d.error(eloc, "a SortFilterModel inside a repeated block would be one per copy; write it outside the block");
                }
                if el.id.is_empty() {
                    self.d.error(eloc, "a SortFilterModel needs an id, which is how a view names it");
                }
                if let Some(&ch) = el.children.first() {
                    self.d.error(f.elem(ch).loc, "a SortFilterModel holds no elements");
                }
                f.elem_mut(e).pseudo = true;
            } else if kind == "ObjectModel" {
                let el = f.elem(e);
                if parent.is_none() {
                    self.d.error(eloc, "a component cannot be an ObjectModel; write one inside it");
                }
                if el.owning_repeat.is_some() {
                    self.d.error(eloc, "an ObjectModel inside a repeated block would be one per copy; write it outside the block");
                }
                if el.id.is_empty() {
                    self.d.error(eloc, "an ObjectModel needs an id, which is how a view names it");
                }
                for a in &el.props {
                    self.d.error(a.loc, format!("an ObjectModel holds its items; '{}' is not something it takes", a.name));
                }
                for ch in el.children.clone() {
                    let cx = f.elem(ch);
                    if cx.repeat {
                        self.d.error(cx.loc, "an ObjectModel holds items, each one row; a block is not one");
                        continue;
                    }
                    if !cx.attached_as.is_empty() || is_pointer_handler(&cx.kind) {
                        continue;
                    }
                    let index = f.elem(e).object_items.len() as i32;
                    let cm = f.elem_mut(ch);
                    cm.attached_as = "objectItem".into();
                    cm.object_index = index;
                    f.elem_mut(e).object_items.push(ch);
                }
                f.elem_mut(e).pseudo = true;
            } else if kind == "TreeRows" {
                // Made from a TreeView's model; nothing else writes one.
                f.elem_mut(e).pseudo = true;
            } else if kind == "DelegateModel" {
                let el = f.elem(e);
                if parent.is_none() {
                    self.d.error(eloc, "a component cannot be a DelegateModel; write one inside it");
                }
                if el.owning_repeat.is_some() {
                    self.d.error(eloc, "a DelegateModel inside a repeated block would be one per copy; write it outside the block");
                }
                if el.id.is_empty() {
                    self.d.error(eloc, "a DelegateModel needs an id, which is how a view names it; or write it as the view's model: DelegateModel { }");
                }
                for &ch in &el.children {
                    if f.elem(ch).kind != "DelegateModelGroup" {
                        self.d.error(f.elem(ch).loc, "a DelegateModel holds its delegate and its groups, as in groups: [ DelegateModelGroup { name: \"selected\" } ]");
                    }
                }
                f.elem_mut(e).pseudo = true;
            } else if kind == "DelegateModelGroup" {
                if parent.is_none_or(|p| f.elem(p).kind != "DelegateModel") || at != "groups" {
                    self.d.error(eloc, "a DelegateModelGroup is one of a DelegateModel's groups, as in groups: [ DelegateModelGroup { name: \"selected\" } ]");
                } else {
                    self.delegate_group(f, parent.expect("checked"), e);
                }
                f.elem_mut(e).pseudo = true;
            } else if kind == "ListModel" || kind == "ListElement" {
                if parent.is_none() {
                    self.d.error(eloc, format!("a component cannot be a {kind}; write one inside it"));
                }
                // An INLINE model -- written as a view's `model:` -- is one per copy there,
                //  (dilc review pass 2, 2026-10-18); only a named one is
                // refused, since its id invites sharing. So is one in a Component used as a
                // delegate or a Loader's choice (dilc review 2026-10-19 S2-14).
                let mut from_template = false;
                let mut p = Some(e);
                while let Some(x) = p
                    && !from_template
                {
                    from_template = !f.elem(x).from_component.is_empty();
                    p = f.elem(x).parent;
                }
                let el = f.elem(e);
                let inline_model = el.made_id || from_template || parent.is_some_and(|p| delegate_view_kind(&f.elem(p).kind));
                if kind == "ListModel" && el.owning_repeat.is_some() && !inline_model {
                    self.d.error(eloc, "a ListModel inside a repeated block would be one per copy; write it outside the block");
                }
                if !at.is_empty() {
                    self.d.error(eloc, format!("'{at}' does not take a {kind}; a Repeater's model does, or one written with an id"));
                }
                f.elem_mut(e).pseudo = true;
            }
        }
    }

    /// Ids must be unique, since they become member names, and cannot be `parent`, which is
    /// how a binding names its enclosing element. An id is its block's. A block's elements
    /// -- a copy of a Component used in two places, say -- may reuse an id from outside it,
    /// which they then hide, but not one from their own block.
    fn check_ids(&mut self, f: &File, c: CompId) {
        let mut ids: BTreeMap<(String, Option<ElemId>), Loc> = BTreeMap::new();
        for e in self.info().elements.clone() {
            let el = f.elem(e);
            if el.id.is_empty() || in_template(f, e) {
                continue;
            }
            let key = (el.id.clone(), el.owning_repeat);
            if el.id == "parent" {
                self.d.error(el.loc, "'parent' is reserved and cannot be an id");
            } else if el.id == "Math" {
                self.d.error(el.loc, "'Math' is reserved and cannot be an id");
            } else {
                match ids.entry(key) {
                    std::collections::btree_map::Entry::Occupied(_) => self.d.error(el.loc, format!("duplicate id '{}'", el.id)),
                    std::collections::btree_map::Entry::Vacant(v) => {
                        v.insert(el.loc);
                    }
                }
            }

            // `property int box` beside `Rectangle { id: box }`: `box` read one or the other
            // depending on what was done with it, where it should read the element (dilc review
            // 2026-10-28).
            if !el.made_id
                && f.components[c.idx()].props.iter().any(|p| p.name == el.id && p.dotted.is_empty())
            {
                self.d.error(el.loc, format!("'{}' is both the id of this {} and a property of {}; rename one of them", el.id, el.kind, f.components[c.idx()].name));
            }
        }

        for r in self.info().repeats.clone() {
            let rx = f.elem(r);
            if rx.id.is_empty() {
                continue;
            }
            let key = (rx.id.clone(), rx.owning_repeat);
            if rx.id == "parent" || rx.id == "Math" {
                self.d.error(rx.loc, format!("'{}' is reserved and cannot be an id", rx.id));
            } else {
                match ids.entry(key) {
                    std::collections::btree_map::Entry::Occupied(_) => self.d.error(rx.loc, format!("duplicate id '{}'", rx.id)),
                    std::collections::btree_map::Entry::Vacant(v) => {
                        v.insert(rx.loc);
                    }
                }
            }
        }
    }

    /// A model<T> is what app code hands a component, and nothing else holds one: not a list,
    /// a callback's or a function's parameter, a return value, or an initial value written
    /// in the .dil.
    fn check_model_holders(&mut self, f: &File, c: CompId) {
        let comp = &f.components[c.idx()];
        for p in &comp.props {
            if p.is_alias {
                continue;
            }
            if p.ty.kind == TypeKind::List && holds_model(&p.ty) {
                self.d.error(p.loc, "a list cannot hold models; give each model a property of its own");
            }
            if matches!(p.ty.kind, TypeKind::Model | TypeKind::Table | TypeKind::Tree)
                && let Some(init) = p.init.as_deref()
            {
                let what = match p.ty.kind {
                    TypeKind::Table => "table",
                    TypeKind::Tree => "tree",
                    _ => "model",
                };
                self.d.error(init.loc, format!("a {what}<T> property starts empty and is given its model by C++, with set_{}(), or by `bind`", p.name));
            }
        }
        for k in &comp.callbacks {
            for pm in &k.params {
                if holds_model(&pm.ty) {
                    self.d.error(k.loc, "a signal cannot carry a model; pass the rows' index instead");
                }
            }
        }
        for fd in &comp.funcs {
            for pm in &fd.params {
                if holds_model(&pm.ty) {
                    self.d.error(fd.loc, "a function cannot take a model; read the property in its body");
                }
            }
            if holds_model(&fd.ret) {
                self.d.error(fd.loc, "a function cannot return a model");
            }
        }
    }

    /// The properties the element a block makes declares: plain values, each once, none of
    /// the element's own names.
    fn check_block_props(&mut self, f: &mut File, _c: CompId) {
        for e in self.info().elements.clone() {
            if f.elem(e).block_props.is_empty() {
                continue;
            }
            let mut names = BTreeSet::new();
            let k = kind_of(f, f.elem(e)).to_string();
            for bi in 0..f.elem(e).block_props.len() {
                let bp = &f.elem(e).block_props[bi];
                let loc = bp.loc;
                if bp.is_alias || bp.is_default || !bp.bind_native.is_empty() {
                    self.d.error(loc, "a property of the element a block makes is a plain value: no alias, default or bind");
                }
                if !names.insert(bp.name.clone()) {
                    self.d.error(loc, format!("duplicate property '{}'", bp.name));
                }
                let n = bp.name.clone();
                if find_spec(&k, &n).is_some() || matches!(n.as_str(), "x" | "y" | "width" | "height") || (bp.scope_elem.is_none() && instance_prop(f, f.elem(e), &n).is_some()) {
                    self.d.error(loc, format!("'{n}' is already a property of {}", written_kind(f.elem(e))));
                }
                let mut t = std::mem::take(&mut f.elem_mut(e).block_props[bi].ty);
                self.resolve(f, &mut t, loc);
                if holds_model(&t) {
                    self.d.error(loc, "a copy cannot hold a model; read the component's property");
                }
                f.elem_mut(e).block_props[bi].ty = t;
            }
        }
    }

    /// The slots. Slot 0 is the display scale and slot 1 the host bounds: every length
    /// reads the first, and every resolved rect depends on the second. Then the component's
    /// properties, one source per ScrollView for its scroll position, and finally the
    /// element bindings as they are checked.
    fn make_slots(&mut self, f: &mut File, c: CompId) {
        let ci = c.idx();
        {
            let info = self.info_mut();
            info.slots.push(Slot { index: 0, is_scale: true, geometry: true, ..Slot::default() });
            info.slots.push(Slot { index: 1, is_bounds: true, geometry: true, ..Slot::default() });
            info.bounds_slot = 1;
        }
        for pi in 0..f.components[ci].props.len() {
            if f.components[ci].props[pi].is_alias {
                continue; // no storage of its own, so nothing to keep dirty
            }
            let slots = self.info_slots();
            let index = slots.len() as i32;
            slots.push(Slot { index, is_prop: true, prop: Some(comp_prop(c, pi)), ..Slot::default() });
            f.components[ci].props[pi].slot = index;
        }

        // Each copy's own properties.
        for e in self.info().elements.clone() {
            for bi in 0..f.elem(e).block_props.len() {
                let slots = self.info_slots();
                let index = slots.len() as i32;
                slots.push(Slot { index, is_block_prop: true, prop: Some(super::members::block_prop(e, bi)), elem: Some(e), ..Slot::default() });
                f.elem_mut(e).block_props[bi].slot = index;
            }
        }

        // What a model holds changes without its property changing, so whatever reads its
        // rows or its count outside a delegate depends on a revision: polled for a model<T>,
        // which C++ changes, and written here for a ListModel, which only this component's
        // statements change.
        for pi in 0..f.components[ci].props.len() {
            let p = &f.components[ci].props[pi];
            if p.is_alias || !matches!(p.ty.kind, TypeKind::Model | TypeKind::Table | TypeKind::Tree) {
                continue;
            }
            let slots = self.info_slots();
            let index = slots.len() as i32;
            slots.push(Slot { index, is_model_rev: true, prop: Some(comp_prop(c, pi)), ..Slot::default() });
            f.components[ci].props[pi].rev_slot = index;
        }
        for e in self.info().elements.clone() {
            if f.elem(e).kind != "ListModel" || f.elem(e).row_struct.is_none() {
                continue;
            }
            let slots = self.info_slots();
            let index = slots.len() as i32;
            slots.push(Slot { index, is_model_rev: true, elem: Some(e), ..Slot::default() });
            f.elem_mut(e).list_rev_slot = index;
        }

        // A SortFilterModel's revision, and its source, sort and filter, each worked out as a
        // binding is; then, in a walk of their own, a TreeView's rows: their revision and
        // their source.
        for (kind, whats) in [("SortFilterModel", &b"msf"[..]), ("TreeRows", &b"m"[..])] {
            for e in self.info().elements.clone() {
                if f.elem(e).kind != kind {
                    continue;
                }
                let slots = self.info_slots();
                let rev = slots.len() as i32;
                slots.push(Slot { index: rev, is_model_rev: true, elem: Some(e), ..Slot::default() });
                f.elem_mut(e).list_rev_slot = rev;
                for (kk, &w) in whats.iter().enumerate() {
                    let slots = self.info_slots();
                    let index = slots.len() as i32;
                    slots.push(Slot { index, sf_what: w, elem: Some(e), ..Slot::default() });
                    f.elem_mut(e).sf_slot[kk] = index;
                }
            }
        }

        // A view over an ObjectModel, and the model it is over.
        for e in self.info().elements.clone() {
            let name = f.elem(e).object_model_name.clone();
            if name.is_empty() {
                continue;
            }
            let Some(om) = find_id(f, self.info(), &name, Some(e)) else { continue };
            if f.elem(om).kind != "ObjectModel" {
                continue;
            }
            let oloc = f.elem(e).object_model_loc;
            if f.elem(om).owning_repeat != f.elem(e).owning_repeat {
                self.d.error(oloc, format!("'{}' is outside this block; a view shows the ObjectModel written beside it", f.elem(om).id));
            } else if f.elem(om).object_view.is_some() {
                self.d.error(oloc, format!("'{}' is the model of another view already; an item is in one view at a time", f.elem(om).id));
            } else {
                f.elem_mut(e).object_model = Some(om);
                f.elem_mut(om).object_view = Some(e);
            }
        }

        // A table's syncView and providers, and the slot what the providers read feeds: when
        // it changes the table lays itself out again.
        for e in self.info().elements.clone() {
            if f.elem(e).instance_of.is_some() || !table_kind(&f.elem(e).kind) {
                continue;
            }
            let trn = f.elem(e).tree_rows_name.clone();
            if !trn.is_empty() {
                let t = find_id(f, self.info(), &trn, Some(e));
                f.elem_mut(e).tree_rows = t;
            }
            self.table_links(f, c, e);
            if f.elem(e).col_provider.is_some() || f.elem(e).row_provider.is_some() {
                let slots = self.info_slots();
                let index = slots.len() as i32;
                slots.push(Slot { index, sf_what: b'p', elem: Some(e), ..Slot::default() });
                f.elem_mut(e).provider_slot = index;
            }
        }
        for x in self.info().elements.clone() {
            let xe = f.elem(x);
            if xe.edit_delegate && !xe.owning_repeat.is_some_and(|r| f.elem(r).edit_elem == Some(x)) {
                self.d.error(xe.loc, "'TableView.editDelegate' belongs in a TableView's or a TreeView's delegate");
            }
        }

        // A DelegateModel's revision, its source, the group it shows, and the revision of
        // its groups, which every count follows.
        for e in self.info().elements.clone() {
            if f.elem(e).kind != "DelegateModel" {
                continue;
            }
            let slots = self.info_slots();
            let rev = slots.len() as i32;
            slots.push(Slot { index: rev, is_model_rev: true, elem: Some(e), ..Slot::default() });
            f.elem_mut(e).list_rev_slot = rev;
            for (k, &w) in b"mgr".iter().enumerate() {
                let slots = self.info_slots();
                let index = slots.len() as i32;
                slots.push(Slot { index, sf_what: w, elem: Some(e), ..Slot::default() });
                f.elem_mut(e).sf_slot[k] = index;
            }
            // rootIndex, after the source it picks a node of.
            let slots = self.info_slots();
            let index = slots.len() as i32;
            slots.push(Slot { index, sf_what: b'R', elem: Some(e), ..Slot::default() });
            f.elem_mut(e).dm_root_slot = index;
        }

        // What DIL creates into each container, and a source slot for each container whose
        // count or children something reads.
        self.creations(f, c);

        // With states, the state a handler last assigned is a source of its own; `state`
        // reads it beneath all of its `when`s. One per machine.
        for mi in 0..self.info().machines.len() {
            let info = self.info_mut();
            let index = info.slots.len() as i32;
            let name = info.machines[mi].prefix.clone();
            info.slots.push(Slot { index, is_state_set: true, machine: mi as i32, name, ..Slot::default() });
            info.machines[mi].set_slot = index;
            if info.machines[mi].prop == info.state_prop {
                info.state_set_slot = index;
            }
        }

        for e in self.info().elements.clone() {
            let k = kind_of(f, f.elem(e)).to_string();
            if k != "ScrollView" && !flick_kind(&k) {
                continue;
            }
            // An instance whose root scrolls keeps its scrolling to itself.
            if f.elem(e).instance_of.is_some() {
                continue;
            }
            let slots = self.info_slots();
            let index = slots.len() as i32;
            slots.push(Slot { index, is_scroll: true, elem: Some(e), ..Slot::default() });
            self.scroll_slot.insert(e, index);
        }

        // A positioner with add, move or populate transitions: where its children are shown
        // changes in every frame one of them is on its way.
        for e in self.info().elements.clone() {
            let el = f.elem(e);
            let any = el.children.iter().any(|&ch| f.elem(ch).view_role != 0);
            if !any || el.owning_repeat.is_some() {
                continue;
            }
            let slots = self.info_slots();
            let index = slots.len() as i32;
            slots.push(Slot { index, is_motion: true, geometry: true, elem: Some(e), ..Slot::default() });
            f.elem_mut(e).motion_slot = index;
        }

        // A repeated block has two sources of its own: the count, which decides how many
        // instances exist, and the loop variable each instance holds.
        for rep in self.info().repeats.clone() {
            // A view places its copies and its section labels itself: how many there are is
            // not the screen's geometry.
            let geometry = !f.elem(rep).in_view && !f.elem(rep).view_section;
            let slots = self.info_slots();
            let cnt = slots.len() as i32;
            slots.push(Slot { index: cnt, is_count: true, geometry, elem: Some(rep), ..Slot::default() });
            let idx = cnt + 1;
            slots.push(Slot { index: idx, is_index: true, geometry: true, elem: Some(rep), ..Slot::default() });
            let r = f.elem_mut(rep);
            r.repeat_count_slot = cnt;
            r.repeat_index_slot = idx;
        }

        // What each SortFilterModel follows, before a block reads one.
        for e in self.info().elements.clone() {
            match f.elem(e).kind.as_str() {
                "SortFilterModel" => self.sort_filter(f, c, e),
                "DelegateModel" => self.delegate_model(f, c, e),
                "TreeRows" => self.tree_rows(f, c, e),
                _ => {}
            }
        }
    }

    /// The range of each repeated block. Reading anything here changes how many instances
    /// exist, so it feeds the count slot.
    fn check_ranges(&mut self, f: &mut File, c: CompId) {
        self.fncheck.fns_ready = false;
        self.fncheck.deferred_calls.clear();
        for rep in self.info().repeats.clone() {
            self.fncheck.block_slot = f.elem(rep).repeat_count_slot;
            let parent = f.elem(rep).parent;
            let mut env = self.binding_env(c, parent);
            let tmp = env.slot.expect("a scratch slot");

            for which in 0..2 {
                let mut x = if which == 0 { f.elem_mut(rep).repeat_from.take() } else { f.elem_mut(rep).repeat_to.take() };
                if let Some(e) = x.as_deref_mut() {
                    let t = self.check(f, e, &mut env, Type::of(TypeKind::Int));
                    self.reject_percent(e);
                    if t.kind != TypeKind::Int && t.kind != TypeKind::Unknown {
                        self.d.error(e.loc, format!("a repeated block runs over ints, not {}", type_name(&t)));
                    }
                }
                if which == 0 {
                    f.elem_mut(rep).repeat_from = x;
                } else {
                    f.elem_mut(rep).repeat_to = x;
                }
            }
            if f.elem(rep).repeat_model.is_some() {
                self.model_of_block(f, rep, &mut env);
            }
            if let Some(mut a) = f.elem_mut(rep).repeat_active.take() {
                let t = self.check(f, &mut a, &mut env, Type::of(TypeKind::Bool));
                self.reject_percent(&a);
                if t.kind != TypeKind::Bool && t.kind != TypeKind::Unknown {
                    self.d.error(a.loc, format!("'active' is a bool, not {}", type_name(&t)));
                }
                f.elem_mut(rep).repeat_active = Some(a);
            }
            if f.elem(rep).repeat_cond.is_some() || f.elem(rep).if_chain {
                f.elem_mut(rep).model_kind = b'c';
            }
            if let Some(mut cnd) = f.elem_mut(rep).repeat_cond.take() {
                let t = self.check(f, &mut cnd, &mut env, Type::of(TypeKind::Bool));
                self.reject_percent(&cnd);
                if t.kind != TypeKind::Bool && t.kind != TypeKind::Unknown {
                    let at = f.elem(rep).repeat_model_loc;
                    self.d.error(at, format!("an if block's condition is a bool, not {}", type_name(&t)));
                }
                f.elem_mut(rep).repeat_cond = Some(cnd);
            }
            // A chain's branch holds when none before it does: it reads the branch before it,
            // whose count reads the one before that (a dependency per branch rather than
            // every earlier condition).
            if f.elem(rep).if_chain
                && f.elem(rep).branch > 0
                && let Some(prev) = chain_prev(f, rep)
            {
                let s = f.elem(prev).repeat_count_slot;
                self.slot_mut(tmp).deps.push(s);
            }

            let taken = self.scratch.take_sink(tmp);
            let cs = f.elem(rep).repeat_count_slot as usize;
            take_reads(&mut self.info_mut().slots[cs], taken);
        }
        self.fncheck.block_slot = -1;
    }

    /// A table's columns are fields of its rows.
    fn table_columns(&mut self, f: &mut File) {
        for e in self.info().elements.clone() {
            let el = f.elem(e);
            if el.instance_of.is_some() || (el.kind != "TableView" && el.kind != "TreeView") {
                continue;
            }
            let Some(blk) = el.children.iter().rev().copied().find(|&ch| f.elem(ch).in_view) else { continue };
            let rt = f.elem(blk).row_type.clone();
            let (kind, cloc) = (el.kind.clone(), el.table_columns_loc);
            if f.elem(blk).table_cells {
                if el.table_columns_given {
                    self.d.error(cloc, "a table<T>'s columns are its own; 'columns' names fields of a model's rows");
                }
            } else if rt.kind == TypeKind::Struct
                && let Some(st) = rt.st
            {
                let sd = struct_decl(f, st);
                if !el.table_columns_given {
                    let first = sd.fields.first().map_or("name", |x| x.name.as_str());
                    self.d.error(el.loc, format!("a {kind} over rows of {} names the fields its columns show, as in columns: [\"{first}\"]", rt.name));
                } else if el.table_column_names.is_empty() {
                    self.d.error(cloc, format!("a {kind} needs at least one column"));
                }
                let mut fields = Vec::new();
                for n in &el.table_column_names {
                    match sd.fields.iter().rposition(|x| x.name == *n) {
                        Some(at) => fields.push(at as i32),
                        None => self.d.error(cloc, format!("'{n}' is not a field of {}", rt.name)),
                    }
                }
                f.elem_mut(e).table_fields.extend(fields);
            } else if el.table_columns_given && rt.kind != TypeKind::Unknown {
                self.d.error(cloc, format!("'columns' names fields of the rows, and these rows are {}; a table of single values has one column", type_name(&rt)));
            }
        }
    }

    /// A Repeater's delegate that is a component with `required property string name` is
    /// given the row's `name`; `index` and `modelData` are given the same
    /// way. And a delegate's own `required property`: its value is read from the row. One
    /// left unfilled has nothing to fill it.
    fn required_from_rows(&mut self, f: &mut File) {
        let ident = |loc: Loc, n: &str| {
            let mut x = Expr::new(ExprKind::Ident, loc);
            x.text = n.into();
            x
        };
        let row_field = |f: &File, rep: ElemId, n: &str| {
            let rt = &f.elem(rep).row_type;
            rt.kind == TypeKind::Struct && rt.st.is_some_and(|st| find_field(struct_decl(f, st), n).is_some())
        };
        for e in self.info().elements.clone() {
            let el = f.elem(e);
            let (Some(ic), Some(rep)) = (el.instance_of, el.repeat_owner) else { continue };
            if !f.elem(rep).repeat_element {
                continue;
            }
            let mut add = Vec::new();
            for p in &f.components[ic.idx()].props {
                if !p.required || find_assignment(el, &p.name).is_some() {
                    continue;
                }
                let v = if p.name == "index" || p.name == "modelData" {
                    ident(el.loc, &p.name)
                } else if row_field(f, rep, &p.name) {
                    let mut v = Expr::new(ExprKind::Member, el.loc);
                    v.text = p.name.clone();
                    v.a.push(ident(el.loc, "model"));
                    v
                } else {
                    continue; // reported below as a required property left unset
                };
                add.push(Assignment { loc: el.loc, name: p.name.clone(), value: Some(Box::new(v)), ..Assignment::default() });
            }
            f.elem_mut(e).props.extend(add);
        }

        for e in self.info().elements.clone() {
            let Some(rep) = f.elem(e).repeat_owner else { continue };
            if !f.elem(rep).creatable.is_empty() {
                continue; // create() gives what a created one requires
            }
            let counted =f.elem(rep).repeat_element;
            for bi in 0..f.elem(e).block_props.len() {
                let bp = &f.elem(e).block_props[bi];
                if !bp.required || bp.init.is_some() {
                    continue;
                }
                let (name, loc) = (bp.name.clone(), bp.loc);
                let row = row_field(f, rep, &name);
                let init = if counted && (name == "index" || name == "modelData") {
                    ident(loc, &name)
                } else if counted && row {
                    let mut x = Expr::new(ExprKind::Member, loc);
                    x.text = name.clone();
                    x.a.push(ident(loc, "model"));
                    x
                } else {
                    self.d.error(
                        loc,
                        format!("'{name}' is required, and nothing fills it: a Repeater's delegate is given index, modelData and its model's roles by name; give it a value here instead"),
                    );
                    continue;
                };
                f.elem_mut(e).block_props[bi].init = Some(Box::new(init));
            }
        }
    }

    /// A table lays itself out again whenever what its providers read changes, and a
    /// SortFilterModel filters again whenever what its filter function reads changes.
    fn provider_and_filter_reads(&mut self, f: &File, c: CompId) {
        let ci = c.idx();
        for e in self.info().elements.clone() {
            let el = f.elem(e);
            if el.provider_slot < 0 {
                continue;
            }
            for fr in [el.col_provider, el.row_provider].into_iter().flatten() {
                let fi = fr.index as usize;
                if fi >= self.fns.len() {
                    continue;
                }
                let fname = &f.components[ci].funcs[fi].name;
                if !self.fns[fi].all_writes.is_empty() {
                    let m = format!("'{fname}' {}, so it cannot size a table; a provider only reads", self.fns[fi].all_writes);
                    self.d.error(el.loc, m);
                }
                let all = self.fns[fi].all.clone();
                merge(&mut self.info_mut().slots[el.provider_slot as usize], &all);
            }
        }
        for e in self.info().elements.clone() {
            let el = f.elem(e);
            let Some(fr) = el.sf_filter.filter(|_| el.kind == "SortFilterModel" && el.sf_slot[2] >= 0) else { continue };
            let fi = fr.index as usize;
            if fi >= self.fns.len() {
                continue;
            }
            if !self.fns[fi].all_writes.is_empty() {
                let m = format!("'{}' {}, so it cannot filter; a filter only reads", f.components[ci].funcs[fi].name, self.fns[fi].all_writes);
                self.d.error(el.loc, m);
            }
            let all = self.fns[fi].all.clone();
            merge(&mut self.info_mut().slots[el.sf_slot[2] as usize], &all);
        }
    }

    /// `property T p <=> <id>.w` whose w says nothing of its own; the property
    /// initialisers; what tells persisted copies apart; and a copy's own properties.
    fn check_inits(&mut self, f: &mut File, c: CompId) {
        let ci = c.idx();
        // `property T p <=> <id>.w` whose w says nothing of its own: p is given w's value
        // once, as the first recompute begins (the emitter's dil_linked_), so the read is
        // checked like a handler's -- it depends on nothing.
        for pi in 0..f.components[ci].props.len() {
            let p = &f.components[ci].props[pi];
            if p.twoway.is_none() || !p.twoway_first {
                continue;
            }
            let (pty, pname) = (p.ty.clone(), p.name.clone());
            let mut env = self.binding_env(c, None);
            let mut tw = f.components[ci].props[pi].twoway.take().expect("checked");
            let got = self.check_assign(f, &mut tw, &mut env, &pty);
            self.require_assignable(f, &got, &pty, tw.loc, &format!("property '{pname}'"));
            f.components[ci].props[pi].twoway = Some(tw);
        }

        // Property initialisers. Reads go into a temporary rather than straight into the
        // slot: reading a global creates a slot of its own, and a reference into info.slots
        // would not survive that.
        for pi in 0..f.components[ci].props.len() {
            if f.components[ci].props[pi].init.is_none() {
                continue;
            }
            let scope_elem = f.components[ci].props[pi].scope_elem;
            let mut env = self.binding_env(c, scope_elem); // one declared on a child is read where it was written
            let tmp = env.slot.expect("a scratch slot");
            let mut init = f.components[ci].props[pi].init.take().expect("checked");
            // A machine's `when` chain is out of the File while it is checked (D14):
            // what ident() compares a state's name against.
            let pr = comp_prop(c, pi);
            let mut ptrs = Vec::new();
            super::ident::chain_ptrs(&init, &mut ptrs);
            self.checking_chains.push((pr, ptrs));
            let pty = f.components[ci].props[pi].ty.clone();
            let got = self.check_assign(f, &mut init, &mut env, &pty);
            self.checking_chains.pop();
            // A watch's hidden property is typed by what it watches.
            let p = &mut f.components[ci].props[pi];
            if p.hidden && p.ty.kind == TypeKind::Unknown {
                p.ty = got.clone();
            }
            let (pty, pname) = (p.ty.clone(), p.name.clone());
            self.require_assignable(f, &got, &pty, init.loc, &format!("property '{pname}'"));
            self.reject_percent(&init);
            f.components[ci].props[pi].init = Some(init);

            let taken = self.scratch.take_sink(tmp);
            let slot = f.components[ci].props[pi].slot as usize;
            take_reads(&mut self.info_mut().slots[slot], taken);
        }

        // What tells persisted copies apart: persist(key: ...) as written, or the row's `key`
        // or `id`, or the copy's index.
        for e in self.info().elements.clone() {
            for bi in 0..f.elem(e).block_props.len() {
                if !f.elem(e).block_props[bi].persist {
                    continue;
                }
                if f.elem(e).block_props[bi].persist_by.is_none() {
                    // The row's key or id, read by the name the block gives its row (`model`
                    // in a Repeater). Without one the expression stays empty, and the emitter
                    // keys the copy by the block's identity and its whole chain of repeat
                    // indices (dilc review pass 2, 2026-10-18).
                    let blk = f.elem(e).owning_repeat;
                    let mut by = "";
                    if let Some(b) = blk
                        && f.elem(b).row_type.kind == TypeKind::Struct
                        && let Some(st) = f.elem(b).row_type.st
                    {
                        for fname in ["key", "id"] {
                            if by.is_empty() && find_field(struct_decl(f, st), fname).is_some() {
                                by = fname;
                            }
                        }
                    }
                    let row = blk.map_or_else(String::new, |b| if f.elem(b).repeat_element { "model".to_string() } else { f.elem(b).repeat_row.clone() });
                    if by.is_empty() || row.is_empty() {
                        continue;
                    }
                    let loc = f.elem(e).block_props[bi].loc;
                    let mut x = Expr::new(ExprKind::Member, loc);
                    x.text = by.into();
                    let mut m = Expr::new(ExprKind::Ident, loc);
                    m.text = row;
                    x.a.push(m);
                    let bp = &mut f.elem_mut(e).block_props[bi];
                    bp.persist_by = Some(Box::new(x));
                    bp.persist_by_made = true;
                }
                let at = f.elem(e).block_props[bi].scope_elem.or(Some(e));
                let mut env = self.binding_env(c, at);
                let mut pb = f.elem_mut(e).block_props[bi].persist_by.take().expect("set");
                let t = self.check(f, &mut pb, &mut env, Type::default());
                if !matches!(t.kind, TypeKind::Int | TypeKind::String | TypeKind::Enum | TypeKind::Unknown) {
                    self.d.error(pb.loc, format!("persist(key: ...) is an int or a string, written into the key; not {}", type_name(&t)));
                }
                f.elem_mut(e).block_props[bi].persist_by = Some(pb);
            }
        }

        // A copy's own properties, bound or plain, read where the copy is.
        for e in self.info().elements.clone() {
            for bi in 0..f.elem(e).block_props.len() {
                if f.elem(e).block_props[bi].init.is_none() {
                    continue;
                }
                let bp = &f.elem(e).block_props[bi];
                let at = bp.scope_elem.or(Some(e));
                let mut env = self.binding_env(c, at);
                let tmp = env.slot.expect("a scratch slot");
                // A required property is filled from the repeat's context, so its own name
                // must not shadow it there.
                env.self_prop = bp.required.then(|| super::members::block_prop(e, bi));
                let bty = bp.ty.clone();
                let mut init = f.elem_mut(e).block_props[bi].init.take().expect("checked");
                let got = self.check_assign(f, &mut init, &mut env, &bty);
                // A per-copy watch's hidden property is typed by what it watches, as the
                // component-level one above is.
                let bp = &mut f.elem_mut(e).block_props[bi];
                if bp.hidden && bp.ty.kind == TypeKind::Unknown {
                    bp.ty = got.clone();
                }
                let (bty, bname) = (bp.ty.clone(), bp.name.clone());
                self.require_assignable(f, &got, &bty, init.loc, &format!("property '{bname}'"));
                self.reject_percent(&init);
                f.elem_mut(e).block_props[bi].init = Some(init);
                let taken = self.scratch.take_sink(tmp);
                let slot = f.elem(e).block_props[bi].slot as usize;
                take_reads(&mut self.info_mut().slots[slot], taken);
            }
        }
    }

    /// Markup, now that every assignment has been read. Written as a literal it is parsed
    /// here and the element keeps the plain runtime class, so nothing links a parser; built
    /// while running, the element becomes a rich-text one, which parses it as `text`
    /// changes.
    fn markup(&mut self, f: &mut File) {
        for e in self.info().elements.clone() {
            let el = f.elem(e);
            let k = kind_of(f, el).to_string();
            if el.instance_of.is_some() || el.repeat || el.pseudo || (k != "Text" && k != "TextEdit") {
                continue;
            }
            let editor = k == "TextEdit";
            let mut text_at = None;
            let mut fmt = el.text_format;
            for (i, a) in el.props.iter().enumerate() {
                if a.name == "textFormat" && !a.literal.is_empty() {
                    fmt = a.literal.as_bytes()[0];
                } else if a.name == "text" {
                    text_at = Some(i);
                }
            }
            f.elem_mut(e).text_format = fmt;
            if fmt != b'r' && fmt != b'a' && fmt != b'm' {
                continue;
            }
            let v = text_at.and_then(|i| f.elem(e).props[i].value.as_deref());
            if let Some(v) = v.filter(|v| v.kind == ExprKind::StringLit) {
                let text = v.text.clone();
                if fmt == b'a' && !self.looks_like_markup(&text) {
                    continue; // AutoText, and nothing in it is markup
                }
                self.rich_literal(f, e, &text, fmt == b'm');
                f.elem_mut(e).rich_literal = true;
                // An editor is given its text by set_rich(): the literal as written would
                // replace the plain text it shows.
                if editor && let Some(k) = f.elem(e).props.iter().position(|a| a.name == "text") {
                    f.elem_mut(e).props.remove(k);
                }
            } else if editor {
                f.elem_mut(e).runtime_override = if fmt == b'm' { "dil::MarkdownTextEdit" } else { "dil::RichTextEdit" }.into();
            } else {
                f.elem_mut(e).runtime_override = if fmt == b'm' { "dil::MarkdownText" } else { "dil::RichText" }.into();
            }
        }
    }

    /// Which properties are derived, and what may be persisted; the rule (
    /// Q3) on what a handler's assignment may replace; and what is given through a handle.
    fn derived_and_persisted(&mut self, f: &mut File, c: CompId) {
        let ci = c.idx();
        for pi in 0..f.components[ci].props.len() {
            let p = &f.components[ci].props[pi];
            if p.is_alias || p.is_default {
                // Neither holds a value of its own, so there is nothing to save; an alias'
                // target may be persisted instead. A Settings' alias
                // saves what it aliases, through its getter and setter.
                if p.persist && !(p.is_alias && !p.persist_key.is_empty()) {
                    let what = if p.is_alias { "an alias" } else { "a default property" };
                    self.d.error(p.loc, format!("'{}' is {what}, which holds no value of its own to persist", p.name));
                }
                continue; // no slot of its own; what it points at has one
            }
            let slot = p.slot as usize;
            let s = &self.info().slots[slot];
            let derived = p.init.is_some() && (!s.deps.is_empty() || !s.geo_reads.is_empty());
            self.info_mut().slots[slot].derived = derived;
            f.components[ci].props[pi].derived = derived; // so a parent instantiating this knows too
            let p = &f.components[ci].props[pi];
            if derived && !p.bind_native.is_empty() {
                self.d.error(p.loc, format!("property '{}' cannot both be bound to C++ and computed from other values", p.name));
            }

            // `persist property`. It is restored from the settings store when the component
            // is built and written back whenever it moves, so it has to be a value the
            // component owns and that something outside could sensibly have written last
            // time.
            if !p.persist {
                continue;
            }
            if derived {
                self.d.error(p.loc, format!("'{}' is computed from other values, so a saved one would be overwritten on the first frame; persist a property the screen itself writes", p.name));
            } else if !p.bind_native.is_empty() {
                self.d.error(p.loc, format!("'{}' is bound to C++, which already owns its value; persist it there", p.name));
            } else if p.is_state {
                self.d.error(p.loc, "'state' is worked out from the states' own conditions and cannot be persisted; persist what those conditions read");
            } else if !persistable(f, &p.ty) {
                self.d.error(
                    p.loc,
                    format!("a {} cannot be persisted; DIL stores bool, int, real, string, color and enum settings, and structs and lists of those", type_name(&p.ty)),
                );
            } else if p.is_alias && matches!(p.ty.kind, TypeKind::List | TypeKind::Struct | TypeKind::Enum) {
                self.d.error(p.loc, format!("a {} is persisted as a property of its own; an alias keeps bool, int, real, string and color", type_name(&p.ty)));
            } else if let Some(pb) = p.persist_by.as_deref() {
                self.d.error(pb.loc, format!("persist(key: ...) tells the copies of a repeated block apart; '{}' is the component's own, under one key", p.name));
            }
        }
        for e in self.info().elements.clone() {
            for bi in 0..f.elem(e).block_props.len() {
                let bp = &f.elem(e).block_props[bi];
                let slot = bp.slot as usize;
                let s = &self.info().slots[slot];
                let derived = bp.init.is_some() && (!s.deps.is_empty() || !s.geo_reads.is_empty());
                self.info_mut().slots[slot].derived = derived;
                f.elem_mut(e).block_props[bi].derived = derived;
                let bp = &f.elem(e).block_props[bi];
                // One per copy: each under its own key,
                // "<Component>.<property>[<key>]", which persist_by works out.
                if bp.persist && derived {
                    self.d.error(bp.loc, format!("'{}' is computed from other values, so a saved one would be overwritten; persist a property the copy writes", bp.name));
                } else if bp.persist && !persistable(f, &bp.ty) {
                    self.d.error(
                        bp.loc,
                        format!("a {} cannot be persisted; DIL stores bool, int, real, string, color and enum settings, and structs and lists of those", type_name(&bp.ty)),
                    );
                }
            }
        }
        // The rule: a handler assigning a property that has a binding
        // replaces the binding, as a value given from outside does -- through the same setter
        // and the same one bool. What cannot take a value from outside cannot take one here
        // either: readonly, a state's, an animated one, a default or model list, one bound to
        // C++, a global's or a repeated block's.
        let replaceable = |s: &Sema, p: PropRef| {
            let own = matches!(p.owner, Owner::Comp(x) if x == c);
            let pd = super::members::prop_decl(f, p);
            if !own || pd.readonly || pd.is_state || pd.is_alias || pd.is_default || !pd.bind_native.is_empty() || pd.as_model {
                return false;
            }
            if s.info().overrides.iter().any(|o| o.prop == Some(p)) {
                return false;
            }
            !s.info().anims.iter().any(|a| a.prop == Some(p))
        };
        // An alias holds no value of its own (and has no slot): writing it is writing what it
        // names, through its setter.
        for (loc, p) in self.assigned.clone() {
            let pd = super::members::prop_decl(f, p);
            if !pd.is_alias && pd.slot >= 0 && self.info().slots[pd.slot as usize].derived && !replaceable(self, p) {
                self.d.error(loc, format!("'{}' is computed from other values and cannot be assigned", pd.name));
            }
        }
        for (loc, p) in self.given.clone() {
            let pd = super::members::prop_decl(f, p);
            if pd.derived {
                self.d.error(loc, format!("'{}' is computed from other values, so it cannot be given a value through a handle", pd.name));
            }
        }
    }

    /// One element's kind and shape (component()'s third walk over the elements).
    fn element_shape(&mut self, f: &mut File, c: CompId, e: ElemId) {
        super::component_shape::element_shape(self, f, c, e);
    }


    pub fn flatten(&mut self, f: &mut File, e: Option<ElemId>, parent: Option<ElemId>, out: &mut Vec<ElemId>, rep: Option<ElemId>) {
        let Some(e) = e else { return };
        if f.elem(e).repeat {
            if parent.is_some_and(|p| f.elem(p).instance_of.is_some()) {
                self.d.error(f.elem(e).loc, "a repeated block cannot be written straight inside an instance; put a layout around it");
                return;
            }
            let index = self.info().repeats.len() as i32;
            let el = f.elem_mut(e);
            el.parent = parent;
            el.owning_repeat = rep;
            el.repeat_index = index;
            self.info_mut().repeats.push(e);
            for ch in f.elem(e).children.clone() {
                f.elem_mut(ch).repeat_owner = Some(e);
                self.flatten(f, Some(ch), parent, out, Some(e));
            }
            return;
        }
        let el = f.elem_mut(e);
        el.parent = parent;
        el.owning_repeat = rep;
        out.push(e);
        if f.elem(e).kind == "Component" {
            return; // a template, compiled where it is used
        }
        for ch in f.elem(e).children.clone() {
            self.flatten(f, Some(ch), Some(e), out, rep);
        }
    }
}
