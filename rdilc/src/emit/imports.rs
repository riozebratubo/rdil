//! What a file imports (D49): one generated module per .dil, the imported names brought in
//! from the sibling modules, where dilc includes their headers.

use super::Emitter;
use std::fmt::Write as _;

impl Emitter<'_> {
    /// The sibling modules of what is imported.
    pub(super) fn import_modules(&self) -> impl Iterator<Item = String> {
        self.f.headers.iter().map(|h| {
            let stem = h.strip_suffix(".h").unwrap_or(h);
            let stem = stem.strip_suffix(".dil").unwrap_or(stem);
            let stem = stem.rsplit(['/', '\\']).next().unwrap_or(stem);
            stem.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect()
        })
    }

    pub(super) fn import_uses(&self, o: &mut String) {
        for module in self.import_modules() {
            // (what this file declares itself comes before what a glob brings)
            let _ = writeln!(o, "#[allow(unused_imports)]\nuse super::{module}::*;");
        }
    }

    /// A component of this file by its place in the list.
    pub(super) fn comp_id(&self, at: usize) -> Option<crate::ast::CompId> {
        self.infos.iter().filter_map(|i| i.comp).find(|c| c.idx() == at)
    }
}
