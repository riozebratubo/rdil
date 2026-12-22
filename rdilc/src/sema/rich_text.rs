//! A Text's markup written as a literal, parsed at build time (dil_sema.cpp 11714..11734,
//! inside component()): looks_like_markup(), rich_literal(). The parser is the runtime's own
//! (rdil_text::rich), so the build and the app read the same markup the same way.

use super::run::Sema;
use crate::ast::*;
use rdil_text::rich;

impl Sema<'_> {
    /// Whether an AutoText literal has anything in it that would be parsed as markup.
    pub fn looks_like_markup(&self, text: &str) -> bool {
        rich::looks_like_markup(text)
    }

    /// The literal's plain text, runs and links onto the element. Markdown is the same subset
    /// once converted, here as a built one is while it runs.
    pub fn rich_literal(&mut self, f: &mut File, e: ElemId, text: &str, markdown: bool) {
        let parsed = if markdown { rich::parse(&rich::markdown_to_markup(text), true) } else { rich::parse(text, true) };
        let x = f.elem_mut(e);
        x.rich_plain = parsed.plain;
        x.rich_runs = parsed.runs;
        x.rich_links = parsed.links;
    }
}
