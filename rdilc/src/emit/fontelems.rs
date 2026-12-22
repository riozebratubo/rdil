//! FontLoader, FontMetrics and TextMetrics, for rdil-ui's fontelems.rs.

use super::Emitter;
use crate::ast::{Assignment, Element, Expr};
use crate::sema::{PropSpec, Sink};
use std::fmt::Write as _;

impl<'a> Emitter<'a> {
    fn font_kind(e: &Element) -> Option<&'static str> {
        if e.instance_of.is_some() {
            return None;
        }
        Some(match e.kind.as_str() {
            "FontLoader" => "font_loader",
            "FontMetrics" => "font_metrics",
            "TextMetrics" => "text_metrics",
            _ => return None,
        })
    }

    pub(super) fn fonts_create(&self, e: &Element) -> Option<String> {
        Some(format!("cx.tree.new_{}()", Self::font_kind(e)?))
    }

    /// In an app's own files the metrics follow the app font, as a Text does.
    pub(super) fn fonts_wiring(&self, o: &mut String, e: &Element) {
        if self.opt.app_file
            && let Some(kind @ ("font_metrics" | "text_metrics")) = Self::font_kind(e)
        {
            let _ = writeln!(o, "        cx.tree.{kind}({}).font.app_font = true;", self.item(e));
        }
    }

    pub(super) fn fonts_place(&self, e: &Element, field: &str) -> Option<String> {
        let kind = Self::font_kind(e)?;
        if super::NODE_FIELDS.contains(&field) || field.contains("->") {
            return None;
        }
        let it = self.item(e);
        // the metrics' font fields are held together
        let font = kind != "font_loader" && matches!(field, "font_family" | "font_weight" | "font_italic" | "font_bold" | "pixel_size");
        Some(format!("cx.tree.{kind}({it}).{}{field}", if font { "font." } else { "" }))
    }

    /// `FontLoader.source`, which is a call. True when it is dealt with here.
    pub(super) fn fonts_ctor(&self, o: &mut String, e: &Element, a: &Assignment, spec: &PropSpec, v: &Expr) -> bool {
        if Self::font_kind(e) == Some("text_metrics") && spec.sink == Sink::CaseEnum {
            // flush() writes a bound one
            if a.slot >= 0 && a.enum_expr {
                self.todo("a capitalization worked out while running");
            }
            let word = if a.literal.is_empty() { v.text.as_str() } else { a.literal.as_str() };
            let _ = writeln!(o, "        {} = rdil_ui::Capitalization::{word};", self.place(e, spec.field));
            return true;
        }
        if e.kind == "Host" && e.instance_of.is_none() && spec.sink == Sink::Accessor {
            // a source that may be an address (bound, or written as one) may be fetched: what
            // links rdil-dyn's net half, as dilc's allow_network() does
            // (dilc's app_font_default: a literal path that is no address links no network,
            // and is written here even when a handler's write gave it a slot)
            let lit = v.kind == crate::ast::ExprKind::StringLit;
            if !lit || v.text.starts_with("http") {
                let _ = writeln!(o, "        rdil_dyn::allow_network(cx, {});", self.item(e));
            }
            if !self.recomputed(a) || lit {
                let _ = writeln!(o, "        {{ let dil_v = {}; cx.tree.set_host_source({}, &dil_v); }}", self.ex(v, super::Ek::default()), self.item(e));
            }
            return true;
        }
        if Self::font_kind(e) != Some("font_loader") || spec.sink != Sink::Accessor {
            return false;
        }
        if !self.recomputed(a) {
            let _ = writeln!(o, "        {{ let dil_v = {}; cx.tree.set_font_source({}, &dil_v); }}", self.ex(v, super::Ek::default()), self.item(e));
        }
        true
    }

    pub(super) fn fonts_set(&self, e: &Element, spec: &PropSpec, v: &Expr, k: super::Ek) -> Option<(String, String, String)> {
        // (what reads it back, what writes it, the value: SlotStmt::Call)
        if e.kind == "Host" && e.instance_of.is_none() && spec.sink == Sink::Accessor {
            return Some((format!("cx.tree.host({}).source().to_string()", self.item(e)), format!("cx.tree.set_host_source({}, &dil_v)", self.item(e)), self.ex(v, k)));
        }
        (Self::font_kind(e) == Some("font_loader") && spec.sink == Sink::Accessor).then(|| (format!("cx.tree.font_loader({}).source()", self.item(e)), format!("cx.tree.set_font_source({}, &dil_v)", self.item(e)), self.ex(v, k)))
    }

    /// What they say of what they measured. A string is lent.
    pub(super) fn fonts_read(&self, e: &Element, field: &str) -> Option<String> {
        // a Host's, read back (dynamic.rs)
        if e.kind == "Host" && e.instance_of.is_none() && matches!(field, "source()" | "status()" | "error_string()") {
            let it = self.item(e);
            return Some(if field == "status()" { format!("cx.tree.host({it}).status()") } else { format!("cx.tree.host({it}).{field}.to_string()") });
        }
        Self::font_kind(e)?;
        let place = self.fonts_place(e, field)?;
        Some(if field == "name()" || field == "source()" { format!("{place}.to_string()") } else { place })
    }
}
