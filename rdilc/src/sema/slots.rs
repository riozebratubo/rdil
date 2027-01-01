//! Slots and the style's defaults (dil_sema.cpp 7930..7944 and 9412..9802):
//! text_field_like(), slot_values(), footer_positions(), footer_bars(), based_on(),
//! theme_scroll_bars(), theme_texts(), resolve_fed_blocks(), check_slots(), bar_buttons(),
//! bar_labels().

use super::element_tables::{find_spec, runtime_class, takes_transform};
use super::elements::{is_container, kind_of, written_kind};
use super::lookup::find_id;
use super::lower::{bump_id_generation, declares_overlay, file_component};
use super::run::Sema;
use crate::ast::*;
use std::collections::BTreeSet;

/// `Theme.<name>` at `loc`.
pub(super) fn theme_read(loc: crate::diag::Loc, name: &str) -> Expr {
    let mut v = Expr::new(ExprKind::Member, loc);
    v.text = name.into();
    let mut base = Expr::new(ExprKind::Ident, loc);
    base.text = "Theme".into();
    v.a.push(base);
    v
}

impl Sema<'_> {
    pub fn text_field_like(&self, f: &File, kind: &str) -> bool {
        let mut k = kind.to_string();
        for _ in 0..32 {
            if k == "TextField" {
                return true;
            }
            let Some(comp) = file_component(f, &k) else { return false };
            let Some(r) = comp.root.filter(|_| comp.name != "TextField") else { return false };
            k = f.elem(r).kind.clone();
        }
        false
    }

    /// Whether component `c` is `name`, or is based on it, however far down.
    pub fn based_on(&self, f: &File, c: Option<CompId>, name: &str) -> bool {
        let mut c = c;
        for _ in 0..32 {
            let Some(x) = c else { return false };
            let comp = &f.components[x.idx()];
            if comp.name == name {
                return true;
            }
            c = self.decl.components.get(&comp.base).copied();
        }
        false
    }

    /// -
    pub fn slot_values(&mut self, f: &mut File, c: CompId, e: ElemId) {
        for k in 0..f.elem(e).children.len() {
            let ch = f.elem(e).children[k];
            self.slot_values(f, c, ch);
        }

        // An element given to a repeated slot of a child instance -- one per copy of the
        // instance's block -- becomes a block of this component's own, beside the instance:
        // `for index in 0..inst.count { <element> }`, detached, each copy handed to the
        // instance as it is made.
        let mut k = 0;
        while k < f.elem(e).children.len() {
            let inst = f.elem(e).children[k];
            if f.elem(inst).repeat {
                k += 1;
                continue;
            }
            let Some(&ci) = self.decl.components.get(&f.elem(inst).kind) else {
                k += 1;
                continue;
            };
            // Each block goes after the ones before it, in the order the elements were
            // written (review 2026-11-08).
            let mut at = k + 1;
            let mut j = 0;
            while j < f.elem(inst).children.len() {
                let ch = f.elem(inst).children[j];
                let slot_name = f.elem(ch).slot_name.clone();
                let s = f.components[ci.idx()].find_slot(&slot_name).filter(|s| s.repeat_block.is_some()).cloned();
                let Some(s) = s else {
                    j += 1;
                    continue;
                };
                let (cloc, ikind) = (f.elem(ch).loc, f.elem(inst).kind.clone());
                if f.elem(e).repeat || f.elem(e).kind == "Component" {
                    self.d.error(
                        cloc,
                        format!("a '{slot_name}' for a {ikind} written as the only element of a block or a Component needs the {ikind} wrapped in an Item"),
                    );
                    j += 1;
                    continue;
                }
                if f.elem(inst).id.is_empty() {
                    self.fncheck.fed_ids += 1;
                    f.elem_mut(inst).id = format!("dil_fed{}_", self.fncheck.fed_ids);
                    bump_id_generation();
                    bump_id_generation();
                }
                let iid = f.elem(inst).id.clone();

                let mut from = Expr::new(ExprKind::Number, cloc);
                from.is_int = true;
                if !s.from_prop.is_empty() {
                    // The block holding the slot starts at a property of the component:
                    // these start there too (`inst.<from_prop>`).
                    let mut first = Expr::new(ExprKind::Ident, cloc);
                    first.text = iid.clone();
                    from = Expr::new(ExprKind::Member, cloc);
                    from.text = s.from_prop.clone();
                    from.a.push(first);
                }
                let mut obj = Expr::new(ExprKind::Ident, cloc);
                obj.text = iid.clone();
                let mut to = Expr::new(ExprKind::Member, cloc);
                to.text = s.count_prop.clone();
                to.a.push(obj);
                f.elem_mut(inst).children.remove(j);
                f.elem_mut(ch).slot_name.clear();
                // `slot delegate: chipHolder clicked pick`: the element's clicked runs the
                // instance's pick(index), as DIL's feed hooks its on_clicked (dil_emit.cpp
                // resize_def) -- when the element is a component with a `clicked()`
                let clicks = self.decl.components.get(&f.elem(ch).kind).is_some_and(|cc| f.components[cc.idx()].callbacks.iter().any(|cb| cb.name == "clicked" && cb.params.is_empty()));
                if !s.click_fn.is_empty() && clicks {
                    let mut target = Expr::new(ExprKind::Ident, cloc);
                    target.text = iid.clone();
                    let mut call = Expr::new(ExprKind::Call, cloc);
                    call.text = s.click_fn.clone();
                    call.qual = iid.clone();
                    call.object = Some(Box::new(target));
                    let mut arg = Expr::new(ExprKind::Ident, cloc);
                    arg.text = "index".into();
                    call.a.push(arg);
                    let mut st = Stmt::new(StmtKind::Expr, cloc);
                    st.value = Some(Box::new(call));
                    let g = f.elem_mut(ch);
                    let on = match g.handlers.iter().rposition(|h| h.name == "onClicked" && !h.is_native) {
                        Some(k) => k,
                        None => {
                            g.handlers.push(Handler::new(cloc, "onClicked"));
                            g.handlers.len() - 1
                        }
                    };
                    g.handlers[on].body.stmts.push(st);
                }
                let rep = Element {
                    loc: cloc,
                    kind: "for".into(),
                    repeat: true,
                    detached: true,
                    repeat_var: "index".into(),
                    repeat_model_loc: cloc,
                    repeat_from: Some(Box::new(from)),
                    repeat_to: Some(Box::new(to)),
                    feed_inst_id: iid,
                    feed_slot_name: slot_name,
                    children: vec![ch],
                    ..Element::default()
                };
                let rid = f.add_element(rep);
                f.elem_mut(e).children.insert(at, rid);
                at += 1;
            }
            k += 1;
        }

        let of = self.decl.components.get(&f.elem(e).kind).copied();

        // A footer given on the root of a component based on a window or a page has been put
        // in the base's footer holder by now (the bases are merged in, `ancestors` naming
        // them): that holder's bars are the footer.
        if !f.elem(e).id.is_empty() {
            for an in f.components[c.idx()].ancestors.clone() {
                let anc = self.decl.components.get(&an).copied();
                if anc.is_none() || !(self.based_on(f, anc, "ApplicationWindow") || self.based_on(f, anc, "Page")) {
                    continue;
                }
                let anc = anc.expect("checked");
                if f.components[anc.idx()].find_slot("footer").is_some_and(|fs| fs.holder == f.elem(e).id) {
                    self.footer_bars(f, e, None);
                    break;
                }
            }
        }

        let Some(of) = of.filter(|o| !f.components[o.idx()].slots.is_empty()) else { return };

        // `header: Rectangle { }` is parsed as a ListView's; on an instance with a slot of
        // that name it is the slot's.
        for ch in f.elem(e).children.clone() {
            let at = f.elem(ch).attached_as.clone();
            if !at.is_empty() && f.components[of.idx()].find_slot(&at).is_some() {
                let x = f.elem_mut(ch);
                x.slot_name = at;
                x.attached_as.clear();
            }
        }

        let mut i = 0;
        while i < f.elem(e).props.len() {
            let a = &f.elem(e).props[i];
            let ok = a.value.as_deref().is_some_and(|v| v.kind == ExprKind::StructLit && !self.decl.structs.contains_key(&v.text)) && f.components[of.idx()].find_slot(&a.name).is_some();
            if !ok {
                i += 1;
                continue;
            }
            // dil_ast.h's, shared with a derived root's slots (dil_inherit.cpp).
            let mut a = f.elem_mut(e).props.remove(i);
            let made = element_from_literal(&mut a, self.d);
            let id = f.add_element(made);
            f.elem_mut(e).children.push(id);
        }

        self.footer_positions(f, Some(of), e);
    }

    /// ApplicationWindow and Page setFooter: a ToolBar or a TabBar (or a component
    /// based on one) given to `footer` is a footer -- its position Footer, so it pads itself
    /// clear of the navigation bar and draws its line along its top -- unless it says
    /// otherwise itself.
    pub fn footer_positions(&mut self, f: &mut File, of: Option<CompId>, e: ElemId) {
        if self.based_on(f, of, "ApplicationWindow") || self.based_on(f, of, "Page") {
            self.footer_bars(f, e, Some("footer"));
        }
    }

    /// The ToolBars and TabBars among `e`'s children (those given to `slot`, when one is
    /// named) made footers, unless they say a position themselves.
    pub fn footer_bars(&mut self, f: &mut File, e: ElemId, slot: Option<&str>) {
        for ch in f.elem(e).children.clone() {
            if slot.is_some_and(|s| f.elem(ch).slot_name != s) {
                continue;
            }
            let bar = self.decl.components.get(&f.elem(ch).kind).copied();
            // A NavigationBar too (review 2026-11-23): its `position` 1 pads it clear of the
            // navigation bar in an edge-to-edge window.
            if !self.based_on(f, bar, "ToolBar") && !self.based_on(f, bar, "TabBar") && !self.based_on(f, bar, "NavigationBar") {
                continue;
            }
            if f.elem(ch).props.iter().any(|a| a.name == "position") {
                continue;
            }
            let loc = f.elem(ch).loc;
            let mut v = Expr::new(ExprKind::Number, loc);
            v.num = 1.0; // ToolBar.Footer, TabBar.Footer
            v.is_int = true;
            f.elem_mut(ch).props.push(Assignment { loc, name: "position".into(), value: Some(Box::new(v)), ..Assignment::default() });
        }
    }

    /// The ToolBar `e` is written straight into (not one of its slots), if it is.
    fn bar_of(&self, f: &File, e: ElemId) -> Option<ElemId> {
        let el = f.elem(e);
        let p = el.parent.filter(|_| el.slot_name.is_empty())?;
        self.based_on(f, self.decl.components.get(&f.elem(p).kind).copied(), "ToolBar").then_some(p)
    }

    /// The first and the last of what stands in a bar's row. Not what takes no place there: a
    /// Timer or a pointer handler, which draw nothing, and a Menu, a Dialog or anything else
    /// shown over the window. Written after the last Label, a Menu was the bar's last thing,
    /// and the Label kept no clear of the bar's edge (dilc review 2027-01-01).
    fn bar_ends(&self, f: &File, bar: ElemId) -> (Option<ElemId>, Option<ElemId>) {
        const POPUPS: &[&str] = &["Menu", "Dialog", "MessageDialog", "Popup", "Drawer", "FileDialog", "FolderDialog", "ColorDialog", "Window", "ToolTip", "BottomSheet"];
        const NO_PLACE: &[&str] = &["Timer", "Connections", "Binding", "Shortcut", "Behavior", "Transition", "Component", "ListModel", "DelegateModel", "Request", "Query"];
        let (mut first, mut last) = (None, None);
        for &ch in &f.elem(bar).children {
            let el = f.elem(ch);
            if !el.slot_name.is_empty() || !el.attached_as.is_empty() || el.repeat {
                continue;
            }
            if NO_PLACE.contains(&el.kind.as_str()) || (el.kind.len() > 9 && el.kind.ends_with("Animation")) {
                continue;
            }
            if runtime_class(&el.kind).is_some() {
                if !takes_transform(&el.kind) {
                    continue; // a handler, a validator: not in the picture
                }
            } else {
                let c = self.decl.components.get(&el.kind).copied();
                if c.is_some_and(|ci| declares_overlay(f, &f.components[ci.idx()])) || POPUPS.iter().any(|p| self.based_on(f, c, p)) {
                    continue;
                }
            }
            if el.props.iter().any(|a| a.name == "overlay" && a.value.as_ref().is_some_and(|v| v.kind == ExprKind::BoolLit && v.bval)) {
                continue;
            }
            first = first.or(Some(ch));
            last = Some(ch);
        }
        (first, last)
    }

    /// A Button written straight into a ToolBar stands at its own height in the middle of the
    /// bar, unless it says how it is placed: a row stretches what it holds across, which is
    /// what a ToolButton and a Label are for and made a filled Button a slab as tall as the
    /// bar -- a 64 dp disc of a "Save" in a footer (controls audit 2026-12-31).
    ///
    /// And one at either end of the bar keeps as clear of the bar's edge as a Label there does
    /// (Theme.toolBarLabelInset on its outer side, as bar_labels() gives a Label): the bar's
    /// own padding is the little a ToolButton needs round its disc, and a footer's "Save"
    /// stood 4 dp from the screen's edge across from a label 16 dp in (controls audit
    /// 2027-01-01). Not one that says a Layout.* or an anchor of its own.
    pub fn bar_buttons(&mut self, f: &mut File) {
        let inset = self.theme_has(f, "toolBarLabelInset");
        for e in self.info().elements.clone() {
            let of = f.elem(e).instance_of;
            if !self.based_on(f, of, "Button") || ["ToolButton", "DelayToolButton", "MenuBarItem"].iter().any(|n| self.based_on(f, of, n)) {
                continue;
            }
            let Some(bar) = self.bar_of(f, e) else { continue };
            let placed = f.elem(e).props.iter().any(|a| a.name.starts_with("Layout.") || a.name.starts_with("anchors."));
            let said = f.elem(e).props.iter().any(|a| matches!(a.name.as_str(), "alignment" | "height" | "stretch"));
            let loc = f.elem(e).loc;
            if inset && !placed {
                let (head, tail) = self.bar_ends(f, bar);
                let (first, last) = (head == Some(e), tail == Some(e));
                for (end, side) in [(first, "Layout.leftMargin"), (last, "Layout.rightMargin")] {
                    if end {
                        f.elem_mut(e).props.push(Assignment { loc, name: side.into(), value: Some(Box::new(theme_read(loc, "toolBarLabelInset"))), ..Assignment::default() });
                    }
                }
            }
            if said || placed {
                continue;
            }
            let mut v = Expr::new(ExprKind::StringLit, loc);
            v.text = "center".into();
            f.elem_mut(e).props.push(Assignment { loc, name: "alignment".into(), value: Some(Box::new(v)), ..Assignment::default() });
        }
    }

    /// A Label at either end of a ToolBar keeps clear of the bar's edge
    /// (Theme.toolBarLabelInset on its outer side, where the style has one): the bar's own
    /// padding is the little a ToolButton needs round its disc, and a footer's "3 items" began
    /// 4 dp from the screen's edge (controls audit 2026-12-31). Not one that says its own
    /// padding or width.
    ///
    /// And a bar's title -- a Label that takes the room the buttons leave (`stretch`) and is
    /// not the bar's first thing -- stands in that room where the style's titles do
    /// (Theme.toolBarTitleAlignment: the middle, in the iOS style), unless it says its own
    /// horizontalAlignment (controls audit 2026-12-31b).
    ///
    /// And a Label that takes the room the buttons leave is cut with an ellipsis where that
    /// room ends, unless it says its own `elide` or `wrapMode`: a Label is painted as wide as
    /// its words, so a title longer than its room ran on under the buttons after it, or
    /// pushed them off the bar (controls audit 2027-01-01). It gives room back too, which a
    /// row asks only of a child that fills (Layout.fillWidth): `stretch` alone takes room to
    /// spare and never gives any up.
    pub fn bar_labels(&mut self, f: &mut File) {
        let known = self.theme_has(f, "toolBarLabelInset");
        let titled = self.theme_has(f, "toolBarTitleAlignment");
        for e in self.info().elements.clone() {
            if !self.based_on(f, f.elem(e).instance_of, "Label") {
                continue;
            }
            let Some(bar) = self.bar_of(f, e) else { continue };
            {
                let props = &f.elem(e).props;
                let stretches = props.iter().any(|a| a.name == "stretch");
                let cut = props.iter().any(|a| matches!(a.name.as_str(), "elide" | "wrapMode"));
                let fills = props.iter().any(|a| a.name.starts_with("Layout.") || matches!(a.name.as_str(), "width" | "minWidth"));
                if stretches && !cut {
                    let loc = f.elem(e).loc;
                    let mut v = Expr::new(ExprKind::StringLit, loc);
                    v.text = "ElideRight".into();
                    f.elem_mut(e).props.push(Assignment { loc, name: "elide".into(), value: Some(Box::new(v)), ..Assignment::default() });
                    if !fills {
                        let mut b = Expr::new(ExprKind::BoolLit, loc);
                        b.bval = true;
                        f.elem_mut(e).props.push(Assignment { loc, name: "Layout.fillWidth".into(), value: Some(Box::new(b)), ..Assignment::default() });
                    }
                }
            }
            if !known && !titled {
                continue;
            }
            let (head, tail) = self.bar_ends(f, bar);
            let (first, last) = (head == Some(e), tail == Some(e));
            if titled && !first {
                let stretches = f.elem(e).props.iter().any(|a| a.name == "stretch");
                let aligned = f.elem(e).props.iter().any(|a| a.name == "horizontalAlignment");
                if stretches && !aligned {
                    let loc = f.elem(e).loc;
                    f.elem_mut(e).props.push(Assignment { loc, name: "horizontalAlignment".into(), value: Some(Box::new(theme_read(loc, "toolBarTitleAlignment"))), ..Assignment::default() });
                }
            }
            if !known {
                continue;
            }
            let said = f.elem(e).props.iter().any(|a| matches!(a.name.as_str(), "padding" | "horizontalPadding" | "leftPadding" | "rightPadding" | "width"));
            if said {
                continue;
            }
            // Its outer side only: a title after the navigation button stays where it was
            // beside it. (Left and right as written: a bar laid out right to left keeps the
            // inset on the inner side.)
            let loc = f.elem(e).loc;
            for (end, side) in [(first, "leftPadding"), (last, "rightPadding")] {
                if end {
                    f.elem_mut(e).props.push(Assignment { loc, name: side.into(), value: Some(Box::new(theme_read(loc, "toolBarLabelInset"))), ..Assignment::default() });
                }
            }
        }
    }

    /// Whether the style's Theme has a property of that name.
    pub(super) fn theme_has(&self, f: &File, name: &str) -> bool {
        self.find_global("Theme").is_some_and(|t| f.globals[t.idx()].props.iter().any(|tp| tp.name == name))
    }

    /// What a scroll bar is drawn with, when the screen did not say and the style has a
    /// Theme to say it instead. Written as bindings, so switching light and dark recolours
    /// the bars with everything else.
    pub fn theme_scroll_bars(&mut self, f: &mut File, _c: CompId) {
        let Some(theme) = self.find_global("Theme") else { return };
        const PAIRS: &[(&str, &str)] = &[
            ("color", "scrollBarColor"),
            ("pressedColor", "scrollBarPressedColor"),
            ("trackColor", "scrollBarTrackColor"),
            ("dil_linger", "scrollBarLinger"),
            ("dil_fade", "scrollBarFade"),
            ("dil_partPadding", "scrollBarPartPadding"),
        ];
        for e in self.info().elements.clone() {
            let k = f.elem(e).kind.clone();
            if k != "ScrollBar" && k != "ScrollIndicator" {
                continue;
            }
            for &(prop, tname) in PAIRS {
                if f.elem(e).props.iter().any(|a| a.name == prop) {
                    continue;
                }
                let known = f.globals[theme.idx()].props.iter().any(|tp| tp.name == tname);
                // A ScrollIndicator cannot be taken hold of, so it has no pressed colour: only
                // what this kind actually takes.
                if !known || find_spec(&k, prop).is_none() {
                    continue;
                }
                let loc = f.elem(e).loc;
                f.elem_mut(e).props.push(Assignment { loc, name: prop.into(), value: Some(Box::new(theme_read(loc, tname))), ..Assignment::default() });
            }
        }
    }

    /// A Text that does not say what colour it is drawn in takes the style's foreground --
    /// dark on a light theme, light on a dark one -- as a binding, so switching themes
    /// recolours it (the user picked the foreground over black, 2026-10-07).
    pub fn theme_texts(&mut self, f: &mut File, _c: CompId) {
        let Some(theme) = self.find_global("Theme") else { return };
        if !f.globals[theme.idx()].props.iter().any(|tp| tp.name == "foreground") {
            return;
        }
        for e in self.info().elements.clone() {
            let el = f.elem(e);
            if el.kind != "Text" || el.instance_of.is_some() || el.props.iter().any(|a| a.name == "color") {
                continue;
            }
            let loc = el.loc;
            f.elem_mut(e).props.push(Assignment { loc, name: "color".into(), value: Some(Box::new(theme_read(loc, "foreground"))), ..Assignment::default() });
        }
    }

    /// The blocks slot_values() made for elements given to repeated slots: the instance each
    /// feeds, and the slot, now that ids have elements.
    pub fn resolve_fed_blocks(&mut self, f: &mut File) {
        for rep in self.info().repeats.clone() {
            let r = f.elem(rep);
            if !r.repeat || r.feed_inst_id.is_empty() {
                continue;
            }
            let (rloc, fid) = (r.loc, r.feed_inst_id.clone());
            let inst = find_id(f, self.info(), &fid, Some(rep));
            let Some(inst) = inst.filter(|&i| f.elem(i).instance_of.is_some()) else {
                self.d.error(rloc, format!("internal: the instance '{fid}' fed by a slot is gone"));
                continue;
            };
            let ic = f.elem(inst).instance_of.expect("checked");
            let fsn = f.elem(rep).feed_slot_name.clone();
            let slot = f.components[ic.idx()].slots.iter().position(|s| s.name == fsn).map(|i| SlotRef { comp: ic, index: i as u32 });
            let same = f.elem(inst).owning_repeat == f.elem(rep).owning_repeat;
            let r = f.elem_mut(rep);
            r.feed_inst = Some(inst);
            r.feed_slot = slot;
            if !same {
                self.d.error(rloc, "internal: a repeated slot's element is not beside its instance");
            }
        }
    }

    /// A component's own slots name containers it holds, and an instance gives each at most
    /// one element.
    pub fn check_slots(&mut self, f: &mut File, c: CompId) {
        let ci = c.idx();
        let cname = f.components[ci].name.clone();
        let croot = f.components[ci].root;
        let mut names = BTreeSet::new();
        for si in 0..f.components[ci].slots.len() {
            let s = &f.components[ci].slots[si];
            let (sloc, sname, holder) = (s.loc, s.name.clone(), s.holder.clone());
            if !names.insert(sname.clone()) {
                self.d.error(sloc, format!("'{cname}' already has a slot '{sname}'"));
            }
            let Some(h) = find_id(f, self.info(), &holder, None) else {
                self.d.error(sloc, format!("no element with id '{holder}' to hold slot '{sname}'"));
                continue;
            };
            if let Some(blk) = f.elem(h).owning_repeat {
                // A repeated slot: one element per copy, which an instance supplies by counting
                // what the block's range runs to. So the block is the component's own (not
                // inside another), counts from 0, and ends at a property of the component.
                // ...or from another property of the component to that one (`for i in
                // control.first..control.last`): a window of a long list. The instance's
                // elements run over the same range, and the two are paired by their place
                // in it (emit's feed_code), so the window moves without anything made again.
                let b = f.elem(blk);
                let mut prop = String::new();
                let mut from_prop = String::new();
                // A property of the component, written bare or through its root's id.
                let own_prop = |x: &Expr| -> String {
                    let name = if x.kind == ExprKind::Ident {
                        x.text.clone()
                    } else if x.kind == ExprKind::Member && !x.a.is_empty() && x.a[0].kind == ExprKind::Ident && croot.is_some_and(|r| f.elem(r).has_id(&x.a[0].text)) {
                        x.text.clone()
                    } else {
                        String::new()
                    };
                    if !name.is_empty() && f.components[ci].props.iter().any(|p| p.name == name) { name } else { String::new() }
                };
                if let (Some(to), Some(from)) = (b.repeat_to.as_deref(), b.repeat_from.as_deref())
                    && b.repeat_model.is_none()
                    && !b.detached
                    && !b.in_view
                    && b.owning_repeat.is_none()
                {
                    let from_zero = from.kind == ExprKind::Number && from.num == 0.0;
                    if !from_zero {
                        from_prop = own_prop(from);
                    }
                    if from_zero || !from_prop.is_empty() {
                        prop = own_prop(to);
                    }
                }
                if prop.is_empty() {
                    self.d.error(
                        sloc,
                        format!("'{holder}' is inside a repeated block; a slot there needs the block to count from 0, or from one of the component's own properties, to one of the component's own properties, as in for i in 0..control.count"),
                    );
                    continue;
                }
                let s = &mut f.components[ci].slots[si];
                s.repeat_block = Some(blk);
                s.count_prop = prop;
                s.from_prop = from_prop;
            }
            let s = &f.components[ci].slots[si];
            if !s.click_fn.is_empty() {
                let found = f.components[ci].funcs.iter().any(|x| x.name == s.click_fn && x.params.len() == 1);
                if !found || f.elem(h).owning_repeat.is_none() {
                    let m = format!("`clicked {}` names a function of '{cname}' taking the index, on a slot inside a repeated block", s.click_fn);
                    self.d.error(s.click_loc, m);
                    continue;
                }
            }
            let hk = kind_of(f, f.elem(h)).to_string();
            if f.elem(h).instance_of.is_some() || !is_container(&hk) || hk == "ScrollView" || Some(h) == croot {
                self.d.error(sloc, format!("a slot is held by a container inside the component, such as a StackLayout; '{holder}' is not one"));
                continue;
            }
            let s = &mut f.components[ci].slots[si];
            s.holder_elem = Some(h);
            s.holder_kind = hk;
        }

        for e in self.info().elements.clone() {
            let mut given = BTreeSet::new();
            for &ch in &f.elem(e).children {
                let cx = f.elem(ch);
                if cx.slot_name.is_empty() {
                    continue;
                }
                let el = f.elem(e);
                if !el.instance_of.is_some_and(|ic| f.components[ic.idx()].find_slot(&cx.slot_name).is_some()) {
                    self.d.error(cx.loc, format!("'{}' has no slot '{}' to put a {} in", written_kind(el), cx.slot_name, cx.kind));
                    continue;
                }
                if !given.insert(cx.slot_name.clone()) {
                    self.d.error(cx.loc, format!("slot '{}' is already given an element", cx.slot_name));
                }
            }
        }
    }
}
