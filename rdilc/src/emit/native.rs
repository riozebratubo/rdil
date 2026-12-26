//! `native { }` bodies of a component (DECISIONS D14, D47): the app's own Rust, pasted
//! into a method of a view of the component, so that `self` is DIL-shaped -- the
//! properties by their getters and setters, the callbacks by `emit_<name>`, `scale()`, and
//! `self.<id>()` the element's typed runtime struct. A body that writes a field says so
//! itself, with `self.repaint(self.<id>_item())` or `relayout`.
//!
//! Where it differs from D14: a `reads(...)` function's `self` is not `&self`, since
//! reaching an element's struct borrows the tree mutably.

use super::{Emitter, snake};
use crate::ast::{Element, FuncDecl, Handler, TypeKind};
use crate::sema::info::Info;
use std::fmt::Write as _;

impl<'a> Emitter<'a> {
    /// Whether a component's native code asks for `self.me()` (D77): it gets a `<Comp>Me`
    /// token, and its run_later takes what was queued for it.
    pub(super) fn uses_me(&self, info: &Info) -> bool {
        let Some(c) = info.comp.map(|c| &self.f.components[c.idx()]) else { return false };
        let asks = |t: &str| t.contains("me()");
        !c.imported && (c.funcs.iter().any(|f| f.natives().any(asks)) || info.elements.iter().any(|&e| self.el(e).handlers.iter().any(|h| h.natives().any(asks))))
    }

    /// Whether anything in the file asks for `self.me()`.
    pub(super) fn file_uses_me(&self) -> bool {
        self.infos.iter().any(|i| self.uses_me(i))
    }

    fn has_native(&self, info: &Info) -> bool {
        let Some(c) = info.comp.map(|c| &self.f.components[c.idx()]) else { return false };
        // (an imported component's view is its own module's)
        !c.imported && (c.funcs.iter().any(|f| f.natives().next().is_some()) || info.elements.iter().any(|&e| self.el(e).handlers.iter().any(|h| h.has_native())))
    }

    /// The typed accessor of an element: the tree's method and the type it lends.
    fn native_part(&self, e: &Element) -> (String, &'static str) {
        // an element with no typed part of its own (a Shape, a ShapePath) is its node: asking
        // place() for one would note a property it cannot place
        let typed = matches!(
            self.item_kind(e),
            "Text" | "TextInput" | "TextEdit" | "Timer" | "Image" | "Item" | "Rectangle" | "MouseArea" | "Flickable" | "ScrollView" | "DropArea" | "ListView" | "GridView" | "MasonryView" | "PathView" | "TableView"
                | "HorizontalHeaderView" | "VerticalHeaderView" | "TreeView" | "VerticalLayout" | "HorizontalLayout" | "GridLayout" | "Row" | "Column" | "Flow" | "Grid" | "StackLayout" | "ScrollBar" | "ScrollIndicator"
        );
        if !typed || Self::is_anim_elem(e) || Self::is_handler_elem(e) {
            return ("n".to_string(), "rdil_ui::Node");
        }
        let path = self.place(e, "dil_field");
        let part = path.strip_prefix("cx.tree.").and_then(|p| p.split('(').next()).unwrap_or("n");
        let ty = match part {
            "panel" => "rdil_ui::Panel",
            "ctr" => "Container",
            "txt" => "Text",
            "area" => "MouseArea",
            "flk" => "Flickable",
            "sview" => "rdil_ui::flick::ScrollViewOptions",
            "lv" => "ViewProps",
            "bar" => "ScrollBar",
            "dropa" => "DropArea",
            "img" => "Image",
            "boxl" => "BoxLayout",
            "gridl" => "GridLayout",
            "pos" => "Positioner",
            "flow" => "Flow",
            "grid" => "Grid",
            "stack" => "StackLayout",
            "edit" => "TextInput",
            "timer" => "Timer",
            _ => return ("n".to_string(), "rdil_ui::Node"),
        };
        (part.to_string(), ty)
    }

    /// The app's file-level blocks, and each component's view.
    pub(super) fn native_defs(&self, o: &mut String) {
        let views: Vec<&Info> = self.infos.iter().filter(|i| self.has_native(i)).collect();
        // (always: a file with no native function may still hold one -- a native struct's
        // type, or what the file does as the program starts, D60)
        for n in &self.f.natives {
            let back = self.dl_back();
            let back = if back.is_empty() { String::new() } else { format!("\n{}", back.trim_end()) };
            let _ = writeln!(o, "\n{}{}{back}", self.dl_native(n.line), n.text);
        }
        for info in views {
            let Some(c) = info.comp.map(|c| &self.f.components[c.idx()]) else { continue };
            let name = &c.name;
            let _ = writeln!(o, "\n/// `self` in {name}'s native bodies.\npub struct {name}Native<'a> {{\n    this: &'a mut {name},\n    cx: &'a mut Cx,\n    c: &'a Ctx,\n    up: Option<&'a mut dyn {name}Up>,\n}}");
            let _ = writeln!(o, "\n#[allow(dead_code, unused_variables, private_interfaces, clippy::all)]\nimpl {name}Native<'_> {{\n    pub fn scale(&self) -> f32 {{\n        self.c.scale\n    }}\n    pub fn repaint(&mut self, id: ItemId) {{\n        self.cx.tree.repaint(id);\n    }}\n    pub fn relayout(&mut self, id: ItemId) {{\n        self.cx.tree.relayout(id);\n        self.cx.tree.request_layout();\n    }}\n    pub fn cx(&mut self) -> &mut Cx {{\n        self.cx\n    }}\n    /// The frame's context (DIL's `c`).\n    pub fn c(&self) -> &Ctx {{\n        self.c\n    }}\n    /// The item this component contributes: also its handle, and what the runtime's\n    /// registries know it by (D42, D59).\n    pub fn dil_root_item(&self) -> ItemId {{\n        self.this.root()\n    }}\n    /// Where this control was written, for one whose root is in the overlay: a menu\n    /// written in a button opens under that button (DIL's `dil_overlay_parent_`).\n    pub fn overlay_parent(&self) -> Option<ItemId> {{\n        self.cx.tree.overlay_parent(self.this.root())\n    }}\n    pub fn set_overlay_parent(&mut self, at: Option<ItemId>) {{\n        let dil_me = self.this.root();\n        self.cx.tree.set_overlay_parent(dil_me, at);\n    }}\n    /// What it holds is to be laid out again (DIL's `self.layout_dirty_ = true`): a body\n    /// wrote sizes nothing declared depends on.\n    pub fn mark_layout(&mut self) {{\n        self.this.st.layout_dirty.set(true);\n    }}\n    /// Runs `f` with the context and a dispatcher that reaches every component from\n    /// inside this one: what a call into the runtime that may call back is given (D59).\n    /// A component in the store lends itself to it meanwhile (D66): a call that comes back\n    /// to it through its holder reaches it, as DIL's does, and the dispatcher reaches it\n    /// through the store too, one reference at a time.\n    pub fn with_dispatch<R>(&mut self, f: impl FnOnce(&mut Cx, rdil_ui::input::Dispatch<'_>) -> R) -> R {{\n        let (mut f, mut r) = (Some(f), None);\n        self.dil_dispatched(&mut |cx, d| r = f.take().map(|f| f(cx, d)));\n        r.expect(\"the call was made\")\n    }}\n    /// (one copy a component, whatever calls)\n    #[inline(never)]\n    fn dil_dispatched(&mut self, f: &mut dyn FnMut(&mut Cx, rdil_ui::input::Dispatch<'_>)) {{\n        let c = self.c;\n        if let Some(id) = self.this.st.me {{\n            let h: Handle<{name}> = Handle::from_id(id);\n            let up = self.up.as_deref_mut();\n            return h.lend(self.cx, &mut *self.this, |cx| match up {{\n                Some(up) => f(cx, &mut |cx, fr, args| {{\n                    h.try_update(cx, |k, cx| k.dil_fire_out(cx, c, fr, args, &mut *up));\n                }}),\n                None => f(cx, &mut |cx, fr, args| {{\n                    h.try_update(cx, |k, cx| k.dil_fire_out(cx, c, fr, args, &mut NoUp));\n                }}),\n            }});\n        }}\n        let this = &mut *self.this;\n        match self.up.as_deref_mut() {{\n            Some(up) => f(self.cx, &mut |cx, fr, args| this.dil_fire_out(cx, c, fr, args, &mut *up)),\n            None => f(self.cx, &mut |cx, fr, args| this.dil_fire_out(cx, c, fr, args, &mut NoUp)),\n        }}\n    }}");
            if self.uses_me(info) {
                let _ = writeln!(o, "    /// This component, for a callback that writes it later (D77): `me.with(cx, |s| ..)`.\n    pub fn me(&self) -> {name}Me {{\n        {name}Me(self.this.root())\n    }}");
            }
            self.fire_accessors(o, info);
            // whether its holder gave it one of its root's properties: the component's own
            // binding of it stands aside (DIL's `dil_given_[..] & kGiven_x`)
            for n in &c.root_given {
                let _ = writeln!(o, "    pub fn given_{}(&self) -> bool {{
        self.this.given[{name}::GIVEN_{}]
    }}", snake(n).trim_start_matches("r#").replace('.', "_"), Self::given_id(n));
            }
            for (s, cb) in c.callbacks.iter().enumerate() {
                // whether anyone hears it: the holder wrote a handler on this instance, or
                // a function was connect()ed (DIL's `on_x_ != nullptr || x_signal().connected()`)
                let n = snake(&cb.name);
                let n = n.trim_start_matches("r#");
                let linked = if self.conn_emit(name, &cb.name, cb.params.len()).is_empty() { String::new() } else { info.comp.map_or(String::new(), |from| format!(" || !self.cx.tree.connected(self.this.root(), {}).is_empty()", self.signal_key(from, s as i32))) };
                let _ = writeln!(o, "    pub fn hears_{n}(&mut self) -> bool {{\n        let dil_o = self.this.owner();\n        self.up.as_deref().is_some_and(|up| up.hears_{n}(dil_o)){linked}\n    }}");
            }
            for p in c.props.iter().filter(|p| !p.is_alias && !p.is_default) {
                let (f, ty) = (self.prop_field(&p.name), self.rust_type(&p.ty));
                let n = f.trim_start_matches("r#");
                let ret = match p.ty.kind {
                    TypeKind::String => "&str".to_string(),
                    _ if Self::heavy(&p.ty) => format!("&{ty}"),
                    _ => ty.clone(),
                };
                let _ = writeln!(o, "    pub fn {f}(&self) -> {ret} {{\n        self.this.{f}()\n    }}");
                let derived = p.slot >= 0 && info.slots[p.slot as usize].derived;
                if !p.readonly && !(derived && !p.givable) {
                    let _ = writeln!(o, "    pub fn set_{n}(&mut self, v: {ty}) {{\n        self.this.set_{n}(self.cx, self.c, v);\n    }}");
                }
            }
            for cb in &c.callbacks {
                let n = snake(&cb.name);
                let n = n.trim_start_matches("r#");
                let params: String = cb.params.iter().enumerate().map(|(i, p)| format!(", a{i}: {}", self.rust_type(&p.ty))).collect();
                let args: String = (0..cb.params.len()).map(|i| format!(", a{i}")).collect();
                let _ = writeln!(o, "    pub fn emit_{n}(&mut self{params}) {{\n        if let Some(up) = self.up.as_deref_mut() {{\n            self.this.emit_{n}(self.cx, self.c, up{args});\n        }}\n    }}");
            }
            for fd in &c.funcs {
                // the view's method keeps `r#` (a function called `move`), `fn_<name>` needs none
                let raw = snake(&fd.name);
                let n = raw.trim_start_matches("r#");
                let params: String = fd.params.iter().enumerate().map(|(i, p)| format!(", a{i}: {}", self.rust_type(&p.ty))).collect();
                let args: String = (0..fd.params.len()).map(|i| format!(", a{i}")).collect();
                let ret = if matches!(fd.ret.kind, TypeKind::Void | TypeKind::Unknown) { String::new() } else { format!(" -> {}", self.rust_type(&fd.ret)) };
                let up = if fd.writes { ", self.up.as_deref_mut().expect(\"a function that writes, called from one that only reads\")" } else if self.takes_up(fd) { ", &mut NoUp" } else { "" };
                let _ = writeln!(o, "    pub fn {raw}(&mut self{params}){ret} {{\n        self.this.fn_{n}(self.cx, self.c{up}{args})\n    }}");
            }
            for &id in &info.elements {
                let e = self.el(id);
                // (a State, a Transition, an animation or a handler is no member a body reaches)
                // (a held component is reached by the item it contributes: `<id>_item()`)
                if !e.id.is_empty() && !e.made_id && !e.pseudo && e.instance_of.is_some() && e.owning_repeat.is_none() && e.attached_as.is_empty() {
                    let n = snake(&e.id);
                    let plain = n.trim_start_matches("r#");
                    if !c.props.iter().any(|p| snake(&p.name) == n) {
                        let _ = writeln!(o, "    pub fn {plain}_item(&self) -> ItemId {{\n        {}\n    }}", self.item(e).replace("self.", "self.this."));
                        // ...and its own properties and functions through `<id>_with`: DIL's
                        // `f0.set_text(t)` is `self.f0_with(|k, cx, c| k.set_text(cx, c, t))`.
                        // None while that component is running, or gone.
                        let (ty, v) = (self.inst_type(e), self.var(e));
                        let _ = writeln!(o, "    pub fn {plain}_with<R>(&mut self, f: impl FnOnce(&mut {ty}, &mut Cx, &Ctx) -> R) -> Option<R> {{\n        let (dil_h, dil_c) = (self.this.{v}, self.c);\n        dil_h.try_update(self.cx, |k, cx| f(k, cx, dil_c))\n    }}");
                    }
                    continue;
                }
                // (a bar written as `ScrollBar.vertical: ScrollBar { id: bar }` is an item too)
                if !e.id.is_empty() && !e.made_id && e.instance_of.is_none() && e.owning_repeat.is_none() && matches!(e.kind.as_str(), "ScrollBar" | "ScrollIndicator") && !e.attached_as.is_empty() {
                    let n = snake(&e.id);
                    if !c.props.iter().any(|p| snake(&p.name) == n) {
                        let _ = writeln!(o, "    pub fn {}_item(&self) -> ItemId {{\n        {}\n    }}", n.trim_start_matches("r#"), self.item(e).replace("self.", "self.this."));
                    }
                    continue;
                }
                // (a native object -- a WebSocket -- is reached through its own element, not a typed part)
                if e.id.is_empty() || e.made_id || e.pseudo || e.instance_of.is_some() || e.owning_repeat.is_some() || !e.attached_as.is_empty() || Self::is_anim_elem(e) || Self::is_object(e) || matches!(e.kind.as_str(), "Request" | "Query") || Self::is_behavior(e) || Self::is_handler_elem(e) || matches!(e.kind.as_str(), "StateGroup" | "State" | "Shortcut" | "ListModel" | "SortFilterModel" | "Component" | "Binding" | "Connections") {
                    continue;
                }
                let n = snake(&e.id);
                if ["scale", "repaint", "relayout", "cx"].contains(&n.as_str()) || c.props.iter().any(|p| snake(&p.name) == n) {
                    continue;
                }
                let it = self.item(e).replace("self.", "self.this.");
                let (part, ty) = self.native_part(e);
                let plain = n.trim_start_matches("r#");
                let _ = writeln!(o, "    pub fn {n}(&mut self) -> &mut {ty} {{\n        self.cx.tree.{part}({it})\n    }}\n    pub fn {plain}_item(&self) -> ItemId {{\n        {it}\n    }}");
            }
            let _ = writeln!(o, "}}");
            if self.uses_me(info) {
                let _ = writeln!(o, "\n/// {name} reached from a callback (D77): `with` queues the closure for its next\n/// frame, where it runs with {name}'s native view; nothing runs once it is gone.\n#[derive(Clone, Copy, PartialEq, Eq, Debug)]\npub struct {name}Me(ItemId);\n\n#[allow(dead_code)]\nimpl {name}Me {{\n    pub fn with(self, cx: &mut Cx, f: impl FnOnce(&mut {name}Native<'_>) + 'static) {{\n        let f: Box<dyn FnOnce(&mut {name}Native<'_>)> = Box::new(f);\n        rdil_ui::me::push(cx, self.0, Box::new(f));\n    }}\n}}");
            }
        }
    }

    /// The body of a native handler, inside its method. `params` are the generated
    /// method's (`, mut p_x: T`); the body names each as the handler wrote it, or as the
    /// signal declares it.
    pub(super) fn native_handler(&self, name: &str, h: &Handler, params: &str, ret: &str) -> String {
        self.native_run(name, &h.index.to_string(), &h.param_names, &h.native, h.native_line, (params, ret), false)
    }

    /// Native code of a handler, or of one merged into it (`n` tells them apart), run where it
    /// stands: a method of the native view, so its `return` leaves it alone. `names` is what
    /// it calls the parameters; `ret`, what it answers, or nothing.
    pub(super) fn native_run(&self, name: &str, n: &str, names: &[String], native: &str, line: i32, (params, ret): (&str, &str), shared: bool) -> String {
        let (mut takes, mut gives) = (String::new(), Vec::new());
        let carried = params.split(", mut ").skip(1).filter_map(|p| p.split_once(": "));
        for (i, (passed, ty)) in carried.enumerate() {
            let own = names.get(i).map_or_else(|| passed.trim_start_matches("p_").to_string(), Clone::clone);
            // (a sender's `from` comes before the first `mut`, so it is in none of these)
            takes += &format!(", p_{own}: {ty}");
            // (the handlers after it get the values too)
            gives.push(if shared { format!("{passed}.clone()") } else { passed.to_string() });
        }
        // (what answers something: a part's is weighed by the handler, a whole handler's is its)
        let returns = if ret.is_empty() { String::new() } else { format!(" -> {ret}") };
        let before = match (ret.is_empty(), shared) {
            (true, _) => "",
            (_, true) => "let dil_answer: bool = ",
            (_, false) => "return ",
        };
        let up = match (self.cur_up.get(), shared) {
            (false, _) => "None",
            (_, true) => "Some(&mut *up)",
            (_, false) => "Some(up)",
        };
        format!("        impl {name}Native<'_> {{
            #[allow(unused_variables)]
            fn dil_h{n}(&mut self{takes}){returns} {{
{}{}
{}            }}
        }}
        {before}{name}Native {{ this: self, cx, c, up: {up} }}.dil_h{n}({});
", self.dl_native(line), native, self.dl_back(), gives.join(", "))
    }

    /// The body of a native function, inside its method.
    pub(super) fn native_function(&self, name: &str, fd: &FuncDecl) -> String {
        let n = snake(&fd.name);
        let n = n.trim_start_matches("r#");
        let params: String = fd.params.iter().map(|p| format!(", {}: {}", p.name, self.rust_type(&p.ty))).collect();
        let args: String = fd.params.iter().map(|p| format!("p_{}, ", snake(&p.name).trim_start_matches("r#"))).collect();
        let ret = if matches!(fd.ret.kind, TypeKind::Void | TypeKind::Unknown) { String::new() } else { format!(" -> {}", self.rust_type(&fd.ret)) };
        let up = if self.takes_up(fd) { "Some(up)" } else { "None" };
        format!("        impl {name}Native<'_> {{\n            fn dil_f_{n}(&mut self{params}){ret} {{\n{}{}\n{}            }}\n        }}\n        {name}Native {{ this: self, cx, c, up: {up} }}.dil_f_{n}({})\n", self.dl_native(fd.native_line), fd.native, self.dl_back(), args.trim_end_matches(", "))
    }
}
