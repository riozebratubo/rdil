//! More of what may be written in a repeated block (D33: a copy is a row of data, its code
//! the component's).
//!
//! Here: the handlers of the runtime's own signals -- a MouseArea's and the other
//! handlers', a text field's, a Timer's onTriggered, Drag.onDragFinished -- wired to the
//! copy as it is made, and dispatched to the copy whose owner fired.

use super::{Emitter, snake};
use crate::ast::{CompId, Component, Element, HandlerKind, MemberRef, Owner, SlotDecl};
use crate::sema::Sink;
use crate::sema::info::{AnimInfo, Info, Slot};
use crate::ast::TypeKind;
use std::fmt::Write as _;

impl<'a> Emitter<'a> {
    /// In rep<N>_new, once the copy's items and `owner` are there: what each signal of its
    /// elements fires as.
    pub(super) fn copy_signal_wiring(&self, mine: &[&Element]) -> String {
        let mut o = String::new();
        for e in mine {
            let item = self.var(e);
            for h in e.handlers.iter().filter(|h| Self::elem_signal(e, h).is_some()) {
                let fire = format!("Some(Fire {{ owner, index: {} }})", h.index);
                if h.kind == HandlerKind::Triggered {
                    let _ = writeln!(o, "        cx.tree.timer({item}).on_trigger = {fire};");
                } else if h.rt_field == "drag->on_drag_finished" {
                    let _ = writeln!(o, "        cx.tree.drag_attached({item}).on_drag_finished = {fire};");
                } else if h.rt_field == "fn" {
                    let _ = writeln!(o, "        *cx.tree.an({item}).action_mut() = {fire};");
                } else if let Some(part) = Self::signal_part(e) {
                    let _ = writeln!(o, "        cx.tree.{part}({item}).{} = {fire};", h.rt_field);
                }
            }
        }
        o
    }

    /// What makes an element, as the shared call for one with nothing said of it.
    pub(super) fn made_plain(made: String) -> String {
        let plain = match made.as_str() {
            "cx.tree.create_text(Text::default())" => "made_text",
            "cx.tree.create(rdil_ui::generated::Kind::Column(Positioner::default()))" => "made_column",
            "cx.tree.create(rdil_ui::generated::Kind::Row(Positioner::default()))" => "made_row",
            "cx.tree.create(rdil_ui::generated::Kind::VerticalLayout(BoxLayout::new(Axis::Vertical)))" => "made_column_layout",
            "cx.tree.create(rdil_ui::generated::Kind::HorizontalLayout(BoxLayout::new(Axis::Horizontal)))" => "made_row_layout",
            "cx.tree.create_mouse_area(MouseArea::default())" => "made_mouse_area",
            "cx.tree.create_flickable(Flickable::default())" => "made_flickable",
            _ => return made,
        };
        format!("cx.tree.{plain}()")
    }

    /// What makes one of a copy's elements: an item, a handler element attached to the
    /// element it is written in (made before it), or a component held by the copy.
    pub(super) fn copy_create(&self, e: &Element) -> String {
        if e.instance_of.is_some() {
            // written after `let <v> = `: the component, then what the copy keeps of it
            return format!("{}::dil_make(cx, &mut holder)", self.inst_type(e));
        }
        match Self::handler_part(&e.kind).filter(|_| Self::is_handler_elem(e)) {
            Some((make, _)) => {
                let on = e.parent.map(|p| self.var(self.el(p))).unwrap_or_default();
                format!("cx.tree.attach_handler({on}, {make})")
            }
            None => Self::made_plain(self.create(e)),
        }
    }

    /// A DragHandler's or PinchHandler's target in a copy.
    pub(super) fn copy_handler_target(&self, o: &mut String, e: &Element) {
        if !Self::is_handler_elem(e) || !matches!(e.kind.as_str(), "DragHandler" | "PinchHandler") {
            return;
        }
        if let (Some(t), Some((_, own))) = (e.move_target, Self::handler_part(&e.kind)) {
            let _ = writeln!(o, "        cx.tree.{own}({}).target = Some({});", self.item(e), self.item(self.el(t)));
        }
    }

    /// A copy's element's Keys handlers and what it forwards keys to.
    pub(super) fn copy_keys_wiring(&self, o: &mut String, e: &Element) {
        if !e.has_keys || e.is_handler {
            return;
        }
        let it = self.item(e);
        for a in &e.props {
            if a.spec.is_some_and(|sp| sp.sink == Sink::Sequence && sp.field == "keys_forward_to") {
                for &t in &a.ref_targets {
                    let _ = writeln!(o, "        cx.tree.keysa({it}).forward_to.push({});", self.item(self.el(t)));
                }
            }
        }
        for h in e.handlers.iter().filter(|h| h.kind == HandlerKind::Keys) {
            let fire = format!("Fire {{ owner, index: {} }}", h.index);
            if h.rt_field.is_empty() {
                let _ = writeln!(o, "        cx.tree.keysa({it}).for_key.push(({}, {fire}));", h.key);
            } else {
                let _ = writeln!(o, "        cx.tree.keysa({it}).{} = Some({fire});", h.rt_field);
            }
        }
    }

    /// An element's KeyNavigation: a component's element's, and a copy's.
    pub(super) fn keynav_wiring(&self, o: &mut String, e: &Element) {
        if !e.has_keynav {
            return;
        }
        let it = self.item(e);
        if e.instance_of.is_some() {
            let _ = writeln!(o, "        *cx.tree.keynava({it}) = KeyNavigation::default();");
        }
        if Self::keynav_before_keys(e) {
            let _ = writeln!(o, "        cx.tree.keynava({it}).before_keys = true;");
        }
        let mut given: Vec<&str> = Vec::new();
        for a in &e.props {
            let Some(spec) = a.spec.filter(|sp| sp.sink == Sink::ItemRef) else { continue };
            if let Some(t) = a.ref_target {
                let _ = writeln!(o, "        cx.tree.keynava({it}).{} = Some({});", spec.field, self.item(self.el(t)));
            }
            if a.value.is_some() {
                given.push(spec.field);
            }
        }
        // the ways back nothing here overrides
        for (way, from) in &e.implied_nav {
            if given.contains(&way.as_str()) {
                continue;
            }
            given.push(way.as_str());
            // several elements naming this one the same way: keep the one whose
            // binding it works out last
            let mut from = *from;
            for (other, el) in &e.implied_nav {
                if other == way && self.implied_nav_later(*el, from) {
                    from = *el;
                }
            }
            let _ = writeln!(o, "        cx.tree.keynava({it}).{way} = Some({});", self.item(self.el(from)));
        }
    }

    /// Puts `child` in what it is written in: the element's item, or -- written inside
    /// an instance of a component with a `default property` -- that container.
    pub(super) fn add_child(&self, o: &mut String, e: &Element, child: &Element) {
        let (into, it) = (self.item(e), self.item(child));
        let h = into.strip_suffix("_root").unwrap_or(&into);
        // a named slot: the element takes the place of what the holder has
        if let Some(s) = self.slot_of(e, child) {
            let _ = writeln!(o, "        {{\n            let dil_p = {h}.read(cx).map(|k| k.dil_slot_{}_holder()).expect(\"a component just made\");\n            cx.tree.clear_children(dil_p);\n            cx.tree.add(dil_p, {it});\n        }}", s.cxx);
            return;
        }
        if e.instance_of.is_some_and(|c| self.f.components[c.idx()].default_container.is_some()) {
            let _ = writeln!(o, "        {{\n            let dil_p = rdil_ui::generated::dil_ask({h}, cx, |k| k.dil_content_item());\n            cx.tree.add(dil_p, {it});\n        }}");
            return;
        }
        let _ = writeln!(o, "        cx.tree.add({into}, {it});");
    }

    /// The slot of the instance `e` that `child` is written for.
    fn slot_of(&self, e: &Element, child: &Element) -> Option<&'a SlotDecl> {
        let f = self.f;
        let c = e.instance_of.filter(|_| !child.slot_name.is_empty())?;
        f.components[c.idx()].slots.iter().find(|s| s.name == child.slot_name)
    }

    /// The repeated slots of the component being emitted that block `bid` holds: their
    /// spelling and their holder element (DIL's `held`).
    pub(super) fn held_slots(&self, info: &Info, bid: crate::ast::ElemId) -> Vec<(String, crate::ast::ElemId)> {
        let Some(c) = info.comp else { return Vec::new() };
        self.f.components[c.idx()].slots.iter().filter(|s| s.repeat_block == Some(bid)).filter_map(|s| Some((s.cxx.clone(), s.holder_elem?))).collect()
    }

    /// A block feeding an instance's repeated slot (sema's rewrite of `delegate: ...`
    /// written in the instance): each copy's element is handed over as it is made, and
    /// taken back before it goes (DIL's feed_to). The code for after a copy is made, and
    /// for before one is dropped.
    pub(super) fn feed_code(&self, b: &Element, vp: &str) -> (String, String) {
        let (Some(inst), Some(sr)) = (b.feed_inst, b.feed_slot) else { return (String::new(), String::new()) };
        // In a nested block (an `if` branch, a copy of another block) the instance is
        // reached through its copy's path, the outer `k`s being in scope in what is written
        // for this block. When the instance lives in the same copy, the copy going takes the
        // instance and the elements handed to it together. An instance outside the copy would
        // keep elements the copy took away: not emitted yet.
        if b.owning_repeat.is_some() && self.el(inst).owning_repeat != b.owning_repeat {
            self.todo("a repeated slot fed from a nested block, its instance outside the block");
            return (String::new(), String::new());
        }
        let Some(&ch) = b.children.first() else { return (String::new(), String::new()) };
        let n = b.repeat_index;
        let cxx = &self.f.components[sr.comp.idx()].slots[sr.index as usize].cxx;
        let it = self.item(self.el(inst));
        let h = it.strip_suffix("_root").unwrap_or(&it).to_string();
        let item = self.item(self.el(ch));
        let made = format!("            {{\n                let k{n} = {vp}.len() - 1;\n                let (dil_i, dil_it) = (k{n} as i32, {item});\n                let _ = {h}.try_update(cx, |k, cx| k.dil_slot_{cxx}(cx, dil_i, Some(dil_it)));\n            }}\n");
        // (A slot's elements and its holders are paired by their place in the range, not by
        // the index: a range that starts part way down a long list -- a window of it --
        // moves on with both left as they are.)
        let gone = format!("            if let Some(dil_i) = {vp}.len().checked_sub(1).map(|k| k as i32) {{\n                let _ = {h}.try_update(cx, |k, cx| k.dil_slot_{cxx}(cx, dil_i, None));\n            }}\n");
        (made, gone)
    }

    /// One element per copy of a block of the holder's: handed over as copies are made.
    pub(super) fn repeated_slot(&self, e: &Element, child: &Element) -> bool {
        !child.slot_name.is_empty() && self.slot_of(e, child).is_none_or(|s| s.repeat_block.is_some() || s.holder_elem.is_none())
    }

    /// An instance with a repeated block written in it: its children are listed again as
    /// the copies change, so the component first remembers its own.
    pub(super) fn clear_content(&self, o: &mut String, e: &Element) {
        if e.instance_of.is_none() || !e.children.iter().any(|&k| self.el(k).repeat) {
            return;
        }
        let it = self.item(e);
        let h = it.strip_suffix("_root").unwrap_or(&it);
        let _ = writeln!(o, "        let _ = {h}.try_update(cx, |k, cx| k.dil_clear_content(cx));");
    }

    /// What rebuild_<holder> starts with, and the item it then adds to.
    pub(super) fn rebuild_into(&self, o: &mut String, h: &Element) -> String {
        let it = self.item(h);
        if h.instance_of.is_none() {
            let _ = writeln!(o, "        cx.tree.clear_children({it});");
            return it;
        }
        self.clear_content(o, h);
        let handle = it.strip_suffix("_root").unwrap_or(&it);
        let _ = writeln!(o, "        let dil_p = rdil_ui::generated::dil_ask({handle}, cx, |k| k.dil_content_item());");
        "dil_p".to_string()
    }

    pub(super) fn own_content_field(&self, info: &Info, init: bool) -> String {
        let mut out = String::new();
        // a repeated slot's elements, one per copy, as the writer hands them in (DIL's
        // dil_slot_<name>_items_): a copy made later takes its own from here
        if let Some(c) = info.comp {
            for s in self.f.components[c.idx()].slots.iter().filter(|s| s.repeat_block.is_some() && s.holder_elem.is_some()) {
                out.push_str(&if init { format!("            dil_slot_{}_items: Vec::new(),\n", s.cxx) } else { format!("    /// the '{}' elements handed in, one per copy (dil_slot_{})\n    dil_slot_{}_items: Vec<Option<ItemId>>,\n", s.name, s.cxx, s.cxx) });
            }
        }
        // (every component with a default container: an instance refilled from another
        // file -- EditableToolBar's ⋯ Menu -- needs it, and that file is not this one's)
        if !info.comp.is_some_and(|c| self.f.components[c.idx()].default_container.is_some()) {
            return out;
        }
        out.push_str(if init { "            dil_own_content: None,\n" } else { "    /// what it put in its content item itself, counted the first time (dil_clear_content)\n    dil_own_content: Option<Vec<ItemId>>,\n" });
        out
    }

    /// Where children written inside an instance of `c` go, and what holds each slot.
    pub(super) fn content_item_method(&self, o: &mut String, c: &Component) {
        for s in c.slots.iter().filter(|s| s.repeat_block.is_none()) {
            if let Some(h) = s.holder_elem {
                let _ = writeln!(o, "\n    pub fn dil_slot_{}_holder(&self) -> ItemId {{\n        {}\n    }}", s.cxx, self.item(self.el(h)));
            }
        }
        if let Some(d) = c.default_container {
            let _ = writeln!(o, "\n    pub fn dil_content_item(&self) -> ItemId {{\n        {}\n    }}", self.item(self.el(d)));
            {
                let _ = writeln!(o, "\n    /// The content item back to what this component itself put in it.\n    pub fn dil_clear_content(&mut self, cx: &mut Cx) {{\n        let dil_p = {};\n        let dil_kids = cx.tree.n(dil_p).kids().to_vec();\n        let own = self.dil_own_content.get_or_insert_with(|| dil_kids.clone());\n        let keep: Vec<ItemId> = dil_kids.into_iter().filter(|k| own.contains(k)).collect();\n        cx.tree.clear_children(dil_p);\n        for k in keep {{\n            cx.tree.add(dil_p, k);\n        }}\n        cx.tree.relayout(dil_p);\n    }}", self.item(self.el(d)));
            }
        }
    }

    /// A copy's struct members for one element.
    pub(super) fn copy_member_decls(&self, e: &Element) -> String {
        let v = self.var(e);
        match e.instance_of {
            Some(_) => format!("    /// a component the copy holds\n    {v}: Handle<{}>,\n    {v}_root: ItemId,\n    {v}_owner: u32,\n", self.inst_type(e)),
            None => format!("    {v}: {},\n", if Self::is_handler_elem(e) { "HandlerId" } else { "ItemId" }),
        }
    }

    /// ...and in its literal.
    pub(super) fn copy_member_inits(&self, e: &Element) -> String {
        let v = self.var(e);
        match e.instance_of {
            Some(_) => format!("            {v},\n            {v}_root,\n            {v}_owner,\n"),
            None => format!("            {v},\n"),
        }
    }

    /// In rep<N>_drop, what goes of one element. A component takes itself apart and
    /// leaves the store; one that is running does so when it returns (D13). A handler
    /// element goes with the item it is on.
    pub(super) fn copy_member_drop(&self, e: &Element) -> String {
        let v = self.var(e);
        if e.instance_of.is_some() {
            return format!("        rdil_ui::created::take_apart(cx, r.{v});\n");
        }
        if Self::is_handler_elem(e) {
            String::new()
        } else if Self::made_as_anim(e) {
            format!("        cx.tree.destroy_animation(r.{v});\n")
        } else {
            format!("        cx.tree.destroy(r.{v});\n")
        }
    }

    /// An element `create` makes with `Tree::create_animation`: an animation of the tree's,
    /// which `dil_destroy` takes away with the component (or a copy's drop with the copy).
    /// Left there, a running one stayed in the fast frames' list with nothing ticking it,
    /// and refused every fast frame after (a DatePicker's day cell, its focus veil fading
    /// as the month turned: found 2026-12-09 in pickers1).
    pub(super) fn made_as_anim(e: &Element) -> bool {
        !Self::is_step(e) && !e.pseudo && e.instance_of.is_none() && Self::anim_make(&e.kind).is_some()
    }

    /// An `animate` on a copy's element: the one kind of animation a copy holds so far.
    pub(super) fn copy_anim(&self, a: &AnimInfo) -> bool {
        a.elem.is_some_and(|e| self.el(e).owning_repeat.is_some()) && a.spec.is_some() && a.prop.is_none() && a.inst.is_none() && a.ov < 0 && a.behavior.is_none() && !Self::anim_tree(a) && !self.spec_is_dynamic(a)
    }

    fn anims_on<'i>(&'i self, info: &'i Info, e: &'i Element) -> impl Iterator<Item = &'i AnimInfo> {
        info.anims.iter().filter(move |a| self.copy_anim(a) && a.elem.is_some_and(|x| std::ptr::eq(self.el(x), e)))
    }

    /// The row's members for what animates `e`'s properties and for what is polled of
    /// it, and their initial values.
    pub(super) fn copy_anim_decls(&self, info: &Info, e: &Element) -> String {
        let anims: String = self.anims_on(info, e).map(|a| format!("    {}: {},\n", a.var.trim_end_matches('_'), self.anim_type(a))).collect();
        anims + &self.polls_on(info, e).map(|s| format!("    {}: Option<{}>,\n", self.poll_seen(s, e), self.copy_read(s, e).1)).collect::<String>() + &self.copy_watch_fields(info, e, false) + &self.copy_pushed(info, e, false) + &self.copy_broken(info, e, false) + &self.copy_measure_fields(info, e, false) + &self.copy_object_field(e, false) + &self.copy_request_fields(e, false)
    }

    /// The row's `broken` bits, declared with the first element of a block that has any
    /// binding a handler may replace.
    fn copy_broken(&self, info: &Info, e: &Element, init: bool) -> String {
        let Some(b) = e.owning_repeat else { return String::new() };
        let in_block = |x: &&Element| x.owning_repeat == Some(b) && !x.pseudo;
        let first = info.elements.iter().map(|&id| self.el(id)).find(in_block);
        let breaks = info.slots.iter().any(|s| s.breakable && s.elem.is_some_and(|x| in_block(&self.el(x))));
        if !breaks || !first.is_some_and(|x| std::ptr::eq(x, e)) {
            return String::new();
        }
        if init { "            broken: Bits::new(),\n".to_string() } else { format!("    /// bindings a handler has replaced\n    broken: Bits<{}>,\n", info.words.max(1)) }
    }

    /// The sizes a copy's bindings measure, as last read (dilc's dil_meas_), and how deep
    /// the copy's flush has gone for them.
    fn copy_measure_fields(&self, info: &Info, e: &Element, init: bool) -> String {
        let Some(b) = e.owning_repeat else { return String::new() };
        let watched: Vec<&Element> = info.measure_watch.iter().filter_map(|w| w.elem.map(|x| self.el(x))).filter(|x| x.owning_repeat == Some(b)).collect();
        let mut o = String::new();
        if watched.iter().any(|x| std::ptr::eq(*x, e)) {
            let v = self.var(e);
            let mut names = vec![format!("meas_{v}")];
            if e.instance_of.is_some() {
                names.push(format!("own_{v}"));
            }
            for n in names {
                let _ = if init { writeln!(o, "            {n}: Size {{ w: -1.0, h: -1.0 }},") } else { writeln!(o, "    {n}: Size,") };
            }
        }
        if watched.first().is_some_and(|x| std::ptr::eq(*x, e)) {
            o.push_str(if init { "            meas_depth: 0,\n" } else { "    meas_depth: u8,\n" });
        }
        o
    }

    /// Around what a copy holds is flushed: what measured it is worked out again when
    /// that changed a size.
    pub(super) fn copy_measures(&self, info: &Info, block: crate::ast::ElemId, row: &str, g: &str, again: &str) -> (String, String) {
        let mut checks = String::new();
        for w in &info.measure_watch {
            let Some(e) = w.elem.map(|x| self.el(x)).filter(|e| e.owning_repeat == Some(block)) else { continue };
            let (it, v) = (self.item(e), self.var(e));
            let marks: String = w.readers.iter().map(|&r| {
                let slot = &info.slots[r as usize];
                let to = if self.slot_block(slot) == Some(block) { row } else { "self." };
                format!("                {to}dirty.or_sparse({g}::MASKS[{g}::{}]);\n", self.slot_id(slot, info))
            }).collect();
            let _ = write!(checks, "            let dil_s = cx.tree.implicit_size({it}, c);\n            if {row}meas_{v}.w >= 0.0 && dil_s != {row}meas_{v} {{\n                {row}meas_{v} = dil_s;\n{marks}                re = true;\n            }}\n");
            if e.instance_of.is_some() {
                let _ = write!(checks, "            let dil_o = Size {{ w: if {row}own_{v}.w < 0.0 {{ -1.0 }} else {{ cx.tree.own_size({it}, c, false) }}, h: if {row}own_{v}.h < 0.0 {{ -1.0 }} else {{ cx.tree.own_size({it}, c, true) }} }};\n            if dil_o != {row}own_{v} {{\n                {row}own_{v} = dil_o;\n{marks}                re = true;\n            }}\n");
            }
        }
        if checks.is_empty() {
            return (String::new(), String::new());
        }
        let open = "        let own_need = need;\n        need = false;\n".to_string();
        let checks = format!("        let kids = need;\n        need = need || own_need;\n        if kids {{\n            let mut re = false;\n{checks}            if re && {row}meas_depth < 8 {{\n                {row}meas_depth += 1;\n                if {again} {{\n                    need = true;\n                }}\n                {row}meas_depth -= 1;\n            }}\n        }}\n");
        (open, checks)
    }

    /// What a `<=>` binding on a copy's component last gave it (twoway.rs), per row.
    fn copy_pushed(&self, info: &Info, e: &Element, init: bool) -> String {
        self.pushed(info).into_iter().filter(|x| std::ptr::eq(x.2, e)).map(|(hi, ty, _)| if init { format!("            dil_pushed{hi}: None,\n") } else { format!("    dil_pushed{hi}: Option<{ty}>,\n") }).collect()
    }

    pub(super) fn copy_anim_inits(&self, info: &Info, e: &Element) -> String {
        let anims: String = self.anims_on(info, e).map(|a| format!("            {}: Default::default(),\n", a.var.trim_end_matches('_'))).collect();
        anims + &self.polls_on(info, e).map(|s| format!("            {}: None,\n", self.poll_seen(s, e))).collect::<String>() + &self.copy_watch_fields(info, e, true) + &self.copy_pushed(info, e, true) + &self.copy_broken(info, e, true) + &self.copy_measure_fields(info, e, true) + &self.copy_object_field(e, true) + &self.copy_request_fields(e, true)
    }

    /// The reads of a copy's element that are polled: `visible`, `enabled`, and what the
    /// runtime or a held component changes by itself.
    fn polls_on<'i>(&'i self, info: &'i Info, e: &'i Element) -> impl Iterator<Item = &'i Slot> {
        info.slots.iter().filter(move |s| Self::polled(s) && s.elem.is_some_and(|x| std::ptr::eq(self.el(x), e)))
    }

    pub(super) fn polled(s: &Slot) -> bool {
        s.is_shown || s.is_enabled || s.is_scroll || (s.is_poll && s.through_base.is_none())
    }

    /// (the read, its type) of one.
    fn copy_read(&self, s: &Slot, e: &Element) -> (String, String) {
        if s.is_poll {
            return self.poll_read(s).unwrap_or_else(|| (self.todo("a polled read of this kind"), "bool".to_string()));
        }
        if s.is_scroll {
            // a view of its own keeps count of what moved it; a ScrollView has its offset
            let get = if e.kind == "ScrollView" { "offset()" } else { "scroll_serial()" };
            return (format!("cx.tree.flk({}).{get}", self.item(e)), "f32".to_string());
        }
        let what = if s.is_shown { "visible" } else { "enabled" };
        (format!("cx.tree.effective_{what}({})", self.item(e)), "bool".to_string())
    }

    /// The row's member for what was last seen of it (None: not looked at yet).
    fn poll_seen(&self, s: &Slot, e: &Element) -> String {
        if s.is_poll {
            return format!("seen_poll{}", s.index);
        }
        if s.is_scroll {
            return format!("seen_scroll{}", s.index);
        }
        format!("seen_{}_{}", if s.is_shown { "shown" } else { "enabled" }, self.var(e))
    }

    /// In poll_scroll: each copy polls its own (dilc: Rep::dil_poll_scroll_).
    pub(super) fn copy_polls(&self, o: &mut String, info: &Info, g: &str) {
        for s in info.slots.iter().filter(|s| Self::polled(s)) {
            let Some(e) = s.elem.map(|x| self.el(x)).filter(|e| e.owning_repeat.is_some()) else { continue };
            let (seen, (read, _), id) = (self.poll_seen(s, e), self.copy_read(s, e), self.slot_id(s, info));
            // the change handlers the poll runs, as the component's own does (watch_calls)
            let places = e.owning_repeat.map(|b| self.el(b)).map_or(String::new(), |b| format!("{}, k{}", self.outer_args(b), b.repeat_index));
            let pushed: Vec<i32> = self.pushed(info).into_iter().map(|x| x.0).collect();
            o.push_str(&self.each_copy(e, "self.", &|p| {
                let (mut was, mut calls) = (String::new(), String::new());
                for &hi in &s.changed_handlers {
                    let edge = info.elements.iter().flat_map(|&id| self.el(id).handlers.iter()).find(|h| h.index == hi).map_or(0, |h| h.edge);
                    let call = format!("                self.h{hi}(cx, c, up{places});\n");
                    if pushed.contains(&hi) {
                        let _ = write!(calls, "                if {p}dil_pushed{hi}.take().as_ref() != {p}{seen}.as_ref() {{\n    {call}                }}\n");
                    } else if edge != 0 && s.is_poll {
                        let not = if edge > 0 { "!=" } else { "==" };
                        let _ = write!(calls, "                if {p}{seen} {not} Some(false) {{\n    {call}                }}\n");
                    } else {
                        calls.push_str(&call);
                    }
                }
                if !calls.is_empty() {
                    was = format!("            let dil_differs = {p}{seen}.clone().unwrap_or_default() != dil_now.clone().unwrap_or_default();\n");
                    calls = format!("            if dil_differs {{\n{calls}            }}\n");
                }
                format!("        let dil_now = Some({read});\n        if {p}{seen} != dil_now {{\n{was}            {p}{seen} = dil_now;\n            {p}dirty.or_sparse({g}::MASKS[{g}::{id}]);\n            moved = true;\n{calls}        }}\n")
            }));
        }
    }

    /// In rep<N>_new, once the copy is built: where each animation nothing binds starts.
    pub(super) fn copy_anim_seeds(&self, o: &mut String, info: &Info, e: &Element) {
        for a in self.anims_on(info, e) {
            let Some(spec) = a.spec else { continue };
            if e.props.iter().any(|x| x.spec.is_some_and(|sp| crate::sema::same_field(sp, spec)) && x.value.is_some() && x.slot >= 0 && !info.slots[x.slot as usize].source) {
                continue;
            }
            let (an, it) = (self.copy_anim_var(a), self.item(e));
            if spec.sink == Sink::Size {
                let _ = writeln!(o, "        {{ let (dil_frac, dil_off) = (cx.tree.n({it}).{f}_frac, cx.tree.n({it}).{f}_off); {an}.set(&mut cx.tree, dil_frac as f64, dil_off as f64); }}", f = spec.field);
            } else if spec.ty == TypeKind::Color {
                let _ = writeln!(o, "        {{ let dil_v = {}; {an}.set(&mut cx.tree, dil_v); }}", self.place(e, spec.field));
            } else {
                let _ = writeln!(o, "        {{ let dil_v = {}; {an}.set(&mut cx.tree, dil_v as f64); }}", self.place(e, spec.field));
            }
        }
    }

    /// An animation's member: the component's, or the row's.
    pub(super) fn copy_anim_var(&self, a: &AnimInfo) -> String {
        match a.elem.map(|e| self.el(e)) {
            Some(e) if e.owning_repeat.is_some() => format!("{}{}", self.scope_path(e), a.var.trim_end_matches('_')),
            _ => Self::anim_var(a),
        }
    }

    /// In step_anims: each copy's animations advance, write the element, and dirty what
    /// reads it in that copy.
    pub(super) fn copy_anim_steps(&self, o: &mut String, info: &Info, g: &str) {
        for a in info.anims.iter().filter(|a| self.copy_anim(a)) {
            let (Some(el), Some(spec)) = (a.elem, a.spec) else { continue };
            let e = self.el(el);
            let (an, it) = (self.copy_anim_var(a), self.item(e));
            let slot = self.anim_slot(info, a);
            o.push_str(&self.each_copy(e, "self.", &|p| {
                let mut s = format!("        if {an}.step(&mut cx.tree, c) {{\n");
                if spec.sink == Sink::Size {
                    let _ = writeln!(s, "            cx.tree.n({it}).{f}_frac = {an}.frac();\n            cx.tree.n({it}).{f}_off = {an}.off() * c.scale;", f = spec.field);
                } else {
                    let scale = if spec.length { " * c.scale" } else { "" };
                    let _ = writeln!(s, "            {} = {an}.value(){scale};", self.place(e, spec.field));
                }
                if spec.geometry {
                    let _ = writeln!(s, "            cx.tree.relayout({it});");
                } else {
                    let _ = writeln!(s, "            cx.tree.repaint({});", self.drawn_item(e));
                }
                if slot >= 0 {
                    let _ = writeln!(s, "            {p}dirty.or_sparse({g}::MASKS[{g}::{}]);", self.slot_id(&info.slots[slot as usize], info));
                } else if spec.geometry {
                    let _ = writeln!(s, "            {p}layout_dirty.set(true);");
                }
                s.push_str("            moved = true;\n        }\n");
                s
            }));
        }
    }

    /// The `on<Prop>Changed` handlers on properties a copy keeps (dilc's block_watches):
    /// (the element keeping the property, its index there, the handler's element and index).
    fn copy_watches(&self, info: &Info) -> Vec<(&'a Element, usize, &'a Element, i32)> {
        let f = self.f;
        let mut out = Vec::new();
        for e in info.elements.iter().map(|&id| f.elem(id)).filter(|e| e.owning_repeat.is_some()) {
            for h in e.handlers.iter().filter(|h| h.kind == HandlerKind::Changed) {
                if let Some(MemberRef { owner: Owner::Elem(on), index, .. }) = h.prop {
                    out.push((f.elem(on), index as usize, e, h.index));
                }
            }
        }
        out
    }

    /// In run_changed: each copy runs its watches when the value is not the one it last
    /// saw; the first look only remembers.
    pub(super) fn copy_changed(&self, o: &mut String, info: &Info) {
        let watches = self.copy_watches(info);
        for (i, &(on, p, e, _)) in watches.iter().enumerate() {
            if watches[..i].iter().any(|w| std::ptr::eq(w.0, on) && w.1 == p) {
                continue;
            }
            let Some(b) = e.owning_repeat.map(|b| self.el(b)) else { continue };
            let name = self.prop_field(&on.block_props[p].name);
            let places = format!("{}, k{}", self.outer_args(b), b.repeat_index);
            let calls: String = watches.iter().filter(|w| std::ptr::eq(w.0, on) && w.1 == p).map(|w| format!("                self.h{}(cx, c, up{places});\n", w.3)).collect();
            let plain = name.trim_start_matches("r#");
            o.push_str(&self.each_copy(on, "self.", &|row| format!("        let dil_now = Some({row}{name}.clone());\n        if {row}dil_seen_{plain} != dil_now {{\n            let dil_first = {row}dil_seen_{plain}.is_none();\n            {row}dil_seen_{plain} = dil_now;\n            if !dil_first {{\n{calls}                dil_ran = true;\n            }}\n        }}\n")));
        }
    }

    /// The `on<Prop>Changed` handlers a copy's Connections writes on a global (dilc's
    /// block_global_watches, dilc review 2026-10-22): (the block's element, the handler's
    /// element, the handler). Sema keeps them off the component's own poll of the global,
    /// which cannot reach a copy's handler.
    fn copy_global_watches(&self, info: &Info) -> Vec<(&'a Element, &'a Element, &'a crate::ast::Handler)> {
        let f = self.f;
        let mut out = Vec::new();
        for e in info.elements.iter().map(|&id| f.elem(id)) {
            let Some(b) = e.owning_repeat.map(|b| self.el(b)) else { continue };
            for h in e.handlers.iter().filter(|h| h.kind == HandlerKind::GlobalChanged && h.watched_global.is_some() && h.watched_global_prop >= 0) {
                out.push((b, e, h));
            }
        }
        out
    }

    /// The global's version read, and the copy's member keeping what it last saw.
    fn copy_global_read(&self, h: &crate::ast::Handler) -> (String, String) {
        let gl = &self.f.globals[h.watched_global.expect("a global watch").idx()];
        let prop = snake(&gl.props[h.watched_global_prop as usize].name).trim_start_matches("r#").to_string();
        (format!("{}::{prop}_version(cx)", gl.name), format!("dil_gseen{}", h.index))
    }

    /// In run_changed: each copy runs its global watches when the global's version is not
    /// the one it last saw; the first look only remembers (as a copy made or attached
    /// again sees no change).
    pub(super) fn copy_global_changed(&self, o: &mut String, info: &Info) {
        for (b, e, h) in self.copy_global_watches(info) {
            let (read, seen) = self.copy_global_read(h);
            let places = format!("{}, k{}", self.outer_args(b), b.repeat_index);
            o.push_str(&self.each_copy(e, "self.", &|row| format!("        let dil_now = Some({read});\n        if {row}{seen} != dil_now {{\n            let dil_first = {row}{seen}.is_none();\n            {row}{seen} = dil_now;\n            if !dil_first {{\n                self.h{}(cx, c, up{places});\n                dil_ran = true;\n            }}\n        }}\n", h.index)));
        }
    }

    /// Whether component `c`, or one it holds, has watches in its copies.
    fn watches_in_copies(&self, c: CompId) -> bool {
        let f = self.f;
        self.infos.iter().filter(|i| i.comp == Some(c)).any(|i| !self.copy_watches(i).is_empty() || !self.copy_global_watches(i).is_empty() || i.elements.iter().filter_map(|&e| f.elem(e).instance_of).any(|h| h != c && self.watches_in_copies(h)))
    }

    /// Whether an on<Property>Changed can be waiting in component `c` or below it (dilc's
    /// has_watch, and the copies' own watches).
    fn watch_can_wait(&self, c: CompId) -> bool {
        self.f.components[c.idx()].has_watch || self.watches_in_copies(c)
    }

    /// In build, beside what is pending: a watched value that moved after run_changed
    /// asks for the next frame (dilc's dil_watch_due_).
    pub(super) fn watch_due_test(&self, info: &Info) -> &'static str {
        if info.comp.is_some_and(|c| self.watch_can_wait(c)) { " || self.dil_watch_due(cx)" } else { "" }
    }

    pub(super) fn watch_due_method(&self, o: &mut String, info: &Info) {
        let Some(c_id) = info.comp.filter(|&c| self.watch_can_wait(c)) else { return };
        let f = self.f;
        o.push_str("\n    /// An on<Property>Changed waits for the next frame, here or below.\n    pub fn dil_watch_due(&self, cx: &Cx) -> bool {\n");
        // Its own: a property that changed after this frame's run_changed -- a size read
        // from where the layout put things, worked out in the passes that follow it. With
        // no frame asked for, its handler waited for the next touch: a SplitView's panes
        // and a StackView's page kept the width of before a window's resize (DIL's review
        // 2026-11-15; here 2026-12-23).
        let c = &f.components[c_id.idx()];
        if c.props.iter().enumerate().any(|(i, _)| self.changed_handler(info, Some(crate::sema::members::comp_prop(c_id, i)))) {
            o.push_str("        if self.changed.any() {\n            return true;\n        }\n");
        }
        for (on, p, _, _) in self.copy_watches(info) {
            let name = self.prop_field(&on.block_props[p].name);
            let plain = name.trim_start_matches("r#");
            o.push_str(&self.each_copy(on, "self.", &|row| format!("        if {row}dil_seen_{plain}.as_ref().is_some_and(|s| *s != {row}{name}) {{\n            return true;\n        }}\n")));
        }
        for (_, e, h) in self.copy_global_watches(info) {
            let (read, seen) = self.copy_global_read(h);
            o.push_str(&self.each_copy(e, "self.", &|row| format!("        if {row}{seen}.is_some_and(|s| s != {read}) {{\n            return true;\n        }}\n")));
        }
        for e in info.elements.iter().map(|&e| f.elem(e)).filter(|e| !e.pseudo && e.instance_of.is_some_and(|h| self.watch_can_wait(h))) {
            let v = self.var(e);
            let test = |p: &str| format!("        if {p}{v}.read(cx).is_some_and(|k| k.dil_watch_due(cx)) {{\n            return true;\n        }}\n");
            if e.owning_repeat.is_some() {
                o.push_str(&self.each_copy(e, "self.", &|p| test(p)));
            } else {
                o.push_str(&test("self."));
            }
        }
        o.push_str("        false\n    }\n");
    }

    /// The row's members for that, of the properties `e` keeps.
    /// The row's members for its copy-own global watches: the version each last saw.
    pub(super) fn copy_global_fields(&self, info: &Info, b: &Element, init: bool) -> String {
        self.copy_global_watches(info).into_iter().filter(|w| std::ptr::eq(w.0, b)).map(|(_, _, h)| {
            let (_, seen) = self.copy_global_read(h);
            if init { format!("            {seen}: None,\n") } else { format!("    {seen}: Option<u32>,\n") }
        }).collect()
    }

    fn copy_watch_fields(&self, info: &Info, e: &Element, init: bool) -> String {
        let mut seen: Vec<usize> = self.copy_watches(info).into_iter().filter(|w| std::ptr::eq(w.0, e)).map(|w| w.1).collect();
        seen.sort_unstable();
        seen.dedup();
        seen.into_iter().map(|p| {
            let name = self.prop_field(&e.block_props[p].name);
            let name = name.trim_start_matches("r#");
            if init { format!("            dil_seen_{name}: None,\n") } else { format!("    dil_seen_{name}: Option<{}>,\n", self.rust_type(&e.block_props[p].ty)) }
        }).collect()
    }

    /// The components held by copies of this component's blocks.
    pub(super) fn copy_instances(&self, info: &Info) -> Vec<&'a Element> {
        let f = self.f;
        info.elements.iter().map(|&e| f.elem(e)).filter(|e| e.instance_of.is_some() && e.owning_repeat.is_some() && !e.pseudo).collect()
    }

    /// `body` run for every copy that holds `e`, outer copies first. It is handed the
    /// copy's path (`self.rep0[k0].`), `prefix` naming what the path starts at.
    pub(super) fn each_copy(&self, e: &Element, prefix: &str, body: &dyn Fn(&str) -> String) -> String {
        let Some(b) = e.owning_repeat.map(|b| self.el(b)) else { return String::new() };
        let path = |s: String| s.replacen("self.", prefix, 1);
        let mut chain = vec![b];
        while let Some(up) = chain.last().and_then(|x| x.owning_repeat).map(|x| self.el(x)) {
            chain.push(up);
        }
        let mut o = String::new();
        for x in chain.iter().rev() {
            let _ = writeln!(o, "        for k{} in 0..{}.len() {{", x.repeat_index, path(self.vec_path(x)));
        }
        o.push_str(&body(&path(self.copy_path(b))));
        for _ in &chain {
            o.push_str("        }\n");
        }
        o
    }

    /// The block whose copies run handler `h`: the one the handler is written in. Of a
    /// Connections that is where the Connections is, whatever it listens to (`on`).
    pub(super) fn heard_in(&self, info: &Info, on: &Element, h: &crate::ast::Handler) -> Option<&'a Element> {
        let f = self.f;
        let written = info.elements.iter().map(|&id| f.elem(id)).find(|e| e.kind == "Connections" && e.handlers.iter().any(|x| std::ptr::eq(x, h)));
        written.map_or(on.owning_repeat, |w| w.owning_repeat).map(|b| f.elem(b))
    }

    /// `body` run for every copy of block `b` that is in use, outer copies first; below the
    /// copy of `from` the code is already in, when there is one. It is handed the copy's
    /// places (`, k0, k1`). A copy a reusing view has set aside hears nothing (DIL unlinks
    /// it), and what a handler does to the copies is met by looking at their number again.
    pub(super) fn each_hearing(&self, b: &Element, from: Option<crate::ast::ElemId>, prefix: &str, body: &dyn Fn(&str) -> String) -> String {
        let path = |s: String| s.replacen("self.", prefix, 1);
        let mut chain = vec![b];
        while let Some(up) = chain.last().and_then(|x| x.owning_repeat).filter(|&x| Some(x) != from).map(|x| self.el(x)) {
            chain.push(up);
        }
        let mut o = String::new();
        for x in chain.iter().rev() {
            let n = x.repeat_index;
            let _ = writeln!(o, "        let mut dil_n{n} = 0;\n        while dil_n{n} < {}.len() {{\n            let k{n} = dil_n{n};\n            dil_n{n} += 1;", path(self.vec_path(x)));
            if self.copies_wait(x)
                && let Some(view) = x.parent.map(|v| self.item(self.el(v)))
            {
                let _ = writeln!(o, "            if cx.tree.copy_set_aside({}, u64::from({}owner)) {{\n                continue;\n            }}", path(view), path(self.copy_path(x)));
            }
        }
        o.push_str(&body(&format!("{}, k{}", self.outer_args(b), b.repeat_index)));
        for _ in &chain {
            o.push_str("        }\n");
        }
        o
    }

    /// Hands a walk to every copy's component; `then` is run when it answers true.
    pub(super) fn ask_copies(&self, e: &Element, walk: &str, then: Option<&str>) -> String {
        self.each_copy(e, "self.", &|p| {
            let ask = self.ask_kid(e, p, walk, "up");
            match then {
                Some(then) => format!("        if {ask} {{\n            {then}\n        }}\n"),
                None => format!("        {ask};\n"),
            }
        })
    }

    /// In rep<N>_flush: the components this copy holds are flushed with it, and it does
    /// not rest while one is awake.
    pub(super) fn copy_held_flush(&self, mine: &[&Element], row: &str) -> (String, String) {
        let (mut flush, mut rest) = (String::new(), String::new());
        for e in mine.iter().filter(|e| e.instance_of.is_some()) {
            let ask = self.ask_kid(e, &format!("{row}."), "Flush(level)", "up");
            let _ = writeln!(flush, "        if {ask} {{\n            need = true;\n        }}");
            if rest.is_empty() {
                let _ = write!(rest, " && rdil_ui::generated::at_rest(&{row}.dil_kids)");
            }
        }
        (flush, rest)
    }

    /// Whether components of this type are held by copies, or by one that is: such a one
    /// has to be able to take itself apart.
    pub(super) fn needs_destroy(&self, c: CompId) -> bool {
        // Any component may be held by a copy in a file this one never sees: another file
        // imports it (D49), as every screen does a control of the library (R8). So each
        // can take itself apart. (Unused, the method is not linked.) What follows is how
        // it was decided while one file was all there was.
        if c.idx() < self.f.components.len() {
            return true;
        }
        let f = self.f;
        let mut set: Vec<CompId> = self.infos.iter().flat_map(|i| i.elements.iter()).map(|&e| f.elem(e)).filter(|e| e.owning_repeat.is_some()).filter_map(|e| e.instance_of).collect();
        let mut i = 0;
        while i < set.len() {
            let held = set[i];
            for e in self.infos.iter().filter(|x| x.comp == Some(held)).flat_map(|x| x.elements.iter()).map(|&e| f.elem(e)) {
                if let Some(ci) = e.instance_of.filter(|ci| !set.contains(ci)) {
                    set.push(ci);
                }
            }
            i += 1;
        }
        set.contains(&c)
    }

    /// `dil_destroy`: everything this component made goes -- what its copies hold, the
    /// components it holds, its items, its models.
    pub(super) fn destroy_method(&self, o: &mut String, info: &Info) {
        let Some(c) = info.comp else { return };
        if !self.needs_destroy(c) {
            return;
        }
        let f = self.f;
        let _ = writeln!(o, "\n    /// Takes apart what this component made, before it leaves the store.\n    pub fn dil_destroy(&mut self, cx: &mut Cx) {{");
        // what Rust connected to its signals goes with it (D82)
        if !self.f.components[c.idx()].callbacks.is_empty() {
            let _ = writeln!(o, "        rdil_ui::signals::forget_owner(cx, self.owner);");
        }
        let all: Vec<&Element> = info.elements.iter().map(|&e| f.elem(e)).collect();
        // Its Component.onDestruction first, as DIL's destructor runs it: a control held by
        // an `if` that turns false lets its popup go there (popup_drop). No frame here, as
        // in DIL: a Ctx of the last frame's scale and bounds. Once (`gone_ran`): a created
        // one's dil_gone may have run them.
        let gone: String = all.iter().filter(|e| e.owning_repeat.is_none()).flat_map(|e| e.handlers.iter()).filter(|h| h.kind == HandlerKind::Destruction).map(|h| format!("            self.h{}(cx, &dil_c, &mut NoUp);\n", h.index)).collect();
        if !gone.is_empty() {
            // (what they send that finds no owner -- nothing holds this one now -- waits on
            // the tree's notes for the frame's dispatcher: D67)
            let _ = writeln!(o, "        if !std::mem::replace(&mut self.st.gone_ran, true) {{\n            let dil_c = Ctx {{ scale: self.st.last_scale, dt: 0.0, bounds: self.st.last_bounds, px: 1.0, time: 0.0, session: Default::default() }};\n            cx.tree.begin_teardown();\n{gone}            cx.tree.end_teardown();\n        }}");
        }
        // an item this component wrote ToolTip.* on goes: its tip, if up, with it (DIL's
        // ~TipAttached; tip.rs's doc says the writer does this as it is taken apart)
        for e in all.iter().filter(|e| e.owning_repeat.is_none() && e.props.iter().any(|a| a.name.starts_with("ToolTip."))) {
            let _ = writeln!(o, "        rdil_ui::tip::tip_gone(cx, {});", self.item(e));
        }
        // a page's StackView handlers leave the stack runtime with what wrote them
        for h in all.iter().flat_map(|e| e.handlers.iter()).filter(|h| h.kind == HandlerKind::StackEvent) {
            let _ = writeln!(o, "        rdil_ui::nav::stack_page_unhook(cx, Fire {{ owner: self.owner, index: {} }});", h.index);
        }
        for &b in &info.repeats {
            let b = self.el(b);
            if b.owning_repeat.is_none() {
                let n = b.repeat_index;
                let _ = writeln!(o, "        for dil_r in std::mem::take(&mut self.rep{n}) {{\n            Self::rep{n}_drop(cx, dil_r);\n        }}");
            }
        }
        for e in all.iter().rev().filter(|e| e.owning_repeat.is_none()) {
            let v = self.var(e);
            if matches!(e.kind.as_str(), "ListModel" | "SortFilterModel") {
                let _ = writeln!(o, "        cx.remove_model(self.{v});");
            } else if Self::made_as_anim(e) {
                let _ = writeln!(o, "        cx.tree.destroy_animation(self.{v});");
            } else if e.pseudo || Self::is_handler_elem(e) || !e.attached_as.is_empty() {
                continue;
            } else if e.instance_of.is_some() {
                let _ = writeln!(o, "        rdil_ui::created::take_apart(cx, self.{v});");
            } else {
                let _ = writeln!(o, "        cx.tree.destroy(self.{v});");
            }
        }
        let _ = writeln!(o, "    }}");
    }

    /// The dispatch arm of a copy's signal handler: the one a component's own has, with
    /// the copy's places handed after `up`.
    pub(super) fn copy_signal_arm(call: &str, index: i32, places: &str) -> String {
        let call = call.replace("h#", &format!("h{index}")).replace("(cx, c, up", &format!("(cx, c, up{places}"));
        format!("                {index} => {{ {}; }}", call.trim_end_matches(';'))
    }
}
