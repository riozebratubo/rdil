//! A component that is another component: `Name : Dialog { }` (dilc's dil_inherit.cpp).
//!
//! The base's declarations and tree are merged into the derived component, so the rest of
//! the compiler sees an ordinary one. Both trees live in the compile's element arena
//! (parser::parse_into), which is passed beside the two components.

use crate::ast::*;
use crate::diag::Diags;
use crate::sema::element_tables::{element_spec, runtime_class};
use crate::sema::same_field;
use std::collections::{BTreeMap, BTreeSet};

type Arena = Vec<Element>;

fn named(e: &Element, id: &str) -> bool {
    e.id == id || e.id_aliases.iter().any(|a| a == id)
}

fn find_by_id(a: &Arena, e: ElemId, id: &str) -> Option<ElemId> {
    if !id.is_empty() && named(&a[e.idx()], id) {
        return Some(e);
    }
    a[e.idx()].children.iter().find_map(|&ch| find_by_id(a, ch, id))
}

/// Every id written in a tree, with the element that has it.
fn collect_ids(a: &Arena, e: ElemId, out: &mut Vec<(String, ElemId)>) {
    let el = &a[e.idx()];
    if !el.id.is_empty() {
        out.push((el.id.clone(), e));
    }
    for al in &el.id_aliases {
        out.push((al.clone(), e));
    }
    for &ch in &el.children {
        collect_ids(a, ch, out);
    }
}

fn mark_from_base(a: &mut Arena, e: ElemId) {
    a[e.idx()].from_base = true;
    for ch in a[e.idx()].children.clone() {
        mark_from_base(a, ch);
    }
}

fn has_id_below(a: &Arena, e: ElemId) -> bool {
    !a[e.idx()].id.is_empty() || a[e.idx()].children.iter().any(|&ch| has_id_below(a, ch))
}

/// What belongs to the component rather than to a place in it: it goes on the root.
fn non_visual(k: &str) -> bool {
    matches!(k, "Timer" | "Connections" | "Binding" | "Shortcut" | "Behavior" | "Transition" | "Component" | "ListModel" | "Request" | "Query")
        || (k.len() > 9 && k.ends_with("Animation"))
}

fn has_return(b: &Block) -> bool {
    b.iter().any(|s| s.kind == StmtKind::Return || has_return(&s.body) || has_return(&s.else_body))
}

/// What a handler does, taken out of it as the parts of a merged one: itself, or the parts it
/// already is. `sees`: what its body calls the event's parameters.
fn take_parts(h: &mut Handler, sees: Vec<String>) -> Vec<Stmt> {
    let stmts = std::mem::take(&mut h.body.stmts);
    if h.merged {
        return stmts;
    }
    let mut part = Stmt::new(StmtKind::Block, stmts.first().map_or(h.loc, |s| s.loc));
    part.handler_part = true;
    part.handler_params = sees;
    part.is_native = h.is_native;
    part.native = std::mem::take(&mut h.native);
    part.native_line = h.native_line;
    part.body = stmts;
    vec![part]
}

fn find_prop(c: &Component, n: &str) -> Option<usize> {
    c.props.iter().position(|p| p.name == n || (!p.dotted.is_empty() && p.dotted == n))
}

fn find_slot<'c>(c: &'c Component, n: &str) -> Option<&'c SlotDecl> {
    c.slots.iter().find(|s| s.name == n)
}

/// `header: Item { }` on the derived root: what the slot held gives way, except what has
/// an id, which the base's own code may still read -- that stays where it is, hidden.
fn fill_slot(a: &mut Arena, holder: ElemId, fill: ElemId) {
    let mut kept = Vec::new();
    for ch in a[holder.idx()].children.clone() {
        if !has_id_below(a, ch) {
            continue;
        }
        // What draws nothing -- a HoverHandler on the holder, a Timer -- has no `visible` to
        // take, and goes on working for the holder as it did: ComboBox's rowHover made
        // `delegate:` on a component based on one "'HoverHandler' has no property 'visible'"
        // (dilc review 2027-01-01).
        let kind = a[ch.idx()].kind.clone();
        if runtime_class(&kind).is_some() && element_spec(&kind, "visible").is_none() {
            kept.push(ch);
            continue;
        }
        let loc = a[ch.idx()].loc;
        let mut v = Expr::new(ExprKind::BoolLit, loc);
        v.bval = false;
        let c = &mut a[ch.idx()];
        c.props.retain(|p| p.name != "visible");
        c.props.push(Assignment::new(loc, "visible", Some(Box::new(v))));
        kept.push(ch);
    }
    // the given element goes first: a holder that is a StackLayout shows its first child
    {
        let f = &mut a[fill.idx()];
        f.slot_name.clear();
        f.attached_as.clear();
    }
    let h = &mut a[holder.idx()];
    h.children.clear();
    h.children.push(fill);
    h.children.extend(kept);
}

/// Every read of the name `from` in an expression or a block, renamed `to`.
fn rename_ident(e: &mut Expr, from: &str, to: &str) {
    if e.kind == ExprKind::Ident && e.text == from {
        e.text = to.into();
    }
    if e.kind == ExprKind::Call && e.qual == from && e.object.as_ref().is_some_and(|o| o.kind == ExprKind::Ident) {
        e.qual = to.into();
    }
    if let Some(o) = &mut e.object {
        rename_ident(o, from, to);
    }
    for x in &mut e.a {
        rename_ident(x, from, to);
    }
    for p in &mut e.parts {
        if let Some(x) = &mut p.expr {
            rename_ident(x, from, to);
        }
    }
    if let Some(b) = &e.block {
        rename_ident_block(&mut b.borrow_mut().stmts, from, to);
    }
}

fn rename_ident_block(b: &mut Block, from: &str, to: &str) {
    for s in b {
        for x in [&mut s.target, &mut s.value, &mut s.end].into_iter().flatten() {
            rename_ident(x, from, to);
        }
        rename_ident_block(&mut s.body, from, to);
        rename_ident_block(&mut s.else_body, from, to);
    }
}

/// A derived handler's statements, re-read under the merged handler's parameter names in
/// one pass that knows scopes. `env` maps each name visible here to what it is called in
/// the merged handler.
#[derive(Default)]
struct ParamRenamer {
    /// the merged parameters' names, and every name used
    taken: BTreeSet<String>,
    serial: i32,
    /// the merged handler's parameter names
    params: BTreeSet<String>,
}

impl ParamRenamer {
    fn fresh(&mut self, n: &str) -> String {
        loop {
            self.serial += 1;
            let c = format!("{n}_{}", self.serial);
            if self.taken.insert(c.clone()) {
                return c;
            }
        }
    }

    fn names_in(e: &Expr, out: &mut BTreeSet<String>) {
        if e.kind == ExprKind::Ident {
            out.insert(e.text.clone());
        }
        if let Some(o) = &e.object {
            Self::names_in(o, out);
        }
        for x in &e.a {
            Self::names_in(x, out);
        }
        for p in &e.parts {
            if let Some(x) = &p.expr {
                Self::names_in(x, out);
            }
        }
        if let Some(b) = &e.block {
            Self::names_in_block(&b.borrow().stmts, out);
        }
    }

    fn names_in_block(b: &Block, out: &mut BTreeSet<String>) {
        for s in b {
            if !s.name.is_empty() {
                out.insert(s.name.clone());
            }
            for x in [&s.target, &s.value, &s.end].into_iter().flatten() {
                Self::names_in(x, out);
            }
            Self::names_in_block(&s.body, out);
            Self::names_in_block(&s.else_body, out);
        }
    }

    fn expr(&mut self, e: &mut Expr, env: &BTreeMap<String, String>) {
        if e.kind == ExprKind::Ident
            && let Some(t) = env.get(&e.text)
        {
            e.text = t.clone();
        }
        if e.kind == ExprKind::Call
            && e.object.as_ref().is_some_and(|o| o.kind == ExprKind::Ident)
            && let Some(t) = env.get(&e.qual)
        {
            e.qual = t.clone();
        }
        if let Some(o) = &mut e.object {
            self.expr(o, env);
        }
        for x in &mut e.a {
            self.expr(x, env);
        }
        for p in &mut e.parts {
            if let Some(x) = &mut p.expr {
                self.expr(x, env);
            }
        }
        if let Some(b) = &e.block {
            self.block(&mut b.borrow_mut().stmts, env.clone());
        }
    }

    /// A local declared under `n`: itself, unless a merged parameter is called that.
    fn declare(&mut self, n: &str) -> String {
        if self.params.contains(n) { self.fresh(n) } else { n.to_string() }
    }

    fn block(&mut self, b: &mut Block, mut env: BTreeMap<String, String>) {
        for s in b {
            match s.kind {
                StmtKind::Let => {
                    // its value reads what was visible before it
                    if let Some(v) = &mut s.value {
                        self.expr(v, &env);
                    }
                    let to = self.declare(&s.name);
                    env.insert(s.name.clone(), to.clone());
                    s.name = to;
                }
                StmtKind::For => {
                    if let Some(v) = &mut s.value {
                        self.expr(v, &env);
                    }
                    if let Some(v) = &mut s.end {
                        self.expr(v, &env);
                    }
                    let mut inner = env.clone();
                    if !s.name.is_empty() {
                        let to = self.declare(&s.name);
                        inner.insert(s.name.clone(), to.clone());
                        s.name = to;
                    }
                    self.block(&mut s.body, inner);
                }
                _ => {
                    for x in [&mut s.target, &mut s.value, &mut s.end].into_iter().flatten() {
                        self.expr(x, &env);
                    }
                    self.block(&mut s.body, env.clone());
                    self.block(&mut s.else_body, env.clone());
                }
            }
        }
    }
}

fn rename_params(body: &mut Block, mine: &[String], base: &[String]) {
    let mut r = ParamRenamer::default();
    let mut env = BTreeMap::new();
    let mut any = false;
    for (m, b) in mine.iter().zip(base) {
        if m.is_empty() || b.is_empty() {
            continue;
        }
        env.insert(m.clone(), b.clone());
        any = any || m != b;
    }
    if !any {
        return;
    }
    r.params = base.iter().cloned().collect();
    r.taken = r.params.clone();
    ParamRenamer::names_in_block(body, &mut r.taken);
    r.block(body, env);
}

/// The same through an element written as a delegate: its values, handlers and what it
/// holds -- not into a repeated block of its own, whose `index` is its own.
fn rename_in_element(a: &mut Arena, e: ElemId, from: &str, to: &str) {
    {
        let el = &mut a[e.idx()];
        for x in &mut el.props {
            if let Some(v) = &mut x.value {
                rename_ident(v, from, to);
            }
        }
        for h in &mut el.handlers {
            if !h.param_names.iter().any(|p| p == from) {
                rename_ident_block(&mut h.body.stmts, from, to);
            }
        }
        for p in &mut el.block_props {
            if let Some(v) = &mut p.init {
                rename_ident(v, from, to);
            }
        }
        for st in &mut el.states {
            if let Some(w) = &mut st.when {
                rename_ident(w, from, to);
            }
            for ch in &mut st.changes {
                if let Some(v) = &mut ch.value {
                    rename_ident(v, from, to);
                }
            }
        }
    }
    for ch in a[e.idx()].children.clone() {
        if !a[ch.idx()].repeat {
            rename_in_element(a, ch, from, to);
        }
    }
}

/// The repeated block (a range, `for i in 0..n`) that `target` is the element of, inside
/// `root`, or None.
fn range_block_of(a: &Arena, root: ElemId, target: ElemId, block: Option<ElemId>) -> Option<ElemId> {
    if root == target {
        return block;
    }
    let r = &a[root.idx()];
    let inner = if r.repeat && r.kind == "for" && !r.repeat_var.is_empty() && r.repeat_model.is_none() { Some(root) } else { block };
    r.children.iter().find_map(|&ch| range_block_of(a, ch, target, inner))
}

/// An element property of `kind` named `x`: the same field under either spelling as `y`.
fn same_spelling(kind: &str, x: &str, y: &str) -> bool {
    if x == y {
        return true;
    }
    match (element_spec(kind, y), element_spec(kind, x)) {
        (Some(ys), Some(xs)) => same_field(ys, xs),
        _ => false,
    }
}

/// Merges `b`, the component `d` is based on, into `d`. False after saying why.
pub fn inherit(d: &mut Component, b: &mut Component, structs: &BTreeSet<String>, diags: &mut Diags, a: &mut Arena) -> bool {
    let mut ok = true;
    macro_rules! err {
        ($l:expr, $m:expr $(,)?) => {{
            diags.error($l, $m);
            ok = false;
        }};
    }
    let (Some(dr), Some(br)) = (d.root, b.root) else { return true };

    // ---- what the two declare ----
    for p in &d.props {
        if find_prop(b, &p.name).is_some() {
            err!(p.loc, format!("property '{}' is already declared by {}, which '{}' is based on", p.name, b.name, d.name));
        }
    }
    for k in &d.callbacks {
        if b.callbacks.iter().any(|o| o.name == k.name) {
            err!(k.loc, format!("signal '{}' is already declared by {}", k.name, b.name));
        }
    }
    // a function of the base's name: an error, unless it says `override` -- then it must
    // be called the same way, and the base's is dropped below
    for f in &d.funcs {
        let base_fn = b.funcs.iter().rfind(|o| o.name == f.name);
        if !f.is_override {
            if base_fn.is_some() {
                err!(f.loc, format!("function '{}' is already declared by {}; write 'override function {}' to replace it", f.name, b.name, f.name));
            }
            continue;
        }
        let Some(base_fn) = base_fn else {
            err!(f.loc, format!("'override function {}': {} has no function of that name", f.name, b.name));
            continue;
        };
        if base_fn.replaceable {
            err!(
                                f.loc,
                format!("'{}' is a property function of {}: give it a body as a value ('{}: function(...) {{ }}'), not an override", f.name, b.name, f.name),
            );
            continue;
        }
        let mut same = f.params.len() == base_fn.params.len();
        for (x, y) in f.params.iter().zip(&base_fn.params) {
            same = same && ((x.inferred && y.inferred) || (!x.inferred && !y.inferred && x.ty == y.ty));
        }
        if same && f.ret_declared != base_fn.ret_declared {
            same = false;
        }
        if same && f.ret_declared && f.ret != base_fn.ret {
            same = false;
        }
        if !same {
            err!(
                                f.loc,
                format!("'override function {}' is not called as {}'s {} is: the parameters' types and the return type must be the same", f.name, b.name, f.name),
            );
        }
    }
    for s in &d.slots {
        if find_slot(b, &s.name).is_some() {
            err!(s.loc, format!("slot '{}' is already declared by {}", s.name, b.name));
        }
    }
    for i in &d.consts {
        if b.consts.iter().any(|o| o.name == i.name) {
            err!(i.loc, format!("constant '{}' is already declared by {}", i.name, b.name));
        }
    }
    if !ok {
        return false;
    }

    // what the base wrote is the base's: its names were checked in its own file
    for p in &mut b.props {
        p.from_base = true;
    }
    for f in &mut b.funcs {
        f.from_base = true;
    }
    for k in &mut b.callbacks {
        k.from_base = true;
    }
    mark_from_base(a, br);
    for x in &mut a[br.idx()].props {
        x.from_derived = false; // the base's own derived values are the base's now
    }

    // ---- ids: the two trees become one ----
    let (mut bids, mut dids) = (Vec::new(), Vec::new());
    collect_ids(a, br, &mut bids);
    collect_ids(a, dr, &mut dids);
    for di in &dids {
        for bi in &bids {
            if bi.0 == di.0 && bi.1 != br {
                err!(a[di.1.idx()].loc, format!("id '{}' is also used inside {}, which '{}' is based on; rename yours", di.0, b.name, d.name));
            }
        }
    }
    for bi in &bids {
        if bi.1 == br {
            for di in &dids {
                if di.1 != dr && di.0 == bi.0 {
                    err!(a[di.1.idx()].loc, format!("id '{}' is the name {} gives its own root; rename yours", di.0, b.name));
                }
            }
        }
    }
    if !ok {
        return false;
    }

    // the root has both names, the derived one first
    let (did, daliases) = (a[dr.idx()].id.clone(), a[dr.idx()].id_aliases.clone());
    {
        let brr = &mut a[br.idx()];
        if !did.is_empty() && did != brr.id {
            if !brr.id.is_empty() {
                let old = brr.id.clone();
                brr.id_aliases.push(old);
            }
            brr.id = did.clone();
        }
        brr.id_aliases.extend(daliases);
    }

    // ---- the root's own values ----
    // where the base puts what is written inside an instance of it
    let mut content = None;
    for p in &b.props {
        if p.is_default && p.is_alias && p.alias_prop == "children" {
            content = find_by_id(a, br, &p.alias_obj);
        }
    }
    let content = content.unwrap_or(br);

    let mut given: Vec<ElemId> = Vec::new(); // written on the root as elements
    let mut given_slot: Vec<String> = Vec::new();

    let dprops = std::mem::take(&mut a[dr.idx()].props);
    for mut x in dprops {
        x.from_derived = true; // the user's own, wherever it lands
        // `contentItem: Text { }`
        if let Some(v) = &x.value
            && v.kind == ExprKind::StructLit
            && find_slot(b, &x.name).is_some()
            && !structs.contains(&v.text)
        {
            let el = element_from_literal(&mut x, diags);
            let id = a.len();
            a.push(el);
            given.push(ElemId(id as u32));
            given_slot.push(x.name.clone());
            continue;
        }

        if let Some(pi) = find_prop(b, &x.name) {
            let p = &mut b.props[pi];
            if p.readonly {
                err!(x.loc, format!("property '{}' is readonly in {}", x.name, b.name));
                continue;
            }
            if p.is_alias {
                // the alias is the element inside it: the value goes there
                let Some(target) = find_by_id(a, br, &p.alias_obj) else {
                    err!(x.loc, format!("'{}' cannot be given a value here: it stands for {}.{}; write a binding", x.name, p.alias_obj, p.alias_prop));
                    continue;
                };
                x.name = p.alias_prop.clone();
                // either spelling of the field, as for the root's below
                let kind = a[target.idx()].kind.clone();
                let t = &mut a[target.idx()];
                match t.props.iter().position(|tp| same_spelling(&kind, &tp.name, &x.name)) {
                    Some(i) => t.props[i] = x,
                    None => t.props.push(x),
                }
                continue;
            }
            // `page <=> me.shown` on the derived root is the base's property linked both
            // ways: what the base gave it gives way
            if x.twoway {
                p.twoway = x.value.take();
                p.init = None;
            } else {
                p.init = x.value.take();
            }
            p.bind_native.clear();
            // given here, for everything that uses the derived component
            p.required = false;
            continue;
        }

        // an element property of the root: the base's own value, if it has one, gives way
        // -- under either spelling
        let kind = a[br.idx()].kind.clone();
        let brr = &mut a[br.idx()];
        match brr.props.iter().position(|tp| same_spelling(&kind, &tp.name, &x.name)) {
            Some(i) => brr.props[i] = x,
            None => brr.props.push(x),
        }
    }

    // ---- handlers ----
    let dhandlers = std::mem::take(&mut a[dr.idx()].handlers);
    for mut h in dhandlers {
        h.from_derived = true;
        let Some(si) = a[br.idx()].handlers.iter().rposition(|t| t.name == h.name) else {
            a[br.idx()].handlers.push(h);
            continue;
        };
        let same_native = a[br.idx()].handlers[si].is_native;
        let same_returns = has_return(&a[br.idx()].handlers[si].body.stmts);
        // `textFromValue: function(value) { ... }` is what the component answers with, not
        // something that happened: there is one.
        if (h.function_value || a[br.idx()].handlers[si].function_value) && (same_native || h.is_native || same_returns) {
            err!(
                h.loc,
                format!("'{}' is also given by {}, and a function given as a value cannot be run after another that is native C++ or returns; give it in one of the two", h.name, b.name),
            );
            continue;
        }
        let (base_sees, mut mine_sees);
        // one handler takes one parameter list: the derived's statements read the
        // signal's values under the names the merged handler gives them
        {
            // the signal's own names, when it is a component's signal
            let mut declared: Vec<String> = Vec::new();
            if h.name.len() > 2 {
                let mut sig = h.name[2..].to_string();
                sig[..1].make_ascii_lowercase();
                for c in [&*b, &*d] {
                    for k in &c.callbacks {
                        if k.name == sig && declared.is_empty() {
                            declared.extend(k.params.iter().map(|pm| pm.name.clone()));
                        }
                    }
                }
            }
            let same = &mut a[br.idx()].handlers[si];
            let base_names = if same.has_param_list { same.param_names.clone() } else { declared.clone() };
            let mine = if h.has_param_list { h.param_names.clone() } else { declared.clone() };
            (base_sees, mine_sees) = (base_names.clone(), mine.clone());
            if !same.has_param_list && h.has_param_list && declared.is_empty() {
                // a built-in signal whose names the base did not write: the derived's list
                // is the merged handler's
                same.has_param_list = true;
                same.param_names = h.param_names.clone();
            } else if !h.is_native {
                // (native code keeps its names: the emitter hands it the values under them)
                rename_params(&mut h.body.stmts, &mine, &base_names);
                if !base_names.is_empty() {
                    mine_sees = base_names;
                }
            }
        }
        // each a body of its own, with its own variables and its own `return`: the base's,
        // then the derived's. As the component goes away it is the other way round, as
        // destructors run: the derived's still finds what it is based on whole.
        let same = &mut a[br.idx()].handlers[si];
        // (native code that names none sees the signal's own as Rust spells them)
        let rust = |h: &Handler, sees: Vec<String>| if h.is_native && !h.has_param_list { sees.iter().map(|n| crate::emit::snake(n).trim_start_matches("r#").to_string()).collect() } else { sees };
        let (base_sees, mine_sees) = (rust(same, base_sees), rust(&h, mine_sees));
        let (mut first, mut then) = (take_parts(same, base_sees), take_parts(&mut h, mine_sees));
        if h.name == "Component.onDestruction" {
            std::mem::swap(&mut first, &mut then);
        }
        first.append(&mut then);
        same.body.stmts = first;
        same.merged = true;
        same.is_native = false;
    }

    // ---- what is written inside ----
    let dchildren = std::mem::take(&mut a[dr.idx()].children);
    for ch in dchildren {
        let c = &a[ch.idx()];
        let slot = if !c.slot_name.is_empty() { c.slot_name.clone() } else { c.attached_as.clone() };
        if !slot.is_empty() && find_slot(b, &slot).is_some() {
            given.push(ch);
            given_slot.push(slot);
            continue;
        }
        // `ScrollBar.vertical: ...` and the like belong to the root itself
        if !c.attached_as.is_empty() || non_visual(&c.kind) {
            a[br.idx()].children.push(ch);
            continue;
        }
        a[content.idx()].children.push(ch);
    }

    for i in 0..given.len() {
        // one slot given twice kept only the last in silence
        if (0..i).any(|k| given_slot[k] == given_slot[i]) {
            err!(a[given[i].idx()].loc, format!("slot '{}' is given twice; give it one element", given_slot[i]));
            continue;
        }
        let holder = find_slot(b, &given_slot[i]).and_then(|s| find_by_id(a, br, &s.holder));
        let Some(holder) = holder else {
            err!(a[given[i].idx()].loc, format!("slot '{}' of {} has no holder", given_slot[i], b.name));
            continue;
        };
        // a slot inside the base's repeated block reads `index` as an instance's delegate
        // does: the block's own variable, under the base's name for it
        if let Some(blk) = range_block_of(a, br, holder, None) {
            let rv = a[blk.idx()].repeat_var.clone();
            if rv != "index" {
                rename_in_element(a, given[i], "index", &rv);
            }
            // `slot delegate: rowHolder clicked pick`: the element's clicked runs pick(i)
            if let Some(sd) = find_slot(b, &given_slot[i])
                && !sd.click_fn.is_empty()
            {
                let gl = a[given[i].idx()].loc;
                let mut call = Expr::new(ExprKind::Call, gl);
                call.text = sd.click_fn.clone();
                let mut arg = Expr::new(ExprKind::Ident, gl);
                arg.text = rv.clone();
                call.a.push(arg);
                let mut st = Stmt::new(StmtKind::Expr, gl);
                st.value = Some(Box::new(call));
                let g = &mut a[given[i].idx()];
                let on = match g.handlers.iter().rposition(|h| h.name == "onClicked" && !h.is_native) {
                    Some(k) => k,
                    None => {
                        g.handlers.push(Handler::new(gl, "onClicked"));
                        g.handlers.len() - 1
                    }
                };
                // After what the handler does, whatever that is: its statements are a part
                // of their own, so a `return` in them leaves them and the row is still
                // picked -- as an instance's delegate, whose pick is connected apart, always
                // was (dilc review 2027-01-01: `if (...) return` left the row unpicked).
                let h = &mut g.handlers[on];
                if !h.merged && !h.body.stmts.is_empty() {
                    let sees = if h.has_param_list { h.param_names.clone() } else { Vec::new() };
                    h.body.stmts = take_parts(h, sees);
                    h.merged = true;
                }
                h.body.stmts.push(st);
            }
        }
        fill_slot(a, holder, given[i]);
    }

    // ---- states and animation ----
    if a[dr.idx()].has_states {
        if a[br.idx()].has_states {
            err!(a[dr.idx()].states_loc, format!("'{}' writes states, and so does {}; a component has one set", d.name, b.name));
        } else {
            let states = std::mem::take(&mut a[dr.idx()].states);
            let (sl, qs) = (a[dr.idx()].states_loc, a[dr.idx()].element_states);
            let brr = &mut a[br.idx()];
            brr.states = states;
            brr.has_states = true;
            brr.states_loc = sl;
            brr.element_states = qs;
        }
    }
    let anims = std::mem::take(&mut a[dr.idx()].animates);
    a[br.idx()].animates.extend(anims);

    if !ok {
        return false;
    }

    // ---- the merged component ----
    // the base's declarations, then the derived's; a default property the derived
    // declares wins
    let derived_default = d.props.iter().any(|p| p.is_default);
    let mut props = std::mem::take(&mut b.props);
    if derived_default {
        // the base's own `default property alias x: holder.children` has said all it had
        // to, and goes
        props.retain(|p| !(p.is_default && p.is_alias && p.alias_prop == "children"));
        for p in &mut props {
            p.is_default = false;
        }
    }
    props.append(&mut d.props);
    d.props = props;

    let mut callbacks = std::mem::take(&mut b.callbacks);
    callbacks.append(&mut d.callbacks);
    d.callbacks = callbacks;

    // the base's functions, less the ones the derived overrides
    let mut funcs: Vec<FuncDecl> =
        std::mem::take(&mut b.funcs).into_iter().filter(|o| !d.funcs.iter().any(|f| f.is_override && f.name == o.name)).collect();
    for mut f in std::mem::take(&mut d.funcs) {
        // once merged it is an ordinary function
        f.is_override = false;
        funcs.push(f);
    }
    d.funcs = funcs;

    let mut slots = std::mem::take(&mut b.slots);
    slots.append(&mut d.slots);
    d.slots = slots;

    let mut consts = std::mem::take(&mut b.consts);
    consts.append(&mut d.consts);
    d.consts = consts;

    let mut ancestors = b.ancestors.clone();
    ancestors.push(b.name.clone());
    ancestors.append(&mut d.ancestors);
    d.ancestors = ancestors;

    d.base = b.base.clone();
    let did_empty = a[dr.idx()].id.is_empty();
    let brr = &mut a[br.idx()];
    brr.loc = d.loc;
    brr.from_base = did_empty; // the root carries the derived one's id
    brr.derived_root = true; // ...and what the derived wrote on it is marked from_derived
    d.root = b.root.take();
    true
}
