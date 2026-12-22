//! A TreeView's rows (dil_emit.cpp's `dil::TreeRows` members, the TreeView's hooks and
//! its methods), over rdil-ui's treeproxy.rs. A TreeView is a table whose model is the
//! TreeRows sema put beside the root; they are brought up to date with the other proxies
//! (sortfilter.rs, D37).

use super::{Ek, Emitter};
use crate::ast::{Element, Expr, Type, TypeKind};
use crate::sema::info::{Info, Slot};
use std::fmt::Write as _;

impl<'a> Emitter<'a> {
    pub(super) fn tree_rows_of(&self, info: &Info) -> Vec<&'a Element> {
        let f = self.f;
        info.elements.iter().map(|&e| f.elem(e)).filter(|e| e.kind == "TreeRows" && e.sf_row.kind != TypeKind::Unknown).collect()
    }

    /// The TreeView these are the rows of.
    fn tree_view_of(&self, info: &Info, rows: &Element) -> Option<&'a Element> {
        let f = self.f;
        info.elements.iter().map(|&e| f.elem(e)).find(|v| v.tree_rows.map(|t| f.elem(t).index) == Some(rows.index))
    }

    /// The list property a TreeRows is over, as a field's name.
    fn tree_list(&self, e: &Element) -> Option<String> {
        e.sf_list.map(|p| self.prop_field(&crate::sema::members::prop_decl(self.f, p).name))
    }

    pub(super) fn tree_fields(&self, info: &Info, init: bool) -> String {
        let mut o = String::new();
        for e in self.tree_rows_of(info) {
            if e.owning_repeat.is_some() {
                self.todo("a TreeView in a repeated block");
            }
            let (v, n) = (self.var(e), e.index);
            if init {
                let _ = writeln!(o, "            {v},\n            tr{n}_rev: 0,\n            tr{n}_root: Vec::new(),");
            } else {
                let _ = writeln!(o, "    /// the rows a TreeView shows, and what was last seen of them\n    {v}: ModelId<{}>,\n    tr{n}_rev: u32,\n    tr{n}_root: Vec<i32>,", self.rust_type(&e.sf_row));
            }
        }
        o
    }

    pub(super) fn tree_make(&self, info: &Info) -> String {
        let mut o = String::new();
        for e in self.tree_rows_of(info) {
            let (v, row) = (self.var(e), self.rust_type(&e.sf_row));
            let _ = writeln!(o, "        let {v} = treeproxy::add::<{row}>(cx);");
            // expandKey: the field that names a node
            let Some(view) = self.tree_view_of(info, e) else { continue };
            let Some(key) = view.props.iter().find(|a| a.name == "expandKey" && !a.literal.is_empty()) else { continue };
            let field = e.sf_row.st.map(|id| crate::sema::declare::struct_decl(self.f, id)).and_then(|st| st.fields.iter().find(|f| f.name == key.literal));
            if let Some(fd) = field {
                let value = format!("dil_t.node(dil_p).{}", self.field_name(&fd.cxx));
                let text = match fd.ty.kind {
                    TypeKind::String => format!("{value}.clone()"),
                    TypeKind::Enum => format!("{value}.name().to_string()"),
                    _ => format!("{value}.to_string()"),
                };
                let _ = writeln!(o, "        treeproxy::set_key(cx, {v}, |dil_t: &dyn TreeModel<{row}>, dil_p: &[i32]| {text});");
            }
        }
        o
    }

    pub(super) fn tree_stmt(&self, e: &Element, s: &Slot) -> Option<String> {
        if s.sf_what != b'm' {
            return None;
        }
        let (v, n) = (self.var(e), e.index);
        // a list is taken again whenever it changes, as DIL's ListTree reads it anew
        if let Some(f) = self.tree_list(e) {
            let children = usize::try_from(e.tree_children_field).ok().and_then(|i| e.sf_row.st.map(|id| self.field_name(&crate::sema::declare::struct_decl(self.f, id).fields[i].cxx)));
            let Some(children) = children else { return Some(self.todo("a tree over this list")) };
            return Some(format!("{{ treeproxy::set_list(cx, self.{v}, &self.{f}, |r| &r.{children}[..]); self.tr{n}_run(cx); }}"));
        }
        let model = e.props.iter().find(|a| a.name == "model").and_then(|a| a.value.as_deref())?;
        Some(format!("{{ let dil_m = {}; treeproxy::set_source(cx, self.{v}, dil_m); self.tr{n}_run(cx); }}", self.ex(model, Ek::default())))
    }

    /// `tr<N>_run`: brings one up to date and tells what reads it.
    pub(super) fn tree_methods(&self, o: &mut String, info: &Info, g: &str) {
        for e in self.tree_rows_of(info) {
            let (v, n) = (self.var(e), e.index);
            // a rootPath written on the view since the last look
            let rooted = self.tree_view_of(info, e).filter(|view| view.owning_repeat.is_none()).map_or_else(String::new, |view| format!("        let dil_root = cx.tree.table_view({}).map(|t| t.root_path().to_vec()).unwrap_or_default();\n        if dil_root != self.tr{n}_root {{\n            treeproxy::set_root(cx, dil_id, &dil_root);\n            self.tr{n}_root = dil_root;\n        }}\n", self.item(view)));
            let dirty = usize::try_from(e.list_rev_slot).ok().and_then(|i| info.slots.get(i)).map_or_else(String::new, |sl| format!("            self.dirty.or_sparse({g}::MASKS[{g}::{}]);\n", self.slot_id(sl, info)));
            let _ = writeln!(o, "\n    fn tr{n}_run(&mut self, cx: &mut Cx) {{\n        let dil_id = self.{v};\n        treeproxy::update(cx, dil_id);\n{rooted}        let dil_rev = cx.model_revision(Some(dil_id));\n        if dil_rev != self.tr{n}_rev {{\n            self.tr{n}_rev = dil_rev;\n{dirty}        }}\n    }}");
        }
    }

    /// `depth`, `expanded` and `hasChildren` in a TreeView's delegate.
    pub(super) fn tree_cell(&self, b: &Element, what: u8) -> String {
        let rows = b.parent.and_then(|p| self.el(p).tree_rows).map(|t| self.el(t));
        let Some(rows) = rows else { return if what == b'D' { "0" } else { "false" }.to_string() };
        let ask = match what {
            b'D' => "depth",
            b'E' => "is_expanded",
            _ => "has_children",
        };
        format!("treeproxy::{ask}(cx, self.{}, {}i)", self.var(rows), self.copy_path(b))
    }

    /// The table's handler of `expanded` or `collapsed`.
    fn tree_handler(view: &Element, which: &str) -> Option<i32> {
        view.handlers.iter().find(|h| h.rt_field == which).map(|h| h.index)
    }

    /// One change of what is open: made, told to the table's handler, and read.
    /// `row` and `levels` or `recursively` are in `dil_a0` and `dil_a1`.
    fn tree_change(&self, view: &Element, rows: &Element, open: bool, up: &str, second: &str) -> String {
        let (v, n) = (self.var(rows), rows.index);
        let (call, handler) = if open { ("expand_row", "on_expanded") } else { ("collapse_row", "on_collapsed") };
        // (a TreeView in a block says neither, as dilc's does: its rows are shared)
        let tell = Self::tree_handler(view, handler).filter(|_| view.owning_repeat.is_none()).map_or_else(String::new, |h| format!("self.h{h}(cx, c, {up}, dil_a0, {second});"));
        format!("if treeproxy::{call}(cx, self.{v}, dil_a0, {second}) {{ self.tr{n}_run(cx); {tell} }}")
    }

    /// A TreeView's own methods; None for those it shares with a TableView.
    pub(super) fn tree_method(&self, e: &Expr, view: &Element) -> Option<String> {
        if !matches!(e.text.as_str(), "expand" | "collapse" | "toggleExpanded" | "isExpanded" | "depth" | "hasChildren" | "expandRecursively" | "collapseRecursively" | "expandToPath") {
            return None;
        }
        // one with no model has no rows to ask
        let Some(rows) = view.tree_rows.map(|t| self.el(t)) else {
            return Some(match e.text.as_str() {
                "isExpanded" | "hasChildren" => "false".to_string(),
                "depth" => "0".to_string(),
                _ => "()".to_string(),
            });
        };
        let v = self.var(rows);
        let int = Type { kind: TypeKind::Int, ..Type::default() };
        let k = Ek::default();
        if e.text == "expandToPath" {
            // each node above it, outermost first, once it shows, opened -- and said, as
            // DIL's expand_to opens each with expand_row
            let path = e.a.first().map(|a| self.ex(a, k))?;
            let up = if self.cur_up.get() { "up" } else { "&mut NoUp" };
            let open = self.tree_change(view, rows, true, up, "1");
            return Some(format!(
                "{{ let dil_p: Vec<i32> = {path}; for dil_k in 1..dil_p.len() {{ let dil_a0 = treeproxy::row_of(cx, self.{v}, &dil_p[..dil_k]); if dil_a0 < 0 {{ break; }} if !treeproxy::is_expanded(cx, self.{v}, dil_a0) {{ {open} }} }} }}"
            ));
        }
        let lets: String = e.a.iter().enumerate().map(|(i, a)| format!("let dil_a{i} = {}; ", self.as_type(a, &int, k))).collect();
        let up = if self.cur_up.get() { "up" } else { "&mut NoUp" };
        let body = match e.text.as_str() {
            "isExpanded" => format!("treeproxy::is_expanded(cx, self.{v}, dil_a0)"),
            "depth" => format!("treeproxy::depth(cx, self.{v}, dil_a0)"),
            "hasChildren" => format!("treeproxy::has_children(cx, self.{v}, dil_a0)"),
            "expand" => self.tree_change(view, rows, true, up, "1"),
            "collapse" => self.tree_change(view, rows, false, up, "false"),
            "toggleExpanded" => format!("if treeproxy::is_expanded(cx, self.{v}, dil_a0) {{ {} }} else {{ {} }}", self.tree_change(view, rows, false, up, "false"), self.tree_change(view, rows, true, up, "1")),
            "expandRecursively" => self.tree_change(view, rows, true, up, "dil_a1"),
            _ => self.tree_change(view, rows, false, up, "true"),
        };
        Some(format!("{{ {lets}{body} }}"))
    }

    /// What a TreeView asks its screen of the tree: the arms of block `b`'s view<N>.
    pub(super) fn tree_calls(&self, b: &Element) -> String {
        let Some(view) = b.parent.map(|p| self.el(p)) else { return String::new() };
        let Some(rows) = view.tree_rows.map(|t| self.el(t)) else { return String::new() };
        let (v, n) = (self.var(rows), rows.index);
        let open = self.tree_change(view, rows, true, "up", "1");
        let close = self.tree_change(view, rows, false, "up", "false");
        format!(
            "        match call {{\n            TableCall::Depth {{ row, out }} => {{\n                *out = treeproxy::depth(cx, self.{v}, *row);\n                return;\n            }}\n            TableCall::HasChildren {{ row, out }} => {{\n                *out = treeproxy::has_children(cx, self.{v}, *row);\n                return;\n            }}\n            TableCall::Expanded {{ row, out }} => {{\n                *out = treeproxy::is_expanded(cx, self.{v}, *row);\n                return;\n            }}\n            TableCall::Open {{ row }} => {{\n                let dil_a0 = *row;\n                {open}\n                return;\n            }}\n            TableCall::Close {{ row }} => {{\n                let dil_a0 = *row;\n                {close}\n                return;\n            }}\n            TableCall::SetRoot {{ path }} => {{\n                treeproxy::set_root(cx, self.{v}, path);\n                self.tr{n}_run(cx);\n                return;\n            }}\n            _ => {{}}\n        }}\n"
        )
    }
}
