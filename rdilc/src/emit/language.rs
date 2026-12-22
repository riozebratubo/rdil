//! dTr and dTranslate against rdil's catalogs, and the slot what they say hangs on
//! (dil_emit.cpp's seen_language_).

use super::Emitter;
use crate::ast::{Builtin as B, Expr};
use crate::sema::info::Info;
use std::fmt::Write as _;

impl Emitter<'_> {
    /// Both builtins are the one lookup, whichever argument positions they were written
    /// with; a count below 0 is none given.
    pub(super) fn tr_call(&self, e: &Expr) -> Option<String> {
        if !matches!(e.builtin, B::DTr | B::DTranslate) {
            return None;
        }
        let k = super::Ek::default();
        let translate = e.builtin == B::DTranslate;
        let first = if translate { 2 } else { 1 }; // where what follows the source is
        let string = |i: usize| e.a.get(i).map_or("String::new()".to_string(), |a| self.as_string(a, k));
        let context = if translate { string(0) } else { "String::new()".to_string() };
        let disambiguation = if e.a.len() > first { string(first) } else { "String::new()".to_string() };
        let count = e.a.get(first + 1).map_or("-1".to_string(), |a| format!("(({}) as i64)", self.ex(a, k)));
        // (a literal as the text it is, not as a String made to be lent)
        let lent = |s: String| match s.strip_prefix("String::from(").and_then(|s| s.strip_suffix(')')).filter(|s| super::shared_lookups::is_literal(s)) {
            Some(text) => text.to_string(),
            None if s == "String::new()" => "\"\"".to_string(),
            None => format!("&{s}"),
        };
        Some(format!("i18n::tr({}, {}, {}, {count})", lent(context), lent(disambiguation), lent(string(first - 1))))
    }

    pub(super) fn reads_language(info: &Info) -> bool {
        info.slots.iter().any(|s| s.is_language)
    }

    pub(super) fn language_field(info: &Info, init: bool) -> &'static str {
        match (Self::reads_language(info), init) {
            (false, _) => "",
            (true, false) => "    /// i18n::version(), as last seen\n    seen_language: u32,\n",
            (true, true) => "            seen_language: 0,\n",
        }
    }

    /// In bind_sync: the language moved, so what was said in it is said again.
    pub(super) fn language_sync(&self, info: &Info, g: &str) -> String {
        let mut o = String::new();
        for s in info.slots.iter().filter(|s| s.is_language) {
            let _ = writeln!(o, "        if self.seen_language != i18n::version() {{\n            self.seen_language = i18n::version();\n            self.dirty.or_sparse({g}::MASKS[{g}::{}]);\n        }}", self.slot_id(s, info));
        }
        o
    }
}
