//! Enum properties worked out while running (dilc's generated `dil_enum_*_` mappers): the
//! value is the word, or the number for it, from sema's family tables. Also the enum
//! properties that are not families and are written literally: lineHeightMode, renderType,
//! textFormat.

use super::{Emitter, Ek};
use crate::ast::{Assignment, Element, Expr, TypeKind};
use crate::sema::{PropSpec, Sink};
use std::fmt::Write as _;

impl<'a> Emitter<'a> {
    /// The runtime's value for one of a family's words.
    pub(super) fn enum_runtime(sink: Sink, word: &str) -> Option<String> {
        Some(match sink {
            Sink::AlignEnum => Self::align_enum(word).to_string(),
            Sink::TWrapEnum | Sink::ElideEnum => Self::enum_word(sink, word),
            Sink::FillEnum => format!("FillMode::{word}"),
            Sink::CaseEnum => format!("rdil_ui::Capitalization::{word}"),
            Sink::TStyleEnum => format!("rdil_ui::TextStyle::{word}"),
            // an editor's (a TextField hands its `echoMode: "Password"` on as the word)
            Sink::EchoEnum => format!("EchoMode::{word}"),
            Sink::WrapEnum => format!("WrapMode::{word}"),
            // Accessible.role (dilc: dil::AccessibleRole::<word>)
            Sink::RoleEnum => format!("rdil_ui::a11y::Role::{word}"),
            _ => return None,
        })
    }

    /// The word a family's value `v` stands for: what reading such a property gives (dilc's
    /// `dil_enum_*_word_`).
    pub(super) fn enum_read(spec: &PropSpec, v: &str) -> Option<String> {
        let fam = crate::sema::enum_family(spec.sink)?;
        let words: String = fam.names.iter().filter_map(|w| Some(format!("{} => {}, ", Self::enum_runtime(spec.sink, w)?, super::rust_str(w)))).collect();
        // (a value of the runtime's that has no word of its own reads as the first)
        Some(format!("{{ #[allow(unreachable_patterns)] let dil_w = match {v} {{ {words}_ => {} }}; dil_w.to_string() }}", super::rust_str(fam.names.first()?)))
    }

    /// The runtime's type for a family's value (dilc's EnumFamily::type), for what keeps one:
    /// a state's change, an alias being written.
    pub(super) fn enum_type(sink: Sink) -> Option<&'static str> {
        Some(match sink {
            Sink::AlignEnum => "Align",
            Sink::TWrapEnum => "Wrap",
            Sink::ElideEnum => "Elide",
            Sink::FillEnum => "FillMode",
            Sink::CaseEnum => "rdil_ui::Capitalization",
            Sink::TStyleEnum => "rdil_ui::TextStyle",
            Sink::EchoEnum => "EchoMode",
            Sink::WrapEnum => "WrapMode",
            Sink::RoleEnum => "rdil_ui::a11y::Role",
            _ => return None,
        })
    }

    /// The family's first value: what storage for one starts as.
    pub(super) fn enum_first(sink: Sink) -> String {
        crate::sema::enum_family(sink).and_then(|fam| Self::enum_runtime(sink, fam.names.first()?)).unwrap_or_else(|| "Default::default()".to_string())
    }

    /// `v`, a word or a number, as the field of family `spec` holds it. A fraction is cut,
    /// and what stands for no word is the family's first, as an unknown name is.
    pub(super) fn enum_run(&self, spec: &PropSpec, v: &Expr, k: Ek) -> Option<String> {
        self.enum_run_of(spec, v.ty.kind, self.ex(v, k))
    }

    /// ...of a value already in hand, of type `kind`.
    pub(super) fn enum_run_of(&self, spec: &PropSpec, kind: TypeKind, value: String) -> Option<String> {
        let fam = crate::sema::enum_family(spec.sink)?;
        let first = Self::enum_runtime(spec.sink, fam.names.first()?)?;
        let numbers: String = fam.nums.iter().filter_map(|n| Some(format!("{} => {}, ", n.n, Self::enum_runtime(spec.sink, n.word)?))).collect();
        if matches!(kind, TypeKind::Int | TypeKind::Real) {
            return Some(format!("{{ let dil_n = ({value}) as i64; match dil_n {{ {numbers}_ => {first} }} }}"));
        }
        if kind != TypeKind::String {
            return None;
        }
        let words: String = fam.names.iter().filter_map(|w| Some(format!("{} => {}, ", super::rust_str(w), Self::enum_runtime(spec.sink, w)?))).collect();
        // a number written out as text (an int bound to it)
        Some(format!(
            "{{ let dil_w = {value}; if let Some(dil_n) = rdil_ui::generated::enum_number(&dil_w) {{ match dil_n {{ {numbers}_ => {first} }} }} else {{ match dil_w.as_str() {{ {words}_ => {first} }} }} }}"
        ))
    }

    /// linkAt(x, y) on a Text, in dp from its corner.
    pub(super) fn text_link_at(&self, e: &Expr, el: &Element) -> String {
        let at = |i: usize| e.a.get(i).map_or("0.0".to_string(), |a| self.ex(a, Ek::default()));
        format!("{{ let (dil_x, dil_y) = (({}) as f32, ({}) as f32); cx.tree.text_link_at({}, dil_x, dil_y).map(str::to_string).unwrap_or_default() }}", at(0), at(1), self.item(el))
    }

    /// A bound enum: (place, value).
    pub(super) fn enums_slot(&self, e: &Element, a: &Assignment, spec: &PropSpec, v: &Expr, k: Ek) -> Option<(String, String)> {
        let _ = a;
        let value = self.enum_run(spec, v, k)?;
        Some((self.place(e, spec.field), value))
    }

    /// A constant written as the element is made. True when it is dealt with here.
    pub(super) fn enums_ctor(&self, o: &mut String, e: &Element, a: &Assignment, spec: &PropSpec, v: &Expr) -> bool {
        match spec.sink {
            // sema already decided what this element is
            Sink::FormatEnum => true,
            Sink::LineModeEnum => {
                if !self.recomputed(a) {
                    let _ = writeln!(o, "        {} = {};", self.place(e, spec.field), if a.literal.is_empty() { v.text.as_str() } else { a.literal.as_str() });
                }
                true
            }
            Sink::RenderEnum if spec.field == "distance_field" => {
                if !self.recomputed(a) {
                    let sdf = a.literal == "DilRendering";
                    let _ = writeln!(o, "        {} = {sdf};", self.place(e, spec.field));
                    if sdf {
                        let _ = writeln!(o, "        rdil_ui::use_sdf_text();");
                    }
                } else {
                    let _ = writeln!(o, "        rdil_ui::use_sdf_text();");
                }
                true
            }
            // flush() writes a bound one; a constant word of the two the plain path has none for
            Sink::CaseEnum | Sink::TStyleEnum => {
                // (anything but a word written there is flush()'s)
                if !a.enum_expr && (!a.literal.is_empty() || v.kind == crate::ast::ExprKind::StringLit || !self.recomputed(a)) {
                    let word = if a.literal.is_empty() { v.text.as_str() } else { a.literal.as_str() };
                    let word = word.rsplit('.').next().unwrap_or(word);
                    if let Some(value) = Self::enum_runtime(spec.sink, word) {
                        let _ = writeln!(o, "        {} = {value};", self.place(e, spec.field));
                    }
                }
                true
            }
            // a bound word of the other families: flush() writes it
            _ if a.enum_expr && self.recomputed(a) && crate::sema::enum_family(spec.sink).is_some() => true,
            // a family's word worked out once, as the element is made
            _ if a.enum_expr && !self.recomputed(a) => match self.enum_run(spec, v, Ek::default()) {
                Some(value) => {
                    let _ = writeln!(o, "        {} = {value};", self.place(e, spec.field));
                    true
                }
                None => false,
            },
            _ => false,
        }
    }
}
