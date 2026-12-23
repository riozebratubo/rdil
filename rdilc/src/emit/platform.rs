//! The platform's calls and the lifecycle handlers (dil_emit.cpp's Platform, Clipboard and
//! application cases), against rdil_ui::screen. The reads (`Screen.*` and the rest) are
//! mod.rs's `platform_rs`.

use super::Emitter;
use crate::ast::{Builtin as B, CompId, ElemId, Element, Expr, Handler, HandlerKind};
use std::fmt::Write as _;

const S: &str = "rdil_ui::screen";

impl Emitter<'_> {
    /// A Platform, Clipboard, StandardPaths or openUrlExternally call. Each argument is
    /// worked out before the context is handed over.
    pub(super) fn platform_call(&self, e: &Expr) -> Option<String> {
        let k = super::Ek::default();
        let value = |i: usize| e.a.get(i).map_or("Default::default()".to_string(), |a| self.ex(a, k));
        let string = |i: usize| e.a.get(i).map_or("String::new()".to_string(), |a| self.as_string(a, k));
        // `{ let dil_a0 = ..; call }`
        let with = |args: Vec<String>, call: &str| {
            let lets: String = args.iter().enumerate().map(|(i, a)| format!("let dil_a{i} = {a}; ")).collect();
            format!("{{ {lets}{S}::{call} }}")
        };
        Some(match e.builtin {
            // a ComboBox's textRole/valueRole: the rows' one field, as text (dilc's
            // project_text); a list of strings is itself
            B::Project => {
                let Some(fr) = e.field else { return Some(self.ex(&e.a[0], k)) };
                let sd = crate::sema::declare::struct_decl(self.f, fr.st);
                let field = self.field_name(&sd.fields[fr.index as usize].cxx);
                let text = format!("{{ let mut dil_s = String::new(); rdil_ui::generated::append(&mut dil_s, &dil_r.{field}); dil_s }}");
                if e.a[0].ty.kind == crate::ast::TypeKind::Model {
                    format!("{{ let dil_m = {}; (0..cx.model_count(dil_m)).map(|dil_i| match cx.model_row_ref(dil_m, dil_i) {{ Some(dil_r) => {text}, None => String::new() }}).collect::<Vec<String>>() }}", self.ex(&e.a[0], k))
                } else {
                    format!("({}).iter().map(|dil_r| {text}).collect::<Vec<String>>()", self.ex(&e.a[0], k))
                }
            }
            B::OpenUrlExternally => with(vec![string(0)], "url::open_external(cx, &dil_a0)"),
            B::ClipboardSetText => with(vec![string(0)], "clipboard::set_text(cx, &dil_a0)"),
            B::ClipboardSetFiles => with(vec![value(0)], "clipboard::set_files(cx, &dil_a0)"),
            B::ClipboardSetHtml => with(vec![string(0), string(1)], "clipboard::set_html(cx, &dil_a0, &dil_a1)"),
            B::ClipboardSetData => with(vec![string(0), string(1)], "clipboard::set_data(cx, &dil_a0, dil_a1.as_bytes())"),
            B::ClipboardHasFormat => with(vec![string(0)], "clipboard::has_format(cx, &dil_a0)"),
            // bytes that are no text are replaced (D32)
            B::ClipboardData => format!("String::from_utf8_lossy(&{}).into_owned()", with(vec![string(0)], "clipboard::data(cx, &dil_a0)")),
            B::ClipboardSetImage => with(vec![string(0)], "clipboard::set_image(cx, &dil_a0)"),
            B::ClipboardSaveImage => with(vec![string(0)], "clipboard::save_image(cx, &dil_a0)"),
            B::PlatformSetFullScreen => with(vec![value(0)], "platform::set_full_screen(cx, dil_a0)"),
            B::PlatformSetKeepAwake => with(vec![value(0)], "platform::set_keep_awake(cx, dil_a0)"),
            B::PlatformSetEdgeToEdge => with(vec![value(0)], "platform::set_edge_to_edge(cx, dil_a0)"),
            B::PlatformSetHideNavigationBar => with(vec![value(0)], "platform::set_hide_navigation(cx, dil_a0)"),
            B::PlatformSetTopGapColor => with(vec![value(0)], "platform::set_top_gap_color(cx, dil_a0.u32())"),
            B::PlatformVibrate => with(vec![value(0)], "platform::vibrate(cx, (dil_a0) as i32)"),
            B::PlatformHasPermission => with(vec![string(0)], "platform::has_permission(cx, &dil_a0)"),
            B::PlatformRequestPermission => {
                let names: Vec<String> = (0..e.a.len()).map(string).collect();
                with(vec![format!("[{}]", names.join(", "))], "platform::request_permissions(cx, &dil_a0)")
            }
            B::StandardLocations => with(vec![value(0)], "platform::standard_locations(cx, (dil_a0) as i32)"),
            _ => return None,
        })
    }

    pub(super) fn is_lifecycle(h: &Handler) -> bool {
        matches!(h.kind, HandlerKind::Activated | HandlerKind::Suspended | HandlerKind::BackPressed | HandlerKind::AppClosing)
    }

    fn lifecycle(handlers: &[(&Element, &Handler)], kind: HandlerKind) -> Option<i32> {
        handlers.iter().find(|(e, h)| h.kind == kind && e.owning_repeat.is_none()).map(|(_, h)| h.index)
    }

    /// The counts of becoming active and of going from sight, as last seen.
    pub(super) fn app_fields(handlers: &[(&Element, &Handler)], init: bool) -> String {
        let mut o = String::new();
        for (kind, name) in [(HandlerKind::Activated, "seen_app_on"), (HandlerKind::Suspended, "seen_app_off")] {
            if Self::lifecycle(handlers, kind).is_some() {
                let _ = if init { writeln!(o, "            {name}: 0,") } else { writeln!(o, "    {name}: u32,") };
            }
        }
        o
    }

    /// In the constructor: a screen made while the app is in the background must not read
    /// that as having just been suspended; and onBackPressed is registered.
    pub(super) fn app_start(&self, handlers: &[(&Element, &Handler)], root: &str) -> String {
        let mut o = String::new();
        if Self::lifecycle(handlers, HandlerKind::Activated).is_some() {
            let _ = writeln!(o, "        self.seen_app_on = {S}::app::activations(cx);");
        }
        if Self::lifecycle(handlers, HandlerKind::Suspended).is_some() {
            let _ = writeln!(o, "        self.seen_app_off = {S}::app::suspensions(cx);");
        }
        if let Some(i) = Self::lifecycle(handlers, HandlerKind::BackPressed) {
            let _ = writeln!(o, "        cx.tree.set_screen_back({root}, Fire {{ owner: self.owner, index: {i} }});");
        }
        // The app window's onClosing: the host asks it when the user closes the window.
        // With no onBackPressed written beside it, it is the screen's word on Back as well.
        if let Some(i) = Self::lifecycle(handlers, HandlerKind::AppClosing) {
            let _ = writeln!(o, "        cx.tree.set_close_query({root}, Fire {{ owner: self.owner, index: {i} }});");
            if Self::lifecycle(handlers, HandlerKind::BackPressed).is_none() {
                let _ = writeln!(o, "        cx.tree.set_screen_back({root}, Fire {{ owner: self.owner, index: {i} }});");
            }
        }
        o
    }

    /// At the top of the frame, before the recompute. Counted rather than sampled: nothing
    /// is drawn in the background, so a suspension and the activation that ended it can
    /// both fall between two frames, and run in that order.
    pub(super) fn app_step(handlers: &[(&Element, &Handler)]) -> String {
        let mut o = String::new();
        for (kind, name, count) in [(HandlerKind::Suspended, "seen_app_off", "suspensions"), (HandlerKind::Activated, "seen_app_on", "activations")] {
            if let Some(i) = Self::lifecycle(handlers, kind) {
                let _ = writeln!(o, "        if self.{name} != {S}::app::{count}(cx) {{\n            self.{name} = {S}::app::{count}(cx);\n            self.h{i}(cx, c, up);\n        }}");
            }
        }
        o
    }

    /// Whether a component, or one it holds, hears the application come and go: its holder
    /// then asks it each frame.
    pub(super) fn hears_app(&self, c: CompId) -> bool {
        fn walk(em: &Emitter<'_>, e: ElemId, depth: u32) -> bool {
            let el = em.el(e);
            el.handlers.iter().any(|h| matches!(h.kind, HandlerKind::Activated | HandlerKind::Suspended))
                || el.children.iter().any(|&k| walk(em, k, depth))
                || (depth < 16 && el.instance_of.and_then(|ci| em.f.components[ci.idx()].root).is_some_and(|r| walk(em, r, depth + 1)))
        }
        self.f.components[c.idx()].root.is_some_and(|r| walk(self, r, 0))
    }

    /// onBackPressed's arm of dispatch(): whether it took the key goes back to the routing.
    pub(super) fn back_arm(handlers: &[(&Element, &Handler)]) -> String {
        // onClosing on the app's window answers the same way: whether it refuses.
        [HandlerKind::BackPressed, HandlerKind::AppClosing]
            .into_iter()
            .filter_map(|kind| Self::lifecycle(handlers, kind))
            .map(|i| format!("                {i} => {{ let dil_took = self.h{i}(cx, c, up); *args = Args::Accept(dil_took); }}\n"))
            .collect()
    }
}
