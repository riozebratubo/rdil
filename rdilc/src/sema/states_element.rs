//! `states: [ State { } ]` (dil_sema.cpp 20160..20660): state_element(),
//! split_dots(), holds_repeat(), collect_states(), element_state(), property_changes(),
//! free_child(), anchor_changes(), parent_change(), state_script(). They are turned into
//! what DIL's `states [ ]` block says, so both forms are one thing from here on.

use super::did_you_mean::did_you_mean;
use super::element_tables::is_native_object;
use super::elements::{element_name, is_free, kind_of, written_kind};
use super::lookup::find_id;
use super::run::Sema;
use crate::ast::*;
use crate::diag::Loc;

pub fn split_dots(s: &str) -> Vec<String> {
    s.split('.').map(str::to_string).collect()
}

pub fn holds_repeat(f: &File, e: ElemId) -> bool {
    f.elem(e).children.iter().any(|&c| f.elem(c).repeat)
}

impl Sema<'_> {
    /// The element a state names: an id, or the component by its name.
    pub fn state_element(&self, f: &File, c: CompId, n: &str) -> Option<ElemId> {
        let comp = &f.components[c.idx()];
        if let Some(root) = comp.root
            && (n == comp.name || f.elem(root).has_id(n))
        {
            return Some(root);
        }
        find_id(f, self.info(), n, None)
    }

    pub fn collect_states(&mut self, f: &mut File, c: CompId) {
        let root = f.components[c.idx()].root;
        let is_element_state = |f: &File, ch: ElemId| f.elem(ch).kind == "State" && f.elem(ch).attached_as == "states";
        for owner in self.info().elements.clone() {
            let ox = f.elem(owner);
            if Some(owner) != root && ox.kind != "StateGroup" {
                for &ch in &ox.children {
                    if is_element_state(f, ch) {
                        self.d.error(f.elem(ch).loc, "states belong to the component's root element, or to a StateGroup");
                    }
                }
                continue;
            }
            if !ox.children.iter().any(|&ch| is_element_state(f, ch)) {
                continue;
            }
            // In a repeated block each copy would need a state machine of its own: said once,
            // here, and nothing of the states is read after (dilc review 2026-10-19 I7).
            if ox.owning_repeat.is_some() {
                self.d.error(
                    ox.loc,
                    "states on an element inside a repeated block are not supported: a state changes one element, and there is one of it per copy; bind the properties to the condition instead, as in color: index % 2 ? \"red\" : \"gray\"",
                );
                continue;
            }
            if ox.has_states {
                let m = format!("{} writes its states both as `states [ ]` and as `states: [ State {{ }} ]`; use one", f.components[c.idx()].name);
                self.d.error(ox.states_loc, m);
                continue;
            }
            let x = f.elem_mut(owner);
            x.has_states = true;
            x.element_states = true;
            x.states_loc = x.loc;
            for ch in f.elem(owner).children.clone() {
                if is_element_state(f, ch) {
                    let st = self.element_state(f, c, ch);
                    f.elem_mut(owner).states.push(st);
                }
            }
        }
    }

    fn element_state(&mut self, f: &mut File, c: CompId, el: ElemId) -> StateDecl {
        let mut st = StateDecl { loc: f.elem(el).loc, ..StateDecl::default() };
        let mut named = false;
        for k in 0..f.elem(el).props.len() {
            let a = &mut f.elem_mut(el).props[k];
            let Some(v) = a.value.as_deref() else { continue };
            match a.name.as_str() {
                "name" => {
                    named = true;
                    if v.kind != ExprKind::StringLit {
                        let loc = v.loc;
                        self.d.error(loc, "a State's name is a string, as in name: \"open\"");
                    } else {
                        st.name = v.text.clone();
                        st.loc = a.loc;
                    }
                }
                "when" => {
                    st.when = a.value.take();
                    st.has_when = true;
                }
                "extend" => {
                    if v.kind != ExprKind::StringLit {
                        let loc = v.loc;
                        self.d.error(loc, "a State's extend names a state, as in extend: \"lit\"");
                    } else {
                        st.extends = v.text.clone();
                        st.extends_loc = a.loc;
                    }
                }
                _ => {
                    let loc = a.loc;
                    self.d.error(loc, "a State has name, when and extend; what it changes goes inside it, as in PropertyChanges { target: band; width: 240 }");
                }
            }
        }
        let x = f.elem(el);
        if !named {
            self.d.error(x.loc, "a State needs a name, as in name: \"open\"");
        }
        for h in &x.handlers {
            self.d.error(h.loc, "a State has no handlers; a StateChangeScript inside it runs statements as the state is entered");
        }
        for ch in x.children.clone() {
            match f.elem(ch).kind.as_str() {
                "PropertyChanges" => self.property_changes(f, c, ch, &mut st),
                "AnchorChanges" => self.anchor_changes(f, c, ch, &mut st),
                "ParentChange" => self.parent_change(f, c, ch, &mut st),
                "StateChangeScript" => self.state_script(f, ch, &mut st),
                k => {
                    let m = format!("a State holds PropertyChanges, AnchorChanges, ParentChange and StateChangeScript, not a {k}");
                    self.d.error(f.elem(ch).loc, m);
                }
            }
            let cx = f.elem(ch);
            for &g in &cx.children {
                self.d.error(f.elem(g).loc, format!("a {} holds no elements", cx.kind));
            }
        }
        st
    }

    fn property_changes(&mut self, f: &mut File, c: CompId, el: ElemId, st: &mut StateDecl) {
        let mut target = String::new();
        let (mut restore, mut expl) = (true, false);
        for a in &f.elem(el).props {
            let Some(v) = a.value.as_deref() else { continue };
            if a.name == "target" {
                if v.kind != ExprKind::Ident || v.text == "parent" {
                    self.d.error(v.loc, "a PropertyChanges' target is an element's id, as in target: band");
                } else if self.state_element(f, c, &v.text).is_none() {
                    let m = format!("no element with id '{}'{}", v.text, did_you_mean(&v.text, &self.id_candidates(f)));
                    self.d.error(v.loc, m);
                } else {
                    target = v.text.clone();
                }
            } else if a.name == "restoreEntryValues" || a.name == "explicit" {
                if v.kind != ExprKind::BoolLit {
                    self.d.error(v.loc, format!("'{}' is true or false, written literally", a.name));
                } else if a.name == "explicit" {
                    expl = v.bval;
                } else {
                    restore = v.bval;
                }
            }
        }
        let mut any = false;
        for k in 0..f.elem(el).props.len() {
            let a = &f.elem(el).props[k];
            if a.value.is_none() || matches!(a.name.as_str(), "target" | "restoreEntryValues" | "explicit") {
                continue;
            }
            let mut ch = StateChange::new(a.loc);
            if !target.is_empty() {
                ch.path.push(target.clone());
            }
            ch.path.extend(split_dots(&a.name));
            if target.is_empty() && ch.path.len() >= 2 && self.state_element(f, c, &ch.path[0]).is_none() {
                self.d.error(a.loc, format!("'{}' needs a target: write target: <id> in this PropertyChanges, or name the element, as in band.{}", a.name, a.name));
                continue;
            }
            ch.value = f.elem_mut(el).props[k].value.take();
            ch.restore = restore;
            ch.expl = expl;
            st.changes.push(ch);
            any = true;
        }
        let x = f.elem(el);
        if !any {
            self.d.error(x.loc, "this PropertyChanges changes nothing; write what it changes, as in target: band; width: 240");
        }
        for h in &x.handlers {
            self.d.error(h.loc, "a PropertyChanges has no handlers");
        }
    }

    /// An element a state can move, or anchor: placed by x and y in a plain container, and
    /// one of a kind, not inside a repeated block.
    fn free_child(&mut self, f: &File, t: ElemId, loc: Loc, what: &str) -> bool {
        let tx = f.elem(t);
        if tx.pseudo || tx.is_handler || !tx.attached_as.is_empty() || tx.repeat {
            self.d.error(loc, format!("'{}' is a {}, which {what} cannot change", element_name(tx), written_kind(tx)));
            return false;
        }
        if tx.owning_repeat.is_some() {
            self.d.error(loc, format!("'{}' is inside a repeated block, and there is one of it per copy; {what} changes one element", element_name(tx)));
            return false;
        }
        let Some(p) = tx.parent else {
            self.d.error(loc, format!("the component's root is placed by whatever holds it, so {what} cannot change it here"));
            return false;
        };
        let px = f.elem(p);
        if px.instance_of.is_some() || !is_free(kind_of(f, px)) {
            self.d.error(
                loc,
                format!("'{}' is placed by its {}; {what} changes a child of an Item, a Rectangle, a MouseArea or a Flickable", element_name(tx), written_kind(px)),
            );
            return false;
        }
        true
    }

    fn anchor_changes(&mut self, f: &mut File, c: CompId, el: ElemId, st: &mut StateDecl) {
        let (mut target, mut named) = (None, false);
        for a in &f.elem(el).props {
            if a.name != "target" {
                continue;
            }
            let Some(v) = a.value.as_deref() else { continue };
            named = true;
            if v.kind == ExprKind::Ident && v.text != "parent" {
                target = self.state_element(f, c, &v.text);
            }
            if target.is_none() {
                self.d.error(v.loc, "an AnchorChanges' target is an element's id, as in target: tag");
            }
        }
        let eloc = f.elem(el).loc;
        if !named {
            self.d.error(eloc, "an AnchorChanges needs a target, as in target: tag");
        }
        let Some(target) = target else { return };
        if !self.free_child(f, target, eloc, "an AnchorChanges") {
            return;
        }
        const EDGES: [(&str, i32); 7] = [
            ("anchors.left", 0),
            ("anchors.right", 1),
            ("anchors.horizontalCenter", 2),
            ("anchors.top", 3),
            ("anchors.bottom", 4),
            ("anchors.verticalCenter", 5),
            ("anchors.baseline", 6),
        ];
        const LINES: [(&str, u8); 7] = [("left", b'l'), ("right", b'r'), ("horizontalCenter", b'h'), ("top", b't'), ("bottom", b'b'), ("verticalCenter", b'v'), ("baseline", b'B')];
        let tparent = f.elem(target).parent;
        let mut any = false;
        for a in &f.elem(el).props {
            let Some(v) = a.value.as_deref().filter(|_| a.name != "target") else { continue };
            let Some(&(_, edge)) = EDGES.iter().find(|k| k.0 == a.name) else {
                if a.name == "anchors.fill" || a.name == "anchors.centerIn" {
                    self.d.error(a.loc, format!("an AnchorChanges changes edges and centres; '{}' is not one of them", a.name));
                } else {
                    self.d.error(a.loc, "an AnchorChanges changes anchors.left, right, horizontalCenter, top, bottom, verticalCenter and baseline; margins change with PropertyChanges");
                }
                continue;
            };
            any = true;
            let mut ac = AnchorChangeDecl { loc: a.loc, target: Some(target), edge, ..AnchorChangeDecl::default() };
            if v.kind == ExprKind::Ident && v.text == "undefined" {
                st.anchors.push(ac);
                continue;
            }
            if v.kind != ExprKind::Member || v.a.is_empty() || v.a[0].kind != ExprKind::Ident {
                self.d.error(v.loc, format!("'{}' takes a line on another element, as in parent.right, or undefined", a.name));
                continue;
            }
            let on = &v.a[0].text;
            let to = if on == "parent" { tparent } else { self.state_element(f, c, on) };
            let Some(to) = to else {
                self.d.error(v.loc, format!("no element with id '{on}'"));
                continue;
            };
            if to == target {
                self.d.error(v.loc, "an element cannot anchor to itself");
                continue;
            }
            let tx = f.elem(to);
            if Some(to) != tparent && tx.parent != tparent {
                self.d.error(v.loc, format!("anchors follow the parent or a sibling, and '{on}' is neither"));
                continue;
            }
            let tk = kind_of(f, tx);
            if tx.pseudo
                || tx.is_handler
                || !tx.attached_as.is_empty()
                || matches!(tk, "Timer" | "Shortcut" | "Request" | "Query")
                || is_native_object(&tx.kind)
                || (Some(to) != tparent && tx.owning_repeat.is_some())
            {
                self.d.error(v.loc, format!("'{on}' has no one place to anchor to"));
                continue;
            }
            let Some(&(_, line)) = LINES.iter().find(|l| l.0 == v.text) else {
                self.d.error(v.loc, format!("'{}' is not an anchor line; the lines are left, right, horizontalCenter, top, bottom, verticalCenter and baseline", v.text));
                continue;
            };
            let want_h = edge < 3;
            let got_h = matches!(line, b'l' | b'r' | b'h');
            if want_h != got_h {
                let which = if want_h { "horizontal line: left, right or horizontalCenter" } else { "vertical line: top, bottom, verticalCenter or baseline" };
                self.d.error(v.loc, format!("'{}' follows a {which}, not '{}'", a.name, v.text));
                continue;
            }
            ac.to = Some(to);
            ac.line = line;
            st.anchors.push(ac);
        }
        if !any {
            self.d.error(eloc, "this AnchorChanges changes nothing; write the edges it changes, as in anchors.right: parent.right");
        }
    }

    fn parent_change(&mut self, f: &mut File, c: CompId, el: ElemId, st: &mut StateDecl) {
        let (mut tname, mut pname) = (String::new(), String::new());
        let mut ploc = f.elem(el).loc;
        for a in &f.elem(el).props {
            let Some(v) = a.value.as_deref() else { continue };
            if a.name == "target" || a.name == "parent" {
                if v.kind != ExprKind::Ident || v.text == "parent" {
                    self.d.error(v.loc, format!("a ParentChange's {} is an element's id", a.name));
                    continue;
                }
                if a.name == "target" {
                    tname = v.text.clone();
                } else {
                    pname = v.text.clone();
                    ploc = v.loc;
                }
            } else if !matches!(a.name.as_str(), "x" | "y" | "width" | "height" | "rotation" | "scale") {
                self.d.error(a.loc, "a ParentChange has target, parent, x, y, width, height, rotation and scale");
            }
        }
        let eloc = f.elem(el).loc;
        if tname.is_empty() || pname.is_empty() {
            self.d.error(eloc, "a ParentChange needs a target and a parent, as in target: card; parent: dock");
            return;
        }
        let target = self.state_element(f, c, &tname);
        let parent = self.state_element(f, c, &pname);
        let (Some(target), Some(parent)) = (target, parent) else {
            let missing = if target.is_some() { &pname } else { &tname };
            self.d.error(eloc, format!("no element with id '{missing}'"));
            return;
        };
        if !self.free_child(f, target, eloc, "a ParentChange") {
            return;
        }
        let tp = f.elem(target).parent.expect("free_child checked");
        if holds_repeat(f, tp) {
            self.d.error(eloc, format!("'{}' holds a repeated block, which rebuilds its children; a ParentChange cannot take one out of it", element_name(f.elem(tp))));
            return;
        }
        let px = f.elem(parent);
        if px.pseudo || px.is_handler || !px.attached_as.is_empty() || px.instance_of.is_some() || !is_free(kind_of(f, px)) || px.owning_repeat.is_some() || holds_repeat(f, parent) {
            self.d.error(
                ploc,
                format!("'{pname}' is a {}; a ParentChange moves an element into an Item, a Rectangle, a MouseArea or a Flickable, as it moves it out of one", written_kind(px)),
            );
            return;
        }
        let mut up = Some(parent);
        while let Some(u) = up {
            if u == target {
                self.d.error(ploc, format!("'{pname}' is inside '{tname}', which cannot hold itself"));
                return;
            }
            up = f.elem(u).parent;
        }
        st.parents.push(ParentChangeDecl { loc: eloc, target: Some(target), parent: Some(parent) });

        let (mut has_x, mut has_y) = (false, false);
        for k in 0..f.elem(el).props.len() {
            let a = &mut f.elem_mut(el).props[k];
            if a.value.is_none() || a.name == "target" || a.name == "parent" {
                continue;
            }
            let mut ch = StateChange::new(a.loc);
            ch.path = vec![tname.clone(), a.name.clone()];
            ch.value = a.value.take();
            has_x = has_x || a.name == "x";
            has_y = has_y || a.name == "y";
            st.changes.push(ch);
        }
        // Where it is not told to go, it stays where it is on the screen.
        for (axis, has) in [(b'x', has_x), (b'y', has_y)] {
            if has {
                continue;
            }
            let mut k = StateChange::new(eloc);
            k.path = vec![tname.clone(), (axis as char).to_string()];
            k.keep = axis;
            k.keep_parent = Some(parent);
            st.changes.push(k);
        }
    }

    fn state_script(&mut self, f: &mut File, el: ElemId, st: &mut StateDecl) {
        let x = f.elem(el);
        let mut sc = StateScriptDecl { loc: x.loc, ..StateScriptDecl::default() };
        for a in &x.props {
            let Some(v) = a.value.as_deref() else { continue };
            if a.name == "name" && v.kind == ExprKind::StringLit {
                sc.name = v.text.clone();
            } else {
                self.d.error(a.loc, if a.name == "name" { "a StateChangeScript's name is a string" } else { "a StateChangeScript has name and script" });
            }
        }
        // (the last handler called `script`, as dilc's loop keeps it)
        if let Some(i) = x.handlers.iter().rposition(|h| h.name == "script") {
            sc.handler = Some(HandlerRef { elem: el, index: i as u32 });
        }
        if sc.handler.is_none() {
            self.d.error(x.loc, "a StateChangeScript needs a script, as in script: { opened += 1 }");
        } else {
            st.scripts.push(sc);
        }
    }
}

