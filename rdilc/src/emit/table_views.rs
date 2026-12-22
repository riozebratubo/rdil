//! TableView and the header views (dil_emit.cpp's table_hooks and the table's reads and
//! methods), over rdil-ui's tableview.rs.
//!
//! A table's block is a view block (views.rs) whose copy is a cell: beside its `i` -- the
//! row, or the column in a horizontal header -- it keeps `row` and `col`, and the table
//! asks with `Args::Table`.
//!
//! So far: over a count, a list or a model, with `columns: [..]`. A table<T>'s cells, a
//! TreeView and an edit delegate are refused by name.

use super::*;
use super::views::VIEW_FIRE;

pub(super) fn is_table(kind: &str) -> bool {
    matches!(kind, "TableView" | "HorizontalHeaderView" | "VerticalHeaderView" | "TreeView")
}

/// A table's signals: the runtime's name, the call that carries it, and what the handler
/// is handed of it.
const SIGNALS: &[(&str, &str, &str, &str)] = &[
    ("on_current_changed", "CurrentChanged", "{ row, column, was_row, was_column }", ", *row, *column, *was_row, *was_column"),
    ("on_selection_changed", "SelectionChanged", "", ""),
    ("on_edit_started", "EditStarted", "{ row, column }", ", *row, *column"),
    ("on_edit_finished", "EditFinished", "{ row, column, committed }", ", *row, *column, *committed"),
    ("on_activated", "Activated", "{ row, column }", ", *row, *column"),
    ("on_cell_tapped", "CellTapped", "{ row, column, was_selected }", ", *row, *column, *was_selected"),
];

const TABLE_FIELDS: &[&str] = &["column_spacing", "row_spacing", "reuse_items", "sync_direction", "edit_triggers", "resizable_columns", "resizable_rows"];

const TABLE_READS: &[(&str, &str)] = &[
    ("rows", "rows()"),
    ("columns", "columns()"),
    ("current_row()", "current_row()"),
    ("current_column()", "current_column()"),
    ("selection_count()", "selection_count()"),
    ("selection_revision()", "selection_revision()"),
    ("editing_row()", "editing_row()"),
    ("editing_column()", "editing_column()"),
    ("alternating_rows()", "alternating_rows()"),
    ("root_path()", "root_path().to_vec()"),
];

fn table_enum(field: &str) -> Option<&'static str> {
    match field {
        "selection_behavior" => Some("SelectionBehavior"),
        "selection_mode" => Some("SelectionMode"),
        _ => None,
    }
}

impl<'a> Emitter<'a> {
    /// Whether block `b`'s copies are a table's cells.
    pub(super) fn table_block(&self, b: &Element) -> bool {
        b.in_view && b.parent.is_some_and(|p| is_table(&self.el(p).kind))
    }

    /// Whether `h` is a table's signal, which arrives with what the table asks.
    pub(super) fn table_signal(e: &Element, h: &crate::ast::Handler) -> bool {
        // (a TreeView's expanded and collapsed are called by what opens and closes)
        let known = SIGNALS.iter().any(|s| s.0 == h.rt_field) || matches!(h.rt_field.as_str(), "on_expanded" | "on_collapsed");
        e.instance_of.is_none() && is_table(&e.kind) && h.kind == HandlerKind::Signal && !h.own_signal && h.signal_global.is_none() && known
    }

    /// The handlers on the table of block `b`: which signal, and the method.
    pub(super) fn table_signals(&self, b: &Element) -> Vec<(usize, i32)> {
        let Some(v) = b.parent.map(|p| self.el(p)) else { return Vec::new() };
        v.handlers.iter().filter(|h| Self::table_signal(v, h)).filter_map(|h| SIGNALS.iter().position(|s| s.0 == h.rt_field).map(|i| (i, h.index))).collect()
    }

    /// TableView.onCommit's method, on the block's edit delegate.
    pub(super) fn table_commit(&self, b: &Element) -> Option<i32> {
        let editor = self.el(b.edit_elem?);
        editor.handlers.iter().find(|h| h.kind == HandlerKind::ViewEvent && h.rt_field == "onCommit").map(|h| h.index)
    }

    pub(super) fn table_create(&self, kind: &str) -> Option<String> {
        let k = match kind {
            "TableView" | "TreeView" => "Table",
            "HorizontalHeaderView" => "HorizontalHeader",
            "VerticalHeaderView" => "VerticalHeader",
            _ => return None,
        };
        Some(format!("cx.tree.create_table_view(TableKind::{k})"))
    }

    pub(super) fn table_place(&self, it: &str, field: &str) -> Option<String> {
        (TABLE_FIELDS.contains(&field) || table_enum(field).is_some()).then(|| format!("cx.tree.tablev({it}).props.{field}"))
    }

    pub(super) fn table_read(&self, e: &Element, spec: &PropSpec) -> Option<String> {
        if e.instance_of.is_some() || !is_table(self.item_kind(e)) {
            return None;
        }
        let read = TABLE_READS.iter().find(|r| r.0 == spec.field)?.1;
        Some(format!("cx.tree.table_view({}).expect(\"a table\").{read}", self.item(e)))
    }

    pub(super) fn table_write(&self, e: &Element, spec: &PropSpec, value: &Expr, k: Ek) -> Option<String> {
        if e.instance_of.is_some() || !is_table(self.item_kind(e)) {
            return None;
        }
        let it = self.item(e);
        if spec.field == "alternating_rows()" {
            return Some(format!("{{ let dil_v = {}; cx.tree.table_set_alternating_rows({it}, dil_v); }}", self.ex(value, k)));
        }
        if spec.field == "root_path()" {
            // the table keeps it; the tree's rows take it from there (tr<N>_run), so no
            // dispatcher is needed here
            let read = e.tree_rows.map_or_else(String::new, |r| format!(" self.tr{}_run(cx);", self.el(r).index));
            return Some(format!("{{ let dil_v = {}; rdil_ui::tableview::set_root_path(cx, &mut |_, _, _| {{}}, {it}, dil_v);{read} }}", self.ex(value, k)));
        }
        let ty = table_enum(spec.field)?;
        Some(format!("{{ let dil_v = {}; cx.tree.tablev({it}).props.{} = {ty}::of(dil_v); }}", self.as_type(value, &Type { kind: TypeKind::Int, ..Type::default() }, k), spec.field))
    }

    /// syncView.
    pub(super) fn table_wiring(&self, o: &mut String, e: &Element) {
        if e.instance_of.is_none()
            && is_table(&e.kind)
            && let Some(t) = e.sync_target
        {
            let _ = writeln!(o, "        cx.tree.tablev({}).props.sync_view = Some({});", self.item(e), self.item(self.el(t)));
        }
    }

    /// A table's methods (dilc's ref_what 'T'). Sizes in dp.
    pub(super) fn table_method(&self, e: &Expr, el: &Element) -> String {
        if let Some(tree) = self.tree_method(e, el) {
            return tree;
        }
        let it = self.item(el);
        let int = Type { kind: TypeKind::Int, ..Type::default() };
        let real = Type { kind: TypeKind::Real, ..Type::default() };
        let args: Vec<String> = e.a.iter().enumerate().map(|(i, a)| self.as_type(a, if matches!(e.text.as_str(), "setColumnWidth" | "setRowHeight") && i == 1 || e.text == "cellAtPosition" { &real } else { &int }, Ek::default())).collect();
        let a = |i: usize| args.get(i).map_or("0", String::as_str);
        let lets: String = args.iter().enumerate().map(|(i, v)| format!("let dil_a{i} = {v}; ")).collect();
        let t = format!("cx.tree.table_view({it}).expect(\"a table\")");
        // what changes the selection tells the screen at once
        let telling = |call: &str| {
            let up = if self.cur_up.get() { "up" } else { "&mut NoUp" };
            format!("{{ {lets}let dil_t = {it}; rdil_ui::tableview::{call}; }}").replace("DIL_D", &format!("&mut |cx, f, args| {{ self.dispatch(cx, c, f, args, {up}); }}"))
        };
        let size = |get: &str| format!("{{ let dil_a0 = {}; let dil_v = {t}.{get}(dil_a0); (if dil_v < 0.0 {{ -1.0 }} else {{ dil_v / c.scale }}) as f64 }}", a(0));
        match e.text.as_str() {
            "positionViewAtCell" => format!("{{ {lets}cx.tree.table_position_view_at_cell({it}, dil_a0, dil_a1, dil_a2); }}"),
            "positionViewAtRow" => format!("{{ {lets}cx.tree.table_position_view_at_row({it}, dil_a0, dil_a1); }}"),
            "positionViewAtColumn" => format!("{{ {lets}cx.tree.table_position_view_at_column({it}, dil_a0, dil_a1); }}"),
            "forceLayout" => format!("cx.tree.table_force_layout({it})"),
            "clearColumnWidths" => format!("cx.tree.table_clear_sizes({it}, true)"),
            "clearRowHeights" => format!("cx.tree.table_clear_sizes({it}, false)"),
            "setColumnWidth" | "setRowHeight" => format!("{{ {lets}cx.tree.table_set_size({it}, {}, dil_a0, if dil_a1 < 0.0 {{ -1.0 }} else {{ (dil_a1 * (c.scale as f64)) as f32 }}); }}", e.text == "setColumnWidth"),
            "clearSelection" => telling("clear_selection(cx, DIL_D, dil_t)"),
            "selectAll" => telling("select_all(cx, DIL_D, dil_t)"),
            "closeEditor" => telling("close_editor(cx, DIL_D, dil_t)"),
            "commit" => telling("commit_edit(cx, DIL_D, dil_t)"),
            "edit" => telling("edit(cx, DIL_D, dil_t, dil_a0, dil_a1)"),
            "setCurrentCell" => telling("set_current_cell(cx, DIL_D, dil_t, dil_a0, dil_a1)"),
            "select" => telling("select_cell(cx, DIL_D, dil_t, dil_a0, dil_a1, Select::Replace)"),
            "toggleSelected" => telling("select_cell(cx, DIL_D, dil_t, dil_a0, dil_a1, Select::Toggle)"),
            "extendSelection" => telling("select_cell(cx, DIL_D, dil_t, dil_a0, dil_a1, Select::Extend)"),
            "selectRange" => telling("select_range(cx, DIL_D, dil_t, dil_a0, dil_a1, dil_a2, dil_a3, false)"),
            "isSelected" => format!("{{ {lets}{t}.is_selected(dil_a0, dil_a1) }}"),
            "isRowSelected" => format!("{{ {lets}{t}.is_row_selected(dil_a0) }}"),
            "isColumnSelected" => format!("{{ {lets}{t}.is_column_selected(dil_a0) }}"),
            "columnWidth" => size("column_width"),
            "rowHeight" => size("row_height"),
            "explicitColumnWidth" => size("explicit_column_width"),
            "explicitRowHeight" => size("explicit_row_height"),
            "implicitColumnWidth" => size("implicit_column_width"),
            "implicitRowHeight" => size("implicit_row_height"),
            "isColumnLoaded" => format!("{{ {lets}{t}.is_column_loaded(dil_a0) }}"),
            "isRowLoaded" => format!("{{ {lets}{t}.is_row_loaded(dil_a0) }}"),
            // (-1, -1 where there is no cell)
            "cellAtPosition" => {
                let (x, y) = (self.as_type(&e.a[0], &real, Ek::default()), self.as_type(&e.a[1], &real, Ek::default()));
                format!("{{ let (dil_x, dil_y) = ({x}, {y}); let (dil_c, dil_r) = cx.tree.table_cell_at_position({it}, (dil_x * (c.scale as f64)) as f32, (dil_y * (c.scale as f64)) as f32).unwrap_or((-1, -1)); let mut dil_p = <{}>::default(); dil_p.x = dil_c as _; dil_p.y = dil_r as _; dil_p }}", self.rust_type(&e.ty))
            }
            "itemAtCell" => self.view_copy_named(el, &format!("{{ {lets}{t}.item_at_cell(dil_a0, dil_a1) }}")),
            other => self.todo(&format!("a table's {other}")),
        }
    }

    /// `row`, `column`, `display`, `selected` and the like in a table's delegate.
    pub(super) fn table_cell(&self, b: &Element, what: u8) -> String {
        let copy = self.copy_path(b);
        let Some(v) = b.parent.map(|p| self.el(p)) else { return self.todo("a cell of no table") };
        let t = format!("cx.tree.table_view({}).expect(\"a table\")", self.item(v));
        match what {
            b'r' => format!("{copy}row"),
            b'c' => format!("{copy}col"),
            b'T' => format!("({copy}col == 0)"),
            b'A' => format!("({t}.alternating_rows() && (({copy}row & 1) != 0))"),
            b'S' => format!("{t}.is_selected({copy}row, {copy}col)"),
            b'U' => format!("{t}.is_current({copy}row, {copy}col)"),
            b'G' => format!("{t}.is_editing({copy}row, {copy}col)"),
            b'd' => self.table_display(b, v),
            _ => self.tree_cell(b, what),
        }
    }

    /// `display`: the column's field of the row, or the row itself, as text.
    fn table_display(&self, b: &Element, view: &Element) -> String {
        let copy = self.copy_path(b);
        // a header counting a table's columns or rows shows each from 1
        if matches!(b.model_kind, b'i' | b'r') {
            let from_one = if matches!(view.kind.as_str(), "HorizontalHeaderView" | "VerticalHeaderView") { " + 1" } else { "" };
            return format!("({copy}i{from_one}).to_string()");
        }
        let row = self.block_row(b, &format!("{copy}i"));
        let rt = &b.row_type;
        // (dil::append of the value; an enum prints its name)
        let text = |v: String, kind: TypeKind| match kind {
            TypeKind::String => Some(v),
            TypeKind::Enum => Some(format!("{v}.name().to_string()")),
            TypeKind::Int | TypeKind::Bool | TypeKind::Real => Some(format!("{{ let mut dil_s = String::new(); append(&mut dil_s, &({v})); dil_s }}")),
            _ => None,
        };
        if rt.kind == TypeKind::Struct && !view.table_fields.is_empty() {
            let Some(st) = rt.st.map(|id| crate::sema::declare::struct_decl(self.f, id)) else { return self.todo("display of this row") };
            let mut arms = String::new();
            for (i, &fi) in view.table_fields.iter().enumerate() {
                let fd = &st.fields[fi as usize];
                let Some(v) = text(format!("dil_r.{}", self.field_name(&fd.cxx)), fd.ty.kind) else { return self.todo("display of a field of this type") };
                let _ = write!(arms, "{i} => {v}, ");
            }
            return format!("{{ let dil_r = {row}; match {copy}col {{ {arms}_ => String::new() }} }}");
        }
        text(row, rt.kind).unwrap_or_else(|| self.todo("display of this row"))
    }

    /// What is written of a table's block; the rest is refused by name.
    pub(super) fn table_gate(&self, b: &Element) {
        let Some(v) = b.parent.map(|p| self.el(p)) else { return };
        if !matches!(b.model_kind, b'i' | b'r' | b'l' | b'v' | b'm') {
            self.todo("a view over this kind of model");
        }
        if v.children.iter().filter(|&&k| self.el(k).repeat).count() != 1 || self.view_root(b).is_none() {
            self.todo("a view's delegate of this shape");
        }
        if b.children.iter().any(|&k| self.el(k).handlers.iter().any(|h| h.kind == HandlerKind::ViewEvent && !matches!(h.rt_field.as_str(), "onPooled" | "onReused"))) {
            self.todo("a table delegate's view events");
        }
    }

    /// The members of a cell copy beside every copy's.
    pub(super) fn table_copy_fields(&self, b: &Element) -> &'static str {
        if self.table_block(b) { "\n    /// the cell it shows\n    row: i32,\n    col: i32," } else { "" }
    }

    pub(super) fn table_copy_inits(&self, b: &Element) -> &'static str {
        if self.table_block(b) { "\n            row: -1,\n            col: -1," } else { "" }
    }

    fn table_tell(&self, b: &Element, call: &str) -> String {
        let n = b.repeat_index;
        let v = b.parent.map(|p| self.el(p));
        let view = v.map_or_else(String::new, |v| self.item(v));
        let mut flags = String::from(" dil_dg.pools = true;");
        if v.is_some_and(|v| v.col_provider.is_some()) {
            flags.push_str(" dil_dg.column_width = true;");
        }
        if v.is_some_and(|v| v.row_provider.is_some()) {
            flags.push_str(" dil_dg.row_height = true;");
        }
        if b.edit_elem.is_some() {
            flags.push_str(" dil_dg.editor = true;");
        }
        if v.is_some_and(|v| v.kind == "TreeView" && v.tree_rows.is_some()) {
            flags.push_str(" dil_dg.tree = true;");
        }
        if self.dm_persists(b).is_some() {
            flags.push_str(" dil_dg.persisted = true;");
        }
        let mut told = String::from("TableCall::Pooled { .. }");
        if self.table_commit(b).is_some() {
            told.push_str(" | TableCall::EditorCommit { .. }");
        }
        for (i, _) in self.table_signals(b) {
            let (field, call_name, fields, _) = SIGNALS[i];
            let _ = write!(flags, " dil_dg.{} = true;", &field[3..]);
            let _ = write!(told, " | TableCall::{call_name}{}", if fields.is_empty() { "" } else { " { .. }" });
        }
        let answer = if self.view_needs_ctx(b) {
            format!("if matches!(**call, {told}) {{\n                    self.view{n}(cx, c, &mut NoUp, call);\n                }} else {{\n                    self.view{n}_data(cx, call);\n                }}")
        } else {
            format!("self.view{n}_data(cx, call);")
        };
        format!(
            "        let dil_view = {view};\n        {{ let dil_dg = &mut cx.tree.tablev(dil_view).delegate; dil_dg.fire = Some(Fire {{ owner: self.owner, index: {fire} }});{flags} }}\n        let dil_d = &mut |cx: &mut Cx, _: Fire, args: &mut Args| {{\n            if let Args::Table(call) = args {{\n                {answer}\n            }}\n        }};\n        {call}\n",
            fire = VIEW_FIRE + n as u32
        )
    }

    /// A table's block over a number: the table counts the rows (a horizontal header its
    /// columns).
    pub(super) fn table_resize(&self, o: &mut String, b: &Element) {
        let n = b.repeat_index;
        let across = b.parent.is_some_and(|p| self.el(p).kind == "HorizontalHeaderView");
        let set = if across { "set_columns" } else { "set_rows" };
        let ctx = if self.view_needs_ctx(b) { ", c: &Ctx" } else { "" };
        let tell = self.table_tell(b, &format!("rdil_ui::tableview::{set}(cx, dil_d, dil_view, n);"));
        // (a range that moved renumbers the cells there are: the count may be the same)
        let numbered = if b.model_kind == b'r' {
            format!("if from != self.rep{n}_from {{\n            let dil_by = from.wrapping_sub(self.rep{n}_from);\n            self.rep{n}_from = from;\n            for k in 0..self.rep{n}.len() {{\n                self.rep{n}_renumber(k, self.rep{n}[k].i.wrapping_add(dil_by));\n            }}\n        }}")
        } else {
            "let _ = from;".to_string()
        };
        let _ = writeln!(o, "\n    fn rep{n}_resize(&mut self, cx: &mut Cx{ctx}, n: i32, from: i32) {{\n        {numbered}\n        self.rep{n}_n = n.max(0);\n{tell}    }}");
    }

    pub(super) fn table_apply(&self, o: &mut String, b: &Element, g: &str) {
        let n = b.repeat_index;
        let rows = self.block_len(b);
        let ctx = if self.view_needs_ctx(b) { ", c: &Ctx" } else { "" };
        let across = b.parent.is_some_and(|p| self.el(p).kind == "HorizontalHeaderView");
        let call = if across { "let _ = &ops;\n        rdil_ui::tableview::set_columns(cx, dil_d, dil_view, rows);" } else { "rdil_ui::tableview::model_ops(cx, dil_d, dil_view, &ops, rows);" };
        let tell = self.table_tell(b, call);
        let _ = writeln!(o, "\n    /// What block {n}'s model said, handed to its table.\n    fn rep{n}_apply(&mut self, cx: &mut Cx{ctx}) {{\n        let ops = self.rep{n}_q.take();\n        let rows = {rows};\n{tell}        self.dirty.or_sparse({g}::MASKS[{g}::S_rep{n}_count_]);\n    }}");
    }

    /// What the table of block `b` asks (dilc's dil_table<N>_make_ and the rest).
    pub(super) fn table_calls(&self, o: &mut String, b: &Element, g: &str, info: &Info) {
        let n = b.repeat_index;
        let (Some(root), Some(v)) = (self.view_root(b), b.parent.map(|p| self.el(p))) else { return };
        let root = self.view_root_field(root);
        let across = v.kind == "HorizontalHeaderView";
        let count = if Self::block_follows(b) { self.block_len(b) } else { format!("self.rep{n}_n") };
        // a table<T> has its own columns
        let columns = if b.table_cells {
            format!("cx.table_column_count({}rep{n}_m)", self.block_scope(b))
        } else if matches!(v.kind.as_str(), "TableView" | "TreeView") {
            v.table_fields.len().max(1).to_string()
        } else {
            "1".to_string()
        };
        let (rows, cols) = if across { ("1".to_string(), count) } else { (count, columns) };
        let index = if across { "column" } else { "row" };
        let numbered = if b.model_kind == b'r' { format!("self.rep{n}_from.wrapping_add({index})") } else { index.to_string() };
        let dirty_cell = usize::try_from(b.cell_slot).ok().and_then(|i| info.slots.get(i)).map_or_else(String::new, |s| format!("        self.rep{n}[k].dirty.or_sparse({g}::MASKS[{g}::{}]);\n", self.slot_id(s, info)));
        let _ = writeln!(o, "\n    /// The cell a copy shows now.\n    fn rep{n}_set_cell(&mut self, k: usize, row: i32, column: i32) {{\n        self.rep{n}_renumber(k, {numbered});\n        if self.rep{n}[k].row == row && self.rep{n}[k].col == column {{\n            return;\n        }}\n        self.rep{n}[k].row = row;\n        self.rep{n}[k].col = column;\n{dirty_cell}    }}");

        let (changed, reloaded) = if Self::block_follows(b) {
            (
                format!("            TableCall::Changed {{ copy, fields }} => {{\n                if let Some(k) = self.rep{n}.iter().position(|r| u64::from(r.owner) == *copy) {{\n                    self.rep{n}_row_changed(k, *fields);\n                }}\n            }}\n"),
                format!("                self.rep{n}_row_changed(k, ALL_FIELDS);\n"),
            )
        } else {
            (String::new(), String::new())
        };
        // columnWidthProvider and rowHeightProvider: dp, as the functions say them
        let mut providers = String::new();
        for (call, field, func) in [("ColumnWidth", "column", v.col_provider), ("RowHeight", "row", v.row_provider)] {
            let Some(fr) = func else { continue };
            let fd = crate::sema::members::func_decl(self.f, fr);
            let up = if self.takes_up(fd) { ", up" } else { "" };
            let _ = writeln!(providers, "        if let TableCall::{call} {{ {field}, out_px }} = call {{\n            let dil_v = self.fn_{}(cx, c{up}, *{field}) as f32;\n            *out_px = if dil_v < 0.0 {{ -1.0 }} else {{ dil_v * c.scale }};\n            return;\n        }}", snake(&fd.name).trim_start_matches("r#"));
        }
        let on_reused = self.view_handler(b, "onReused").map_or_else(String::new, |h| format!("                self.h{h}(cx, c, up, k);\n"));
        if let Some(h) = self.view_handler(b, "onPooled") {
            let _ = writeln!(providers, "        if let TableCall::Pooled {{ copy }} = call {{\n            if let Some(k) = self.rep{n}.iter().position(|r| u64::from(r.owner) == *copy) {{\n                self.h{h}(cx, c, up, k);\n            }}\n            return;\n        }}");
        }
        let synced = self.view_sync(b, info);
        providers.push_str(&self.tree_calls(b));
        if let Some(h) = self.table_commit(b) {
            let _ = writeln!(providers, "        if let TableCall::EditorCommit {{ copy }} = call {{\n            if let Some(k) = self.rep{n}.iter().position(|r| u64::from(r.owner) == *copy) {{\n                self.h{h}(cx, c, up, k);\n            }}\n            return;\n        }}");
        }
        for (i, h) in self.table_signals(b) {
            let (_, call_name, fields, args) = SIGNALS[i];
            let outer = self.outer_args(b);
            let _ = writeln!(providers, "        if let TableCall::{call_name}{fields} = call {{\n            self.h{h}(cx, c, up{outer}{args});\n            return;\n        }}", fields = if fields.is_empty() { String::new() } else { format!(" {fields}") });
        }
        let up = self.cur_name.borrow().clone();
        let _ = writeln!(
            o,
            "\n    /// What block {n}'s table asks: a copy for a cell, computed once, so it can be\n    /// measured.\n    #[allow(unused_variables)]\n    fn view{n}(&mut self, cx: &mut Cx, c: &Ctx, up: &mut dyn {up}Up, call: &mut TableCall) {{\n        if let TableCall::Make {{ row, column, out }} = call {{\n            self.rep{n}_new(cx, *{index});\n            let k = self.rep{n}.len() - 1;\n            self.rep{n}_set_cell(k, *row, *column);\n{synced}            for level in 0..={g}::PASSES {{\n                self.rep{n}_flush(cx, c, k, level, up);\n            }}\n            *out = Some((u64::from(self.rep{n}[k].owner), self.rep{n}[k].{root}));\n            return;\n        }}\n        if let TableCall::Reused {{ copy, row, column }} = call {{\n            if let Some(k) = self.rep{n}.iter().position(|r| u64::from(r.owner) == *copy) {{\n                self.rep{n}_set_cell(k, *row, *column);\n{reloaded}{on_reused}                for level in 0..={g}::PASSES {{\n                    self.rep{n}_flush(cx, c, k, level, up);\n                }}\n            }}\n            return;\n        }}\n{providers}        self.view{n}_data(cx, call);\n    }}"
        );
        let editor = b.edit_elem.map_or_else(String::new, |e| {
            let item = self.view_root_field(self.el(e));
            format!("            TableCall::EditorFocus {{ copy, take, out }} => {{\n                if let Some(k) = self.rep{n}.iter().position(|r| u64::from(r.owner) == *copy) {{\n                    let dil_e = self.rep{n}[k].{item};\n                    if *take {{\n                        cx.tree.force_active_focus(dil_e);\n                    }}\n                    *out = i32::from(cx.tree.active_focus(dil_e));\n                }}\n            }}\n")
        });
        let persisted = self.dm_persists(b).map_or_else(String::new, |dm| {
            let m = format!("self.{}", self.var(dm));
            format!("            TableCall::Persisted {{ row, out_kept }} => {{\n                *out_kept = groupmodel::groups(cx, {m}).is_some_and(|g| (g.groups_at(g.filter_group(), *row) >> 31) & 1 != 0);\n            }}\n")
        });
        let changed = format!("{changed}{editor}{persisted}");
        let _ = writeln!(
            o,
            "\n    /// ...and what needs no frame's context.\n    fn view{n}_data(&mut self, cx: &mut Cx, call: &mut TableCall) {{\n        match call {{\n            TableCall::Count {{ out_rows, out_columns }} => (*out_rows, *out_columns) = ({rows}, {cols}),\n            TableCall::Drop {{ copy }} => {{\n                if let Some(k) = self.rep{n}.iter().position(|r| u64::from(r.owner) == *copy) {{\n                    let r = self.rep{n}.remove(k);\n                    Self::rep{n}_drop(cx, r);\n                }}\n            }}\n            TableCall::Index {{ copy, row, column }} => {{\n                if let Some(k) = self.rep{n}.iter().position(|r| u64::from(r.owner) == *copy) {{\n                    self.rep{n}_set_cell(k, *row, *column);\n                }}\n            }}\n{changed}            _ => {{}}\n        }}\n    }}"
        );
    }
}
