//! Key sequences and anchors as written (dil_sema.cpp 23106..23460): sequence_assignment(),
//! literal_sequence(), bound_sequence_spec(), sequence_item(), anchor_assignment(),
//! anchor_pick_spec(), anchor_choice(), anchor_resolve(), resolve_anchors(). (anchor_edge_index() is in
//! read_element.rs.)

use super::component::RawAnchor;
use super::element_tables::is_native_object;
use super::elements::{find_assignment, kind_of};
use super::lookup::find_id;
use super::read_element::anchor_edge_index;
use super::regexes::parse_combo;
use super::run::Sema;
use super::tables::kStandardKeys;
use super::{PropSpec, Sink, SpecRef};
use crate::ast::*;

const fn spec(name: &'static str, ty: TypeKind, geometry: bool, sink: Sink, field: &'static str, elem: TypeKind) -> PropSpec {
    PropSpec { name, ty, length: false, geometry, sink, field, elem, enum_type: None, native: None }
}

/// What a bound `sequence` / `sequences` is: a setter the Shortcut parses with, and a
/// getter read back as text().
static BOUND_SEQUENCE: [PropSpec; 2] = [
    spec("sequence", TypeKind::String, false, Sink::Accessor, "sequence_text()", TypeKind::Unknown),
    spec("sequences", TypeKind::List, false, Sink::Accessor, "sequence_list()", TypeKind::String),
];

/// The int an edge's AnchorPick takes: one per edge, an ordinary field write, which puts the
/// chosen line on the edge as it is written.
static ANCHOR_PICK: [PropSpec; 7] = [
    spec("anchors.left", TypeKind::Int, true, Sink::Field, "anchors->pick[0]", TypeKind::Unknown),
    spec("anchors.right", TypeKind::Int, true, Sink::Field, "anchors->pick[1]", TypeKind::Unknown),
    spec("anchors.horizontalCenter", TypeKind::Int, true, Sink::Field, "anchors->pick[2]", TypeKind::Unknown),
    spec("anchors.top", TypeKind::Int, true, Sink::Field, "anchors->pick[3]", TypeKind::Unknown),
    spec("anchors.bottom", TypeKind::Int, true, Sink::Field, "anchors->pick[4]", TypeKind::Unknown),
    spec("anchors.verticalCenter", TypeKind::Int, true, Sink::Field, "anchors->pick[5]", TypeKind::Unknown),
    spec("anchors.baseline", TypeKind::Int, true, Sink::Field, "anchors->pick[6]", TypeKind::Unknown),
];

const LINES: [(&str, u8); 7] = [("left", b'l'), ("right", b'r'), ("horizontalCenter", b'h'), ("top", b't'), ("bottom", b'b'), ("verticalCenter", b'v'), ("baseline", b'B')];

impl Sema<'_> {
    /// A Shortcut's `sequence` -- a string, or a StandardKey -- or its `sequences`, a list of
    /// them, read into "key:modifiers" words joined by ';', which the constructor turns into
    /// the Shortcut's combinations; and the other properties read literally through the same
    /// sink.
    pub fn sequence_assignment(&mut self, f: &mut File, c: CompId, e: ElemId, k: usize, spec: SpecRef) {
        let a = &f.elem(e).props[k];
        let v = a.value.as_deref().expect("checked").clone();
        let name = a.name.clone();
        let is_scope = |v: &Expr, scope: &str| v.kind == ExprKind::Member && v.a.len() == 1 && v.a[0].kind == ExprKind::Ident && v.a[0].text == scope;

        match spec.field {
            // Keys.priority: one of two words.
            "keys_priority" => {
                if is_scope(&v, "Keys") && (v.text == "BeforeItem" || v.text == "AfterItem") {
                    f.elem_mut(e).props[k].literal = v.text.clone();
                } else {
                    self.d.error(v.loc, "'Keys.priority' takes Keys.BeforeItem or Keys.AfterItem, written literally");
                }
                return;
            }
            // Keys.forwardTo: a list of elements' ids, resolved as KeyNavigation's are.
            "keys_forward_to" => {
                if v.kind != ExprKind::ListLit {
                    self.d.error(v.loc, "'Keys.forwardTo' takes a list of elements' ids written literally, as in [field, list]");
                    return;
                }
                for x in &v.a {
                    if let Some(t) = self.keynav_target(f, c, e, x, &name) {
                        f.elem_mut(e).props[k].ref_targets.push(t);
                    }
                }
                return;
            }
            // TreeView.expandKey: a field of the node's struct, checked when the tree's rows
            // are known (tree_rows).
            "expand_key" => {
                if v.kind != ExprKind::StringLit {
                    self.d.error(v.loc, "'expandKey' names a field of the tree's struct, written literally, as in expandKey: \"name\"");
                } else if f.elem(e).kind != "TreeView" {
                    self.d.error(v.loc, "'expandKey' belongs to a TreeView");
                } else {
                    f.elem_mut(e).props[k].literal = v.text.clone();
                }
                return;
            }
            // Shortcut.context: where the combination is heard.
            "context" => {
                if is_scope(&v, "Dil") && (v.text == "WindowShortcut" || v.text == "ApplicationShortcut") {
                    f.elem_mut(e).props[k].literal = v.text.clone();
                } else {
                    self.d.error(v.loc, "'context' takes Dil.WindowShortcut or Dil.ApplicationShortcut, written literally; DIL has no widget or item context");
                }
                return;
            }
            _ => {}
        }
        let a = &mut f.elem_mut(e).props[k];
        if spec.ty != TypeKind::List {
            self.sequence_item(a, &v);
            return;
        }
        if v.kind != ExprKind::ListLit {
            self.d.error(v.loc, "'sequences' takes a list of key sequences written literally, as in [\"Ctrl+S\", StandardKey.Save]");
            return;
        }
        for x in &v.a {
            self.sequence_item(a, x);
        }
    }

    /// A sequence rdilc reads now: a string or a StandardKey, or a list of them.
    pub fn literal_sequence(&self, v: &Expr) -> bool {
        let one = |x: &Expr| x.kind == ExprKind::StringLit || (x.kind == ExprKind::Member && x.a.len() == 1 && x.a[0].kind == ExprKind::Ident && x.a[0].text == "StandardKey");
        if v.kind != ExprKind::ListLit {
            return one(v);
        }
        v.a.iter().all(one)
    }

    pub fn bound_sequence_spec(&self, list: bool) -> SpecRef {
        &BOUND_SEQUENCE[list as usize]
    }

    /// One key sequence into the assignment's literal: "key:modifiers" per press, a
    /// sequence's presses joined by ',', sequences by ';'.
    pub fn sequence_item(&mut self, a: &mut Assignment, v: &Expr) {
        let add = |a: &mut Assignment, key: i32, mods: i32| {
            if !a.literal.is_empty() {
                a.literal.push(';');
            }
            a.literal += &format!("{key}:{mods}");
        };
        if v.kind == ExprKind::Member && v.a.len() == 1 && v.a[0].kind == ExprKind::Ident && v.a[0].text == "StandardKey" {
            if let Some(k) = kStandardKeys.iter().find(|k| k.name == v.text) {
                add(a, k.key1, k.mods1);
                if k.key2 != 0 {
                    add(a, k.key2, k.mods2);
                }
                return;
            }
            let list = kStandardKeys.iter().map(|k| k.name).collect::<Vec<_>>().join(", ");
            self.d.error(v.loc, format!("'StandardKey.{}' is not one DIL has; it has {list}", v.text));
            return;
        }
        if v.kind != ExprKind::StringLit {
            self.d.error(v.loc, "a key sequence is written literally: a string, as in \"Ctrl+S\", or a StandardKey, as in StandardKey.Save");
            return;
        }
        // Up to four presses, written written: "Ctrl+K, Ctrl+C". Each is
        // "key:modifiers", and a sequence's presses are joined by ','.
        let mut word = String::new();
        let mut presses = 0;
        let text = &v.text;
        let mut at = 0;
        while at <= text.len() {
            let next = text[at..].find(", ").map_or(text.len(), |p| p + at);
            let Some((key, mods)) = parse_combo(&text[at..next]) else {
                self.d.error(
                    v.loc,
                    format!(
                        "\"{text}\" is not a key combination: Ctrl, Shift, Alt or Meta joined by '+' to one key, as in \"Ctrl+Shift+S\", \"F5\" or \"Alt+Left\"; presses that follow one another are joined by \", \", as in \"Ctrl+K, Ctrl+C\""
                    ),
                );
                return;
            };
            if !word.is_empty() {
                word.push(',');
            }
            word += &format!("{key}:{mods}");
            presses += 1;
            at = next + 2;
        }
        if presses > 4 {
            self.d.error(v.loc, format!("\"{text}\" has {presses} key presses; a Shortcut takes at most four"));
            return;
        }
        if !a.literal.is_empty() {
            a.literal.push(';');
        }
        a.literal += &word;
    }

    pub fn anchor_assignment(&mut self, f: &mut File, c: CompId, e: ElemId, k: usize, spec: SpecRef) {
        let which = spec.field.as_bytes()[0];
        let a = &f.elem(e).props[k];
        let (name, aloc, v) = (a.name.clone(), a.loc, a.value.as_deref().expect("checked").clone());
        if let Some(mut ra) = self.anchor_resolve(f, c, e, &name, &v, which) {
            ra.loc = aloc;
            self.raw_anchors.entry(e).or_default().insert(which, ra);
        }
    }

    pub fn anchor_pick_spec(&self, edge: i32) -> Option<SpecRef> {
        ANCHOR_PICK.get(usize::try_from(edge).ok()?)
    }

    /// `anchors.left: wide ? parent.left : undefined`, `anchors.left: undefined`, and --
    /// `always` -- a handler's `anchors.left = ...`: an edge whose line is chosen while
    /// running. Each line the value can name joins the edge's choices, checked as a fixed one
    /// is, and the value becomes the int that numbers it (-1 for undefined). 0: not such a
    /// value (a plain line, which the fixed path takes); 1: done; 2: reported.
    #[allow(clippy::too_many_arguments)]
    pub fn anchor_choice(&mut self, f: &mut File, c: CompId, el: ElemId, name: &str, value: &mut Option<Box<Expr>>, which: u8, always: bool) -> i32 {
        let edge = anchor_edge_index(which);
        let Some(v) = value.as_deref_mut().filter(|_| edge >= 0) else { return 0 };
        let undef = v.kind == ExprKind::Ident && v.text == "undefined";
        if !always && v.kind != ExprKind::Ternary && !undef {
            return 0;
        }
        fn leaf(s: &mut Sema, f: &mut File, c: CompId, el: ElemId, name: &str, x: &mut Expr, which: u8, edge: usize) -> bool {
            if x.kind == ExprKind::Ternary {
                // Both arms, so an error in the second is not hidden behind one in the first.
                let first = leaf(s, f, c, el, name, &mut x.a[1], which, edge);
                let second = leaf(s, f, c, el, name, &mut x.a[2], which, edge);
                return first && second;
            }
            let mut idx = -1i64;
            if !(x.kind == ExprKind::Ident && x.text == "undefined") {
                let Some(ra) = s.anchor_resolve(f, c, el, name, x, which) else { return false };
                let ch = &mut f.elem_mut(el).anchor_choices[edge];
                idx = match ch.iter().position(|k| k.target == ra.target && k.line == ra.line) {
                    Some(k) => k as i64,
                    None => {
                        ch.push(AnchorEdge { target: ra.target, line: ra.line });
                        ch.len() as i64 - 1
                    }
                };
            }
            let mut n = Expr::new(ExprKind::Number, x.loc);
            n.num = idx as f64;
            n.is_int = true;
            *x = n;
            true
        }
        if !leaf(self, f, c, el, name, v, which, edge as usize) {
            return 2;
        }
        let x = f.elem_mut(el);
        x.anchor_dyn[edge as usize] = true;
        x.has_anchors = true;
        1
    }

    /// `parent.left`, `avatar.right` (or `parent` for fill and centerIn) as the line an edge
    /// `which` of `e` follows: checked, and None, said, when it is not one.
    pub fn anchor_resolve(&mut self, f: &mut File, c: CompId, e: ElemId, prop_name: &str, v: &Expr, which: u8) -> Option<RawAnchor> {
        let whole = which == b'F' || which == b'C';
        let (target_name, line_name) = if whole && v.kind == ExprKind::Ident {
            (v.text.clone(), String::new())
        } else if !whole && v.kind == ExprKind::Member && v.a[0].kind == ExprKind::Ident {
            (v.a[0].text.clone(), v.text.clone())
        } else {
            let m = if whole {
                format!("'{prop_name}' takes an element: parent, or a sibling's id")
            } else {
                format!("'{prop_name}' takes a line on another element, as in parent.left or avatar.right")
            };
            self.d.error(v.loc, m);
            return None;
        };

        let (cname, root) = (f.components[c.idx()].name.clone(), f.components[c.idx()].root.expect("a checked component's root"));
        let eparent = f.elem(e).parent;
        let t = if target_name == "parent" {
            match eparent {
                Some(p) => Some(p),
                None if e == root => Some(f.root_parent_marker()),
                None => None,
            }
        } else if target_name == cname || f.elem(root).has_id(&target_name) {
            Some(root)
        } else {
            find_id(f, self.info(), &target_name, Some(e))
        };
        let Some(t) = t else {
            self.d.error(v.loc, format!("no element with id '{target_name}'"));
            return None;
        };
        if t == e {
            self.d.error(v.loc, "an element cannot anchor to itself");
            return None;
        }
        let tx = f.elem(t);
        if Some(t) != eparent && tx.parent != eparent {
            self.d.error(v.loc, format!("anchors follow the parent or a sibling, and '{target_name}' is neither"));
            return None;
        }
        let tk = kind_of(f, tx);
        if tx.pseudo || matches!(tk, "Timer" | "Shortcut" | "Request" | "Query") || is_native_object(&tx.kind) {
            self.d.error(v.loc, format!("'{target_name}' is a {}, which has no geometry to anchor to", tx.kind));
            return None;
        }
        if Some(t) != eparent && tx.owning_repeat.is_some() && tx.owning_repeat != f.elem(e).owning_repeat {
            self.d.error(v.loc, format!("'{target_name}' is inside a repeated block, so there is no one of it to anchor to"));
            return None;
        }

        let mut line = 0;
        if !whole {
            let Some(&(_, l)) = LINES.iter().find(|ln| ln.0 == line_name) else {
                self.d.error(v.loc, format!("'{line_name}' is not an anchor line; the lines are left, right, horizontalCenter, top, bottom, verticalCenter and baseline"));
                return None;
            };
            line = l;
            let want_h = matches!(which, b'l' | b'r' | b'h');
            let got_h = matches!(line, b'l' | b'r' | b'h');
            if want_h != got_h {
                let w = if want_h { "horizontal line: left, right or horizontalCenter" } else { "vertical line: top, bottom, verticalCenter or baseline" };
                self.d.error(v.loc, format!("'{prop_name}' follows a {w}, not '{line_name}'"));
                return None;
            }
        }
        Some(RawAnchor { target: Some(t), line, loc: v.loc, name: prop_name.to_string() })
    }

    /// fill beats centerIn beats edges, and anchors beat x, y, width and height.
    /// Whatever loses is left out and named in a warning: the build goes on, as it would,
    /// but nobody is left wondering why a width they wrote does nothing. (dilc 23468)
    pub fn resolve_anchors(&mut self, f: &mut File) {
        // In the order the elements are written: the warnings below come out the same way
        // every run. (dilc's map is by address; ids are in the order elements were made.)
        let mut anchored: Vec<ElemId> = self.info().elements.iter().copied().filter(|e| self.raw_anchors.contains_key(e)).collect();
        for &e in self.raw_anchors.keys() {
            if !anchored.contains(&e) {
                anchored.push(e);
            }
        }
        for e in anchored {
            let raw = self.raw_anchors.get(&e).cloned().unwrap_or_default();
            let has = |k: u8| raw.contains_key(&k);
            let ignore = |s: &mut Sema, k: u8, why: &str| {
                if let Some(r) = raw.get(&k) {
                    s.d.warn(r.loc, format!("'{}' is ignored: {why}", r.name));
                }
            };
            let edge = |t: Option<ElemId>, line: u8| AnchorEdge { target: t, line };
            let take = |f: &mut File, i: usize, k: u8| {
                let r = &raw[&k];
                f.elem_mut(e).anchor[i] = edge(r.target, r.line);
            };
            if has(b'F') {
                let t = raw[&b'F'].target;
                let a = &mut f.elem_mut(e).anchor;
                a[0] = edge(t, b'l');
                a[1] = edge(t, b'r');
                a[3] = edge(t, b't');
                a[4] = edge(t, b'b');
                for k in *b"ClrhtbvB" {
                    ignore(self, k, "anchors.fill decides every edge");
                }
            } else if has(b'C') {
                let t = raw[&b'C'].target;
                let a = &mut f.elem_mut(e).anchor;
                a[2] = edge(t, b'h');
                a[5] = edge(t, b'v');
                for k in *b"lrhtbvB" {
                    ignore(self, k, "anchors.centerIn decides both centres");
                }
            } else {
                if has(b'l') {
                    take(f, 0, b'l');
                }
                if has(b'r') {
                    take(f, 1, b'r');
                }
                if has(b'h') {
                    if has(b'l') && has(b'r') {
                        ignore(self, b'h', "anchors.left and anchors.right already place it");
                    } else {
                        take(f, 2, b'h');
                    }
                }
                if has(b't') {
                    take(f, 3, b't');
                }
                if has(b'b') {
                    take(f, 4, b'b');
                }
                if has(b'v') {
                    if has(b't') && has(b'b') {
                        ignore(self, b'v', "anchors.top and anchors.bottom already place it");
                    } else {
                        take(f, 5, b'v');
                    }
                }
                if has(b'B') {
                    if has(b't') || has(b'b') || has(b'v') {
                        ignore(self, b'B', "a baseline anchor cannot be combined with top, bottom or verticalCenter");
                    } else {
                        take(f, 6, b'B');
                    }
                }
            }

            let x = f.elem(e);
            let nh = x.anchor[..3].iter().filter(|a| a.target.is_some()).count();
            let nv = x.anchor[3..].iter().filter(|a| a.target.is_some()).count();
            let mut overridden = |prop: &str, why: &str| {
                if let Some(a) = find_assignment(x, prop)
                    && a.value.is_some()
                {
                    self.d.warn(a.loc, format!("'{prop}' is ignored: {why}"));
                }
            };
            if nh > 0 {
                overridden("x", "anchors place it horizontally");
            }
            if nv > 0 {
                overridden("y", "anchors place it vertically");
            }
            if nh >= 2 {
                overridden("width", "its horizontal anchors decide it");
            }
            if nv >= 2 {
                overridden("height", "its vertical anchors decide it");
            }
        }
        let fixed = |f: &File, e: ElemId| f.elem(e).anchor.to_vec();
        self.anchor_cycles(f, &fixed, "");
    }
}
