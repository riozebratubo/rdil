//! `native object` elements (DECISIONS D54; dil_emit.cpp's native_object_class): the
//! component holds the app's object as `Rc<AppType>`, made with `Default`, and calls the
//! type's own methods for its getters, setters and functions, as DIL does through a
//! pointer; the type keeps what changes behind interior mutability. A signal is a closure
//! the object is handed to call, `obj.on_<signal>(closure)`; what it carries waits in the
//! component until the next time it looks (DIL posts it to the frame thread too).
//!
//! In the tree it is an item that takes no room, as DIL's NativeObject is.

use super::{Emitter, snake};
use crate::ast::{Element, HandlerKind, NativeElementDecl};
use crate::sema::element_tables::{is_native_object, native_kind};
use crate::sema::info::Info;
use std::fmt::Write as _;

impl<'a> Emitter<'a> {
    pub(super) fn is_object(e: &Element) -> bool {
        e.instance_of.is_none() && is_native_object(&e.kind)
    }

    fn objects(&self, info: &Info) -> Vec<&'a Element> {
        info.elements.iter().map(|&id| self.el(id)).filter(|e| Self::is_object(e)).collect()
    }

    /// DIL's NativeObject is an item that takes no room: here too, in its place.
    pub(super) fn object_create(&self, e: &Element) -> Option<String> {
        Self::is_object(e).then(|| "cx.tree.create(rdil_ui::generated::Kind::Item(Container::default()))".to_string())
    }

    pub(super) fn object_var(e: &Element) -> String {
        format!("dil_obj{}", e.index)
    }

    /// The declarations whose members it has: its own, then what it derives from.
    pub(super) fn object_chain(e: &Element) -> Vec<&'static NativeElementDecl> {
        native_kind(&e.kind).map_or_else(Vec::new, |k| k.chain.iter().chain(std::iter::once(&k.decl).filter(|_| k.chain.is_empty())).collect())
    }

    /// (getter, setter) of the property of that name, as the object's type names them.
    pub(super) fn object_access(e: &Element, prop: &str) -> Option<(String, String)> {
        Self::object_chain(e).into_iter().find_map(|d| d.props.iter().position(|p| p.name == prop).and_then(|i| d.access.get(i)).map(|a| (a.getter.clone(), a.setter.clone())))
    }

    pub(super) fn object_read(&self, e: &Element, prop: &str) -> String {
        match Self::object_access(e, prop) {
            Some((get, _)) if !get.is_empty() => format!("{}{}.{get}()", self.object_scope(e), Self::object_var(e)),
            _ => self.todo("a read of a native object's property with no getter"),
        }
    }

    pub(super) fn object_write(&self, e: &Element, prop: &str, value: String) -> String {
        match Self::object_access(e, prop) {
            Some((_, set)) if !set.is_empty() => format!("{{ let dil_v = {value}; {}{}.{set}(cx, dil_v); }}", self.object_scope(e), Self::object_var(e)),
            _ => self.todo("a write of a native object's property with no setter"),
        }
    }

    pub(super) fn object_scope(&self, e: &Element) -> String {
        if e.owning_repeat.is_some() { self.scope_path(e) } else { "self.".to_string() }
    }

    /// A row's member for an object written in a block, and its start.
    pub(super) fn copy_object_field(&self, e: &Element, init: bool) -> String {
        if !Self::is_object(e) {
            return String::new();
        }
        let Some(k) = native_kind(&e.kind) else { return String::new() };
        if init { format!("            {}: Default::default(),\n", Self::object_var(e)) } else { format!("    {}: Rc<{}>,\n", Self::object_var(e), k.decl.cls) }
    }

    pub(super) fn object_fields(&self, o: &mut String, info: &Info) {
        for e in self.objects(info).into_iter().filter(|e| e.owning_repeat.is_none()) {
            let Some(k) = native_kind(&e.kind) else { continue };
            let _ = writeln!(o, "    {}: Rc<{}>,", Self::object_var(e), k.decl.cls);
        }
        if self.object_signals(info) {
            let _ = writeln!(o, "    /// what the objects' signals carried, until the next look\n    dil_signalled: Rc<std::cell::RefCell<Vec<Box<dyn std::any::Any>>>>,");
        }
    }

    pub(super) fn object_inits(&self, o: &mut String, info: &Info) {
        for e in self.objects(info).into_iter().filter(|e| e.owning_repeat.is_none()) {
            let _ = writeln!(o, "            {}: Default::default(),", Self::object_var(e));
        }
        if self.object_signals(info) {
            let _ = writeln!(o, "            dil_signalled: Default::default(),");
        }
    }

    fn object_signals(&self, info: &Info) -> bool {
        self.signalling(info).iter().any(|e| e.handlers.iter().any(|h| h.kind == HandlerKind::Signal))
    }

    /// What may signal: the objects, and the painted elements not in a view's copies.
    fn signalling(&self, info: &Info) -> Vec<&'a Element> {
        info.elements.iter().map(|&id| self.el(id)).filter(|e| Self::is_object(e) || (Self::is_painted(e) && e.owning_repeat.is_none())).collect()
    }

    /// The signal a handler of an object's hears, and what it carries.
    fn object_signal(&self, e: &Element, h: &crate::ast::Handler) -> Option<(String, Vec<String>)> {
        if !Self::is_object(e) && !Self::is_painted(e) {
            return None;
        }
        let sig = crate::sema::members::callback_decl(self.f, h.signal_of?);
        Some((snake(&sig.name).trim_start_matches("r#").to_string(), sig.params.iter().map(|p| self.rust_type(&p.ty)).collect()))
    }

    /// Whether a component, or one it holds, hears a native object's signal.
    pub(super) fn hears_objects(&self, c: crate::ast::CompId, depth: u32) -> bool {
        self.infos.iter().filter(|i| i.comp == Some(c)).any(|i| {
            self.object_signals(i) || self.has_requests(i) || (depth < 16 && i.elements.iter().any(|&e| self.el(e).instance_of.is_some_and(|k| self.hears_objects(k, depth + 1))))
        })
    }

    /// In construct(): each object is handed what to call.
    pub(super) fn object_connects(&self, o: &mut String, info: &Info) {
        for e in self.objects(info).into_iter().filter(|e| e.owning_repeat.is_none()) {
            self.object_connect(o, e);
        }
        for e in self.signalling(info).into_iter().filter(|e| Self::is_painted(e)) {
            self.painted_connect(o, e);
        }
        self.request_connects(o, info);
    }

    /// One object's signals. A copy's carry the copy's owner: its place moves when rows do.
    pub(super) fn object_connect(&self, o: &mut String, e: &Element) {
        if !Self::is_object(e) {
            return;
        }
        // it takes no room in what it is written in
        let _ = writeln!(o, "        cx.tree.n({}).no_layout = true;", self.item(e));
        for h in e.handlers.iter().filter(|h| h.kind == HandlerKind::Signal) {
            let Some((sig, types)) = self.object_signal(e, h) else { continue };
            let params: Vec<String> = types.iter().enumerate().map(|(i, t)| format!("a{i}: {t}")).collect();
            let carried: String = (0..types.len()).map(|i| format!("a{i}, ")).collect();
            let who = if e.owning_repeat.is_some() { "owner" } else { "0u32" };
            let _ = writeln!(
                o,
                "        {{\n            let dil_q = self.dil_signalled.clone();\n            let dil_wake = self.st.wake.clone();\n            let dil_who = {who};\n            {}{}.on_{sig}(Box::new(move |{}| {{\n                dil_q.borrow_mut().push(Box::new(({}usize, dil_who, ({carried}))));\n                dil_wake.mark();\n            }}));\n        }}",
                self.object_scope(e),
                Self::object_var(e),
                params.join(", "),
                h.index
            );
        }
    }

    /// A painted element's signals: its base's slot handed what to call.
    fn painted_connect(&self, o: &mut String, e: &Element) {
        let Some(k) = crate::sema::element_tables::native_kind(&e.kind) else { return };
        for h in e.handlers.iter().filter(|h| h.kind == HandlerKind::Signal) {
            let Some((sig, types)) = self.object_signal(e, h) else { continue };
            let tuple = self.args_type(types.iter().cloned());
            let _ = writeln!(
                o,
                "        {{\n            let dil_q = self.dil_signalled.clone();\n            let dil_wake = self.st.wake.clone();\n            cx.tree.painted::<{}Node<{}>>({}).0.base_mut().{sig}_signal.connect(std::rc::Rc::new(move |dil_t: {tuple}| {{\n                dil_q.borrow_mut().push(Box::new(({}usize, 0u32, dil_t)));\n                dil_wake.mark();\n            }}));\n        }}",
                k.decl.name,
                k.decl.cls,
                self.item(e),
                h.index
            );
        }
    }

    /// At the top of poll_scroll: the handlers of what was signalled, in order.
    pub(super) fn object_drain(&self, o: &mut String, info: &Info) {
        if !self.object_signals(info) {
            return;
        }
        // taken first: a handler may signal again, and runs with the component whole
        let _ = writeln!(o, "        let dil_all = std::mem::take(&mut *self.dil_signalled.borrow_mut());\n        for dil_s in dil_all {{\n            moved = true;");
        for e in self.signalling(info) {
            for h in e.handlers.iter().filter(|h| h.kind == HandlerKind::Signal) {
                let Some((_, types)) = self.object_signal(e, h) else { continue };
                let tuple: String = types.iter().map(|t| format!("{t}, ")).collect();
                let args: String = (0..types.len()).map(|i| format!(", dil_a.{i}.clone()")).collect();
                let call = match e.owning_repeat.map(|b| self.el(b)) {
                    // the copy that sent it, if it is still there
                    Some(b) => {
                        let places = format!("{}, k{}", self.outer_args(b), b.repeat_index);
                        let row = self.copy_path(b);
                        self.each_copy(e, "self.", &|_| format!("                if {row}owner == *dil_who {{\n                    self.h{}(cx, c, up{places}{args});\n                }}\n", h.index))
                    }
                    None => format!("                self.h{}(cx, c, up{args});\n", h.index),
                };
                let who = if e.owning_repeat.is_some() { "dil_who" } else { "_" };
                let _ = writeln!(o, "            if let Some((_, {who}, dil_a)) = dil_s.downcast_ref::<(usize, u32, ({tuple}))>().filter(|s| s.0 == {}) {{\n{call}            }}", h.index);
            }
        }
        let _ = writeln!(o, "        }}");
    }
}
