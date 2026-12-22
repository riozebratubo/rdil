//! SortFilterModel (dil_emit.cpp's `dil::SortFilter` members, its compare functions and
//! the sort/filter slots), on D37's terms: the component brings its proxy up to date -- at
//! the top of the frame, after each statement that may change a model, and when its source,
//! order or filter is worked out.
//!
//! The filter is a function of the component that needs the context, so it is run over the
//! source's rows before the proxy is handed the context (it only reads).

use super::Emitter;
use crate::ast::{Element, TypeKind};
use crate::sema::info::{Info, Slot};
use std::fmt::Write as _;

impl<'a> Emitter<'a> {
    pub(super) fn sort_filters(&self, info: &Info) -> Vec<&'a Element> {
        let f = self.f;
        info.elements.iter().map(|&e| f.elem(e)).filter(|e| e.kind == "SortFilterModel" && e.sf_row.kind != TypeKind::Unknown).collect()
    }

    fn sf_row_type(&self, e: &Element) -> String {
        self.rust_type(&e.sf_row)
    }

    pub(super) fn sf_fields(&self, info: &Info, init: bool) -> String {
        let mut o = String::new();
        for e in self.sort_filters(info) {
            if e.owning_repeat.is_some() {
                self.todo("a SortFilterModel in a repeated block");
            }
            let (v, n, row) = (self.var(e), e.index, self.sf_row_type(e));
            if init {
                let _ = writeln!(o, "            {v},\n            sf{n}_src: None,\n            sf{n}_end: 0,\n            sf{n}_key: -1,\n            sf{n}_up: true,\n            sf{n}_aware: false,\n            sf{n}_rev: 0,");
            } else {
                let _ = writeln!(o, "    /// SortFilterModel {}, and its source, order and what was last seen of them\n    {v}: ModelId<{row}>,\n    sf{n}_src: Option<ModelId<{row}>>,\n    sf{n}_end: u64,\n    sf{n}_key: i32,\n    sf{n}_up: bool,\n    sf{n}_aware: bool,\n    sf{n}_rev: u32,", e.id);
            }
        }
        if !self.sort_filters(info).is_empty() || !self.delegate_models(info).is_empty() || !self.tree_rows_of(info).is_empty() {
            let _ = if init { writeln!(o, "            sf_busy: false,") } else { writeln!(o, "    sf_busy: bool,") };
        }
        o
    }

    /// In the constructor, before the struct is made.
    pub(super) fn sf_make(&self, info: &Info) -> String {
        self.sort_filters(info).iter().map(|e| format!("        let {} = sortfilter::add::<{}>(cx);\n", self.var(e), self.sf_row_type(e))).collect()
    }

    /// The call that follows what may have changed a model; empty with no proxy here.
    pub(super) fn sf_after(&self, info: &Info, ind: &str) -> String {
        if self.sort_filters(info).is_empty() && self.delegate_models(info).is_empty() && self.tree_rows_of(info).is_empty() { String::new() } else { format!("{ind}self.sf_all(cx, c);\n") }
    }

    /// The slot's name: `S_sfm_<var>_` and its kin.
    pub(super) fn sf_slot_id(&self, s: &Slot) -> String {
        let v = s.elem.map_or(String::new(), |e| self.var(self.el(e)));
        format!("S_sf{}_{v}_", s.sf_what as char)
    }

    /// What recomputing a proxy's source, order or filter slot runs.
    pub(super) fn sf_stmt(&self, s: &Slot) -> Option<String> {
        let e = self.el(s.elem?);
        // what a table's width and height providers read changed: asked again
        if s.sf_what == b'p' && super::table_views::is_table(&e.kind) {
            return Some(format!("cx.tree.table_force_layout({});", self.item(e)));
        }
        if e.kind == "TreeRows" && e.sf_row.kind != TypeKind::Unknown {
            return self.tree_stmt(e, s);
        }
        if e.kind == "DelegateModel" && e.sf_row.kind != TypeKind::Unknown {
            return self.dm_stmt(e, s);
        }
        if e.kind != "SortFilterModel" || e.sf_row.kind == TypeKind::Unknown {
            if e.kind != "SortFilterModel" {
                self.todo("a sort/filter slot of this kind (TreeRows, DelegateModel, a table)");
            }
            return None;
        }
        let k = super::Ek::default();
        let n = e.index;
        let value = |name: &str| e.props.iter().find(|a| a.name == name).and_then(|a| a.value.as_deref());
        match s.sf_what {
            b'm' if e.sf_list.is_some() => Some(format!("self.sf{n}_run(cx, c, 0);")),
            b'm' => value("model").map(|m| format!("{{ let dil_m = {}; self.sf{n}_src = dil_m; self.sf{n}_run(cx, c, 1); }}", self.ex(m, k))),
            b's' => {
                let key = match value("sortBy") {
                    Some(by) if e.sf_key == -2 => {
                        let st = e.sf_row.st.map(|id| crate::sema::declare::struct_decl(self.f, id));
                        let arms: String = st.iter().flat_map(|st| st.fields.iter().enumerate()).map(|(i, f)| format!("{} => {i}, ", super::rust_str(&f.name))).collect();
                        format!("{{ let dil_by = {}; match &dil_by[..] {{ {arms}_ => -1 }} }}", self.as_string(by, k))
                    }
                    _ => e.sf_key.to_string(),
                };
                let up = value("ascending").map_or("true".to_string(), |a| self.ex(a, k));
                let aware = value("sortLocaleAware").map_or("false".to_string(), |a| self.ex(a, k));
                Some(format!("{{ let (dil_k, dil_up, dil_aw) = ({key}, {up}, {aware}); self.sf{n}_key = dil_k; self.sf{n}_up = dil_up; self.sf{n}_aware = dil_aw; self.sf{n}_run(cx, c, 2); }}"))
            }
            _ => e.sf_filter.map(|_| format!("self.sf{n}_run(cx, c, 3);")),
        }
    }

    /// `mapToSource(i)` and `mapFromSource(i)`.
    pub(super) fn sf_map(&self, e: &crate::ast::Expr, on: &Element) -> String {
        let i = e.a.first().map_or("0".to_string(), |a| self.ex(a, super::Ek::default()));
        let which = if e.text == "mapToSource" { "map_to_source" } else { "map_from_source" };
        format!("{{ let dil_i = ({i}) as i32; sortfilter::{which}(cx, self.{}, dil_i) }}", self.var(on))
    }

    /// The component's methods: one that runs each proxy, its compare, and `sf_all`.
    pub(super) fn sf_methods(&self, o: &mut String, info: &Info, g: &str) {
        let all = self.sort_filters(info);
        let dms = self.delegate_models(info);
        self.dm_methods(o, info, g);
        let trees = self.tree_rows_of(info);
        self.tree_methods(o, info, g);
        if all.is_empty() && dms.is_empty() && trees.is_empty() {
            return;
        }
        let comp = self.comp_of(info);
        for e in &all {
            let (v, n, row) = (self.var(e), e.index, self.sf_row_type(e));
            // rows by field
            let mut arms = String::new();
            if let Some(st) = e.sf_row.st.map(|id| crate::sema::declare::struct_decl(self.f, id)) {
                for (i, f) in st.fields.iter().enumerate() {
                    let name = self.field_name(&f.cxx);
                    let by = |a: &str, b: &str| format!("i32::from({a} > {b}) - i32::from({a} < {b})");
                    let body = match f.ty.kind {
                        TypeKind::String => format!("if aware {{ collate::compare(&a.{name}, &b.{name}, &Default::default(), None) }} else {{ {} }}", by(&format!("a.{name}"), &format!("b.{name}"))),
                        TypeKind::Int | TypeKind::Real | TypeKind::Bool => by(&format!("a.{name}"), &format!("b.{name}")),
                        TypeKind::Enum => by(&format!("(a.{name} as i32)"), &format!("(b.{name} as i32)")),
                        _ => continue,
                    };
                    let _ = writeln!(arms, "            {i} => {body},");
                }
            }
            let _ = writeln!(o, "\n    #[allow(unused_variables, clippy::all)]\n    fn sf{n}_cmp(a: &{row}, b: &{row}, key: i32, aware: bool) -> i32 {{\n        match key {{\n{arms}            _ => 0,\n        }}\n    }}");

            let list = e.sf_list.map(|p| self.prop_field(&crate::sema::members::prop_decl(self.f, p).name));
            let log = list.as_ref().map(|f| format!("self.dil_list_{}", f.trim_start_matches("r#")));
            let end = match &log {
                Some(log) => format!("{log}.end()"),
                None => format!("cx.model_log(self.sf{n}_src).map_or(0, |l| l.end())"),
            };
            // the filter over the source's rows
            let keeps = match e.sf_filter {
                Some(fr) => {
                    let fd = crate::sema::members::func_decl(self.f, fr);
                    let name = snake_name(&fd.name);
                    let (count, get) = match &list {
                        Some(f) => (format!("self.{f}.len() as i32"), format!("row_at(&self.{f}, i)")),
                        None => (format!("cx.model_count(self.sf{n}_src)"), format!("cx.model_row(self.sf{n}_src, i)")),
                    };
                    let dil_up = if self.creates() { "&mut NoUp, " } else { "" };
                    format!("        let mut dil_keeps = Vec::new();\n        for i in 0..{count} {{\n            let dil_r = {get};\n            dil_keeps.push(self.fn_{name}(cx, c, {dil_up}dil_r));\n        }}\n        let mut keep = |_: &Cx, s: i32, _: &{row}| usize::try_from(s).ok().and_then(|s| dil_keeps.get(s)).copied().unwrap_or(true);\n")
                }
                None => format!("        let mut keep = |_: &Cx, _: i32, _: &{row}| true;\n"),
            };
            let update = match (&list, &log) {
                // a list says what it did in its own log: followed first, whatever else
                (Some(f), Some(log)) => format!("        sortfilter::update_list(cx, dil_id, &self.{f}, &{log}, &mut dil_o);\n"),
                _ => "        if how <= 1 {\n            sortfilter::set_source(cx, dil_id, self.sf".to_string() + &format!("{n}_src, &mut dil_o);\n        }}\n"),
            };
            let rev = usize::try_from(e.list_rev_slot).ok().and_then(|i| info.slots.get(i)).map_or(String::new(), |sl| format!("        let dil_rev = cx.model_revision(Some(dil_id));\n        if dil_rev != self.sf{n}_rev {{\n            self.sf{n}_rev = dil_rev;\n            self.dirty.or_sparse({g}::MASKS[{g}::{}]);\n        }}\n", self.slot_id(sl, info)));
            let _ = writeln!(o, "\n    /// Brings {} up to date. `how`: 0 what the source said, 1 another source, 2 the\n    /// order, 3 the filter.\n    #[allow(unused_variables, clippy::all)]\n    fn sf{n}_run(&mut self, cx: &mut Cx, c: &Ctx, how: u8) {{\n        let dil_end = {end};\n        if how == 0 && dil_end == self.sf{n}_end {{\n            return;\n        }}\n        self.sf{n}_end = dil_end;\n        let dil_id = self.{v};\n{keeps}        let mut dil_o = sortfilter::Order {{ keep: &mut keep, compare: Self::sf{n}_cmp }};\n{update}        match how {{\n            2 => sortfilter::set_sort(cx, dil_id, self.sf{n}_key, self.sf{n}_up, self.sf{n}_aware, i18n::version(), &mut dil_o),\n            3 => sortfilter::refilter(cx, dil_id, &mut dil_o),\n            _ => {{}}\n        }}\n{rev}    }}", e.id);
        }
        let mut runs: String = all.iter().map(|e| format!("        self.sf{}_run(cx, c, 0);\n", e.index)).collect();
        // a DelegateModel before, for a SortFilterModel over it, and after, for one under it
        if !dms.is_empty() {
            let own: String = dms.iter().map(|e| format!("        self.dm{}_run(cx);\n", e.index)).collect();
            runs = format!("{own}{runs}{}", if all.is_empty() { String::new() } else { own.clone() });
        }
        for e in &trees {
            runs.push_str(&format!("        self.tr{}_run(cx);\n", e.index));
        }
        let told = if self.dm_told(o, info) { "        self.dm_told(cx, c);\n" } else { "" };
        // (a filter that assigns to a local of its own would come back here)
        let _ = writeln!(o, "\n    /// Every SortFilterModel of {}, brought up to date.\n    fn sf_all(&mut self, cx: &mut Cx, c: &Ctx) {{\n        if self.sf_busy {{\n            return;\n        }}\n        self.sf_busy = true;\n{runs}        self.sf_busy = false;\n{told}    }}", comp.name);
    }
}

fn snake_name(n: &str) -> String {
    super::snake(n).trim_start_matches("r#").to_string()
}
