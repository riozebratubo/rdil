//! DelegateModel and its groups (dil_emit.cpp's `dil::GroupModel` members and the group
//! reads, writes and methods), over rdil-ui's groupmodel.rs. It is kept up to date with
//! the SortFilterModels, on the same calls (sortfilter.rs, D37).
//!
//! Refused by name: one over a tree, a group's onChanged and create().

use super::{Ek, Emitter};
use crate::ast::{Element, Expr, StructId, Type, TypeKind};
use crate::sema::info::{Info, Slot};
use std::fmt::Write as _;

impl<'a> Emitter<'a> {
    pub(super) fn delegate_models(&self, info: &Info) -> Vec<&'a Element> {
        let f = self.f;
        info.elements.iter().map(|&e| f.elem(e)).filter(|e| e.kind == "DelegateModel" && e.sf_row.kind != TypeKind::Unknown).collect()
    }

    pub(super) fn dm_fields(&self, info: &Info, init: bool) -> String {
        let mut o = String::new();
        for e in self.delegate_models(info) {
            if e.owning_repeat.is_some() {
                self.todo("a DelegateModel in a repeated block");
            }
            let (v, n) = (self.var(e), e.index);
            // over a tree: the children of rootIndex, as a tree's rows with none open
            if e.dm_tree {
                let _ = if init { writeln!(o, "            dm{n}_tree,") } else { writeln!(o, "    dm{n}_tree: ModelId<{}>,", self.rust_type(&e.sf_row)) };
            }
            if init {
                let _ = writeln!(o, "            {v},\n            dm{n}_rev: 0,\n            dm{n}_groups: 0,");
            } else {
                let _ = writeln!(o, "    /// DelegateModel {}, and what was last seen of it\n    {v}: ModelId<{}>,\n    dm{n}_rev: u32,\n    dm{n}_groups: u32,", e.id, self.rust_type(&e.sf_row));
            }
        }
        o
    }

    pub(super) fn dm_make(&self, info: &Info) -> String {
        let mut o = String::new();
        for e in self.delegate_models(info) {
            let v = self.var(e);
            let _ = writeln!(o, "        let {v} = groupmodel::add::<{}>(cx);", self.rust_type(&e.sf_row));
            if e.dm_tree {
                let _ = writeln!(o, "        let dm{}_tree = treeproxy::add::<{}>(cx);", e.index, self.rust_type(&e.sf_row));
            }
            let watched = self.dm_heard(e).iter().fold(0u32, |m, h| m | (1 << h.0));
            if watched != 0 {
                let _ = writeln!(o, "        groupmodel::set_watched(cx, {v}, {watched}); // the groups with an onChanged");
            }
            if e.dm_defaults != 0 {
                let _ = writeln!(o, "        groupmodel::set_defaults(cx, {v}, {}); // the groups a new row joins", e.dm_defaults);
            }
        }
        o
    }

    /// What recomputing one of its slots runs.
    pub(super) fn dm_stmt(&self, e: &Element, s: &Slot) -> Option<String> {
        let (v, n) = (self.var(e), e.index);
        let value = |name: &str| e.props.iter().find(|a| a.name == name).and_then(|a| a.value.as_deref());
        let run = format!("self.dm{n}_run(cx);");
        match s.sf_what {
            b'm' if e.sf_list.is_some() => Some(run),
            b'm' if e.dm_tree => value("model").map(|m| format!("{{ let dil_m = {}; treeproxy::set_source(cx, self.dm{n}_tree, dil_m); groupmodel::set_source(cx, self.{v}, Some(self.dm{n}_tree)); {run} }}", self.ex(m, Ek::default()))),
            b'R' => value("rootIndex").map(|r| format!("{{ let dil_r = {}; treeproxy::set_root(cx, self.dm{n}_tree, &dil_r); {run} }}", self.ex(r, Ek::default()))),
            b'm' => value("model").map(|m| format!("{{ let dil_m = {}; groupmodel::set_source(cx, self.{v}, dil_m); {run} }}", self.ex(m, Ek::default()))),
            b'g' => value("filterOnGroup").map(|f| {
                let g = if e.dm_filter >= 0 {
                    e.dm_filter.to_string()
                } else {
                    let arms: String = self.dm_names(e).iter().map(|(b, name)| format!("{} => {b}, ", super::rust_str(name))).collect();
                    format!("{{ let dil_by = {}; match &dil_by[..] {{ {arms}_ => 0 }} }}", self.as_string(f, Ek::default()))
                };
                format!("{{ let dil_g = {g}; groupmodel::set_filter_group(cx, self.{v}, dil_g); {run} }}")
            }),
            b'r' => Some(run),
            _ => None,
        }
    }

    /// The groups by bit.
    fn dm_names(&self, dm: &Element) -> Vec<(i32, String)> {
        let mut n = vec![(0, "items".to_string())];
        n.extend(dm.dm_groups.iter().map(|&g| (self.el(g).dm_bit, self.el(g).dm_name.clone())));
        n.push((31, "persistedItems".to_string()));
        n
    }

    /// `dm<N>_run`: brings one up to date and tells what reads it.
    pub(super) fn dm_methods(&self, o: &mut String, info: &Info, g: &str) {
        for e in self.delegate_models(info) {
            let (v, n) = (self.var(e), e.index);
            let update = match e.sf_list {
                Some(p) => {
                    let f = self.prop_field(&crate::sema::members::prop_decl(self.f, p).name);
                    format!("groupmodel::update_list(cx, dil_id, &self.{f}, &self.dil_list_{});", f.trim_start_matches("r#"))
                }
                None if e.dm_tree => format!("treeproxy::update(cx, self.dm{n}_tree);\n        groupmodel::update(cx, dil_id);"),
                None => "groupmodel::update(cx, dil_id);".to_string(),
            };
            let dirty = |slot: i32| usize::try_from(slot).ok().and_then(|i| info.slots.get(i)).map_or_else(String::new, |sl| format!("            self.dirty.or_sparse({g}::MASKS[{g}::{}]);\n", self.slot_id(sl, info)));
            let _ = writeln!(o, "\n    /// Brings {} up to date.\n    fn dm{n}_run(&mut self, cx: &mut Cx) {{\n        let dil_id = self.{v};\n        {update}\n        let dil_rev = cx.model_revision(Some(dil_id));\n        if dil_rev != self.dm{n}_rev {{\n            self.dm{n}_rev = dil_rev;\n{}        }}\n        let dil_groups = groupmodel::groups(cx, dil_id).map_or(0, |m| m.revision());\n        if dil_groups != self.dm{n}_groups {{\n            self.dm{n}_groups = dil_groups;\n{}        }}\n    }}", e.id, dirty(e.list_rev_slot), dirty(e.sf_slot[2]));
        }
    }

    /// The groups of `dm` with an onChanged: (bit, method).
    fn dm_heard(&self, dm: &Element) -> Vec<(i32, i32)> {
        dm.dm_groups.iter().map(|&g| self.el(g)).filter_map(|g| g.handlers.iter().find(|h| Self::group_signal(g, h)).map(|h| (g.dm_bit, h.index))).collect()
    }

    pub(super) fn group_signal(e: &Element, h: &crate::ast::Handler) -> bool {
        e.kind == "DelegateModelGroup" && h.rt_field == "on_changed"
    }

    /// `dm_told`: each watched group's changes to its handler, once the proxies are up
    /// to date (DIL calls it from inside the change).
    pub(super) fn dm_told(&self, o: &mut String, info: &Info) -> bool {
        let mut body = String::new();
        for e in self.delegate_models(info) {
            let heard = self.dm_heard(e);
            if heard.is_empty() {
                continue;
            }
            let arms: String = heard.iter().map(|(bit, h)| format!("                {bit} => self.h{h}(cx, c, &mut NoUp, dil_c.removed, dil_c.inserted),\n")).collect();
            let _ = writeln!(body, "        for dil_c in groupmodel::take_changes(cx, self.{}) {{\n            match dil_c.group {{\n{arms}                _ => {{}}\n            }}\n        }}", self.var(e));
        }
        if body.is_empty() {
            return false;
        }
        let _ = writeln!(o, "\n    fn dm_told(&mut self, cx: &mut Cx, c: &Ctx) {{\n{body}    }}");
        true
    }

    /// A block's DelegateModel, and the source row its copy shows.
    fn dm_of(&self, b: &Element) -> Option<(String, String)> {
        let dm = self.el(b.dm_model?);
        let v = format!("self.{}", self.var(dm));
        let src = format!("groupmodel::groups(cx, {v}).map_or(-1, |m| m.map_to_source({}i))", self.copy_path(b));
        Some((v, src))
    }

    /// `DelegateModel.inSelected` and `DelegateModel.selectedIndex`.
    pub(super) fn dm_read(&self, e: &Expr) -> String {
        let Some((v, src)) = e.ref_elem.and_then(|b| self.dm_of(self.el(b))) else { return self.todo("a group of no DelegateModel") };
        let (ask, none) = if e.ref_what == b'i' { ("is_in", "false") } else { ("index_in", "-1") };
        format!("{{ let dil_s = {src}; groupmodel::groups(cx, {v}).map_or({none}, |m| m.{ask}(dil_s, {})) }}", e.group_bit)
    }

    pub(super) fn dm_write(&self, b: &Element, bit: i32, value: &str) -> String {
        let Some((v, src)) = self.dm_of(b) else { return self.todo("a group of no DelegateModel") };
        format!("{{ let dil_v = {value}; let dil_s = {src}; groupmodel::set_in(cx, {v}, dil_s, {bit}, dil_v); }}")
    }

    /// `selected.count`.
    pub(super) fn dm_count(&self, e: &Expr) -> String {
        let Some(dm) = e.ref_elem.map(|m| self.el(m)) else { return self.todo("a group of no DelegateModel") };
        format!("groupmodel::groups(cx, self.{}).map_or(0, |m| m.group_count({}))", self.var(dm), e.group_bit)
    }

    /// A group's methods (dilc's ref_what 'G').
    pub(super) fn dm_method(&self, e: &Expr, dm: &Element) -> String {
        let v = format!("self.{}", self.var(dm));
        let g = e.group_bit;
        let int = Type { kind: TypeKind::Int, ..Type::default() };
        let k = Ek::default();
        // insert()'s second argument is a row; every other one is a number
        let args: Vec<String> = e.a.iter().enumerate().map(|(i, a)| if e.text == "insert" && i == 1 { self.ex(a, k) } else { self.as_type(a, &int, k) }).collect();
        let lets: String = args.iter().enumerate().map(|(i, a)| format!("let dil_a{i} = {a}; ")).collect();
        let list = (0..args.len()).map(|i| format!("dil_a{i}")).collect::<Vec<_>>().join(", ");
        let call = match e.text.as_str() {
            "get" => {
                let names: String = self.dm_names(dm).iter().map(|(b, n)| format!("({b}, {}), ", super::rust_str(n))).collect();
                return format!("{{ {lets}groupmodel::item_info(cx, {v}, {g}, dil_a0, &[{names}]) }}");
            }
            "create" => return self.dm_create(e, dm, &lets),
            "move" => format!("groupmodel::move_rows(cx, {v}, {g}, {list})"),
            "resolve" => format!("groupmodel::resolve(cx, {v}, {g}, {list})"),
            "insert" if args.len() == 2 => format!("groupmodel::insert(cx, {v}, {g}, {list}, {})", e.group_mask),
            "addGroups" => format!("groupmodel::change_groups(cx, {v}, {g}, {list}, {}, GroupsHow::Add)", e.group_mask),
            "setGroups" => format!("groupmodel::change_groups(cx, {v}, {g}, {list}, {}, GroupsHow::Set)", e.group_mask),
            "remove" | "removeGroups" => format!("groupmodel::change_groups(cx, {v}, {g}, {list}, {}, GroupsHow::Remove)", e.group_mask),
            other => return self.todo(&format!("a group's {other}")),
        };
        // what reads the groups hears at once
        format!("{{ {lets}{call}; self.sf_all(cx, c); }}")
    }

    /// create(i): the row joins persistedItems and its view makes its delegate now,
    /// which it then keeps; the copy's item, or none (dilc's dm_create).
    fn dm_create(&self, e: &Expr, dm: &Element, lets: &str) -> String {
        let blk = self.cur_info().and_then(|info| info.repeats.iter().map(|&r| self.el(r)).find(|b| b.dm_model.map(|m| self.el(m).index) == Some(dm.index)));
        let Some((blk, view, root)) = blk.filter(|b| b.in_view).and_then(|b| Some((b, b.parent?, self.view_root(b)?))) else {
            return self.todo("create() of no view at the top of the component");
        };
        let kind = self.el(view).kind.clone();
        // (in a block, `k<N>` of the copy the code runs for names its view and its copies)
        let (v, n, g) = (format!("self.{}", self.var(dm)), self.vec_path(blk), e.group_bit);
        let (item, view) = (self.view_root_field(root), self.item(self.el(view)));
        let up = if self.cur_up.get() { "up" } else { "&mut NoUp" };
        let (module, ctx) = match kind.as_str() {
            "PathView" => ("pathview", ""),
            k if super::table_views::is_table(k) => ("tableview", "c, "),
            _ => ("listview", ""),
        };
        format!("{{ {lets}let dil_r = groupmodel::groups(cx, {v}).map_or(-1, |m| m.index_at_in({g}, dil_a0, m.filter_group())); if dil_r < 0 {{ None }} else {{ let dil_g = groupmodel::groups(cx, {v}).map_or(0, |m| m.filter_group()); groupmodel::change_groups(cx, {v}, dil_g, dil_r, 1, 1u32 << 31, GroupsHow::Add); self.sf_all(cx, c); let dil_view = {view}; let dil_copy = rdil_ui::{module}::keep_copy(cx, &mut |cx, f, args| {{ self.dispatch(cx, c, f, args, {up}); }}, dil_view, {ctx}dil_r); dil_copy.and_then(|k| {n}.iter().find(|r| u64::from(r.owner) == k).map(|r| r.{item})) }} }}")
    }

    /// modelIndex(i) and parentModelIndex(): over a tree, the path of row i of the node
    /// shown and of that node's parent; nothing otherwise.
    pub(super) fn dm_index(&self, e: &Expr, dm: &Element) -> String {
        if !dm.dm_tree {
            return "Vec::<i32>::new()".to_string();
        }
        let path = format!("treeproxy::rows(cx, self.dm{}_tree).map(|r| r.root().to_vec()).unwrap_or_default()", dm.index);
        match (e.text.as_str(), e.a.first()) {
            ("modelIndex", Some(a)) => format!("{{ let dil_i = {}; let mut dil_p = {path}; dil_p.push(dil_i); dil_p }}", self.as_type(a, &Type { kind: TypeKind::Int, ..Type::default() }, Ek::default())),
            _ => format!("{{ let mut dil_p = {path}; dil_p.pop(); dil_p }}"),
        }
    }

    /// Whether the view of a DelegateModel's block asks which rows it keeps.
    pub(super) fn dm_persists(&self, b: &Element) -> Option<&'a Element> {
        b.dm_model.filter(|_| b.in_view).map(|m| self.el(m))
    }

    /// The type of what get(i) gives.
    pub(super) fn dm_rust_type(&self, t: &Type) -> Option<String> {
        // what onChanged is handed
        if t.kind == TypeKind::Struct && t.name == "GroupChange" {
            return Some("groupmodel::GroupChange".to_string());
        }
        let id: StructId = t.st.filter(|id| t.kind == TypeKind::Struct && id.0 >= crate::sema::builtins::DM_ITEM_BASE)?;
        let row = crate::sema::declare::struct_decl(self.f, id).fields.first()?;
        (id.0 < crate::sema::builtins::DM_ITEM_BASE + self.f.dm_item_structs.len() as u32).then(|| format!("groupmodel::DelegateItem<{}>", self.rust_type(&row.ty)))
    }
}
