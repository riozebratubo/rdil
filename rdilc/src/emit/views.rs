//! The views (dil_emit.cpp's view_hooks, and what resize_def, apply_def and block_ctor
//! write for a view's block).
//!
//! A view's delegate is a block like any other (`in_view`): its copies are rows of data in
//! `self.rep<N>` and their code is the component's (D33). What differs is who makes them.
//! The view does, for the rows it shows, by asking the component (`Args::View`): so the
//! block is never resized or applied here -- the view is told the count or the model's
//! notices -- and the view lists its own children. A copy is named to the view by its
//! `owner` number.
//!
//! So far: a ListView, a GridView, a MasonryView or a PathView with a plain delegate. The rest is refused
//! by name.

use super::*;

/// Where the views' questions are numbered among a component's callbacks.
pub(super) const VIEW_FIRE: u32 = 0x7000_0000;

/// The fields of the two views a binding may write as they are, as `ViewProps` names them.
const VIEW_FIELDS: &[&str] = &[
    "spacing", "cache_buffer", "margin_top", "margin_bottom", "margin_left", "margin_right", "key_navigation_enabled", "key_navigation_wraps", "highlight_follows_current_item",
    "highlight_move_velocity", "highlight_move_duration", "highlight_resize_velocity", "highlight_resize_duration", "preferred_highlight_begin", "preferred_highlight_end",
    "right_to_left", "reuse_items", "end_reached_threshold",
];

fn is_view(kind: &str) -> bool {
    matches!(kind, "ListView" | "GridView" | "MasonryView")
}

/// A PathView's settings a binding may write as they are, as `PathProps` names them.
const PATH_FIELDS: &[&str] = &[
    "path_item_count", "cache_item_count", "preferred_highlight_begin", "preferred_highlight_end", "highlight_move_duration", "interactive", "drag_margin", "flick_deceleration",
    "maximum_flick_velocity",
];

fn path_enum(field: &str) -> Option<&'static str> {
    match field {
        "highlight_range_mode" => Some("Range"),
        "snap_mode" => Some("Snap"),
        "movement_direction" => Some("Movement"),
        _ => None,
    }
}

/// The Rust enum a view's numbered setting is.
fn view_enum(field: &str) -> Option<&'static str> {
    match field {
        "highlight_range_mode" => Some("Range"),
        "snap_mode" => Some("Snap"),
        "header_positioning" | "footer_positioning" => Some("Place"),
        _ => None,
    }
}

impl<'a> Emitter<'a> {
    /// A view's own field, as a place; None for what it has as any Flickable or item does.
    pub(super) fn view_place(&self, kind: &str, it: &str, field: &str) -> Option<String> {
        if super::table_views::is_table(kind) {
            return self.table_place(it, field);
        }
        if kind == "PathView" {
            return (PATH_FIELDS.contains(&field) || path_enum(field).is_some()).then(|| format!("cx.tree.pathv({it}).props.{field}"));
        }
        if !is_view(kind) {
            return None;
        }
        if VIEW_FIELDS.contains(&field) || view_enum(field).is_some() {
            return Some(format!("cx.tree.lv({it}).{field}"));
        }
        if matches!(field, "cell_width" | "cell_height") {
            return Some(format!("*cx.tree.lv({it}).{field}_mut()"));
        }
        // a MasonryView's own
        if matches!(field, "columns" | "column_spacing") {
            return Some(format!("*cx.tree.lv({it}).{field}_mut()"));
        }
        if field == "rows" {
            return Some(format!("cx.tree.list_view({it}).expect(\"a view\").count()"));
        }
        if PANEL_FIELDS.contains(&field) || field == "clip" {
            return None;
        }
        Some(format!("cx.tree.flk({it}).{field}"))
    }

    /// `count` and `currentIndex` read back; None for what is read as anywhere else.
    pub(super) fn view_read(&self, e: &Element, spec: &PropSpec) -> Option<String> {
        if let Some(v) = self.table_read(e, spec) {
            return Some(v);
        }
        if e.instance_of.is_none() && self.item_kind(e) == "PathView" {
            let it = self.item(e);
            let read = match spec.field {
                "rows" => "count()",
                "current_index()" => "current_index()",
                "offset()" => "offset()",
                "moving()" => "moving()",
                "flicking()" => "flicking()",
                "dragging()" => "dragging()",
                _ => return None,
            };
            let v = format!("cx.tree.path_view({it}).expect(\"a PathView\").{read}");
            return Some(v);
        }
        if e.instance_of.is_some() || !is_view(self.item_kind(e)) {
            return None;
        }
        let it = self.item(e);
        match spec.field {
            "rows" => Some(format!("cx.tree.list_view({it}).expect(\"a view\").count()")),
            "current_index()" => Some(format!("cx.tree.list_view({it}).expect(\"a view\").current_index()")),
            // a MasonryView's, as its last placement worked it out
            "column_width()" => Some(format!("cx.tree.list_view({it}).expect(\"a view\").column_width()")),
            _ => None,
        }
    }

    /// A write of what a view takes through a call or as an enum, a statement; None for a
    /// plain field.
    pub(super) fn view_write(&self, e: &Element, spec: &PropSpec, value: &Expr, k: Ek) -> Option<String> {
        // a GridView's flow given as GridView.FlowLeftToRight and the like: a number
        if spec.field == "flow" && e.instance_of.is_none() && self.item_kind(e) == "GridView" {
            let v = self.as_type(value, &Type { kind: TypeKind::Int, ..Type::default() }, k);
            return Some(format!("{{ let dil_v = {v}; *cx.tree.lv({}).flow_mut() = if dil_v == 1 {{ GridFlow::TopToBottom }} else {{ GridFlow::LeftToRight }}; cx.tree.relayout({}); }}", self.item(e), self.item(e)));
        }
        if let Some(st) = self.table_write(e, spec, value, k) {
            return Some(st);
        }
        if e.instance_of.is_none() && self.item_kind(e) == "PathView" {
            let it = self.item(e);
            let int = Type { kind: TypeKind::Int, ..Type::default() };
            return match spec.field {
                "current_index()" => Some(format!("{{ let dil_v = {}; cx.tree.path_set_current_index({it}, dil_v); }}", self.as_type(value, &int, k))),
                "offset()" => Some(format!("{{ let dil_v = ({}) as f32; cx.tree.path_set_offset({it}, dil_v); }}", self.as_type(value, &Type { kind: TypeKind::Real, ..Type::default() }, k))),
                f => {
                    let ty = path_enum(f)?;
                    Some(format!("{{ let dil_v = {}; cx.tree.pathv({it}).props.{f} = {ty}::of(dil_v); cx.tree.relayout({it}); }}", self.as_type(value, &int, k)))
                }
            };
        }
        if e.instance_of.is_some() || !is_view(self.item_kind(e)) {
            return None;
        }
        let it = self.item(e);
        if spec.field == "current_index()" {
            return Some(format!("{{ let dil_v = {}; cx.tree.list_set_current_index({it}, dil_v); }}", self.as_type(value, &Type { kind: TypeKind::Int, ..Type::default() }, k)));
        }
        let ty = view_enum(spec.field)?;
        Some(format!("{{ let dil_v = {}; cx.tree.lv({it}).{} = {ty}::of(dil_v); cx.tree.relayout({it}); }}", self.as_type(value, &Type { kind: TypeKind::Int, ..Type::default() }, k), spec.field))
    }

    /// The constructor's part of what is not a plain field: orientation and flow, which are
    /// words. True when it wrote it.
    pub(super) fn view_word(&self, o: &mut String, e: &Element, spec: &PropSpec, literal: &str) -> bool {
        if e.instance_of.is_some() || !is_view(self.item_kind(e)) {
            return false;
        }
        let it = self.item(e);
        match spec.sink {
            Sink::VertEnum => {
                let _ = writeln!(o, "        cx.tree.lv({it}).vertical = {};", literal == "vertical");
            }
            Sink::FlowEnum if spec.field == "flow" => {
                let _ = writeln!(o, "        *cx.tree.lv({it}).flow_mut() = GridFlow::{};", if literal == "topToBottom" { "TopToBottom" } else { "LeftToRight" });
            }
            _ => return false,
        }
        true
    }

    /// The view's header, footer and highlight, which are elements of the component, and
    /// where its section labels go.
    pub(super) fn view_wiring(&self, o: &mut String, e: &Element) {
        self.table_wiring(o, e);
        if e.instance_of.is_none() && e.kind == "PathView" {
            let it = self.item(e);
            for k in e.children.iter().map(|&k| self.el(k)).filter(|k| k.attached_as == "highlight" && !k.pseudo) {
                let _ = writeln!(o, "        cx.tree.pathv({it}).props.highlight = Some({});", self.item(k));
            }
            return;
        }
        if e.instance_of.is_some() || !is_view(&e.kind) {
            return;
        }
        let it = self.item(e);
        if !e.section_role.is_empty() && e.section_labels != 1 {
            let _ = writeln!(o, "        cx.tree.lv({it}).section_labels = {};", e.section_labels);
        }
        for k in e.children.iter().map(|&k| self.el(k)) {
            let slot = k.attached_as.as_str();
            if matches!(slot, "header" | "footer" | "highlight") && !k.pseudo {
                let _ = writeln!(o, "        cx.tree.lv({it}).{slot} = Some({});", self.item(k));
            }
        }
    }

    /// A view's methods (dilc's ref_what 'V'). Positions in dp, as bindings write them.
    pub(super) fn view_method(&self, e: &Expr, el: &Element) -> String {
        if el.kind == "PathView" {
            return self.path_method(e, el);
        }
        if !is_view(&el.kind) {
            return self.todo(&format!("a {}'s methods", el.kind));
        }
        let it = self.item(el);
        let int = Type { kind: TypeKind::Int, ..Type::default() };
        let real = Type { kind: TypeKind::Real, ..Type::default() };
        let arg = |i: usize, t: &Type| e.a.get(i).map_or_else(|| "0".to_string(), |a| self.as_type(a, t, Ek::default()));
        match e.text.as_str() {
            "positionViewAtIndex" => format!("{{ let (dil_i, dil_m) = ({}, {}); cx.tree.list_position_view_at_index({it}, dil_i, Position::of(dil_m)); }}", arg(0, &int), arg(1, &int)),
            "positionViewAtBeginning" => format!("cx.tree.list_position_view_at_beginning({it})"),
            "positionViewAtEnd" => format!("cx.tree.list_position_view_at_end({it})"),
            "incrementCurrentIndex" => format!("cx.tree.list_increment_current_index({it})"),
            "decrementCurrentIndex" => format!("cx.tree.list_decrement_current_index({it})"),
            "forceLayout" => "cx.tree.request_layout()".to_string(),
            "itemAtIndex" => self.view_copy_named(el, &format!("{{ let dil_i = {}; cx.tree.list_view({it}).and_then(|dil_v| dil_v.item_at_index(dil_i)) }}", arg(0, &int))),
            "indexAt" => format!("{{ let (dil_x, dil_y) = ({}, {}); cx.tree.list_index_at({it}, (dil_x * (c.scale as f64)) as f32, (dil_y * (c.scale as f64)) as f32) }}", arg(0, &real), arg(1, &real)),
            other => self.todo(&format!("a view's {other}")),
        }
    }

    /// `ListView.section`, `previousSection` and `nextSection` of a copy: the label of its
    /// row, or of the one before or after; empty past either end.
    pub(super) fn view_section_read(&self, b: &Element, what: u8) -> String {
        let step = match what {
            b'p' => " - 1",
            b'n' => " + 1",
            _ => "",
        };
        let Some(label) = self.view_label_at(b, "dil_r") else { return self.todo("a section of this view") };
        format!("{{ let dil_r: i32 = {}i{step}; if dil_r >= 0 && dil_r < {} {{ {label} }} else {{ String::new() }} }}", self.copy_path(b), self.block_len(b))
    }

    fn path_method(&self, e: &Expr, el: &Element) -> String {
        let it = self.item(el);
        let int = Type { kind: TypeKind::Int, ..Type::default() };
        let real = Type { kind: TypeKind::Real, ..Type::default() };
        let arg = |i: usize, t: &Type| e.a.get(i).map_or_else(|| "0".to_string(), |a| self.as_type(a, t, Ek::default()));
        match e.text.as_str() {
            "positionViewAtIndex" => format!("{{ let (dil_i, dil_m) = ({}, {}); cx.tree.path_position_view_at_index({it}, dil_i, Position::of(dil_m)); }}", arg(0, &int), arg(1, &int)),
            "incrementCurrentIndex" => format!("cx.tree.path_increment_current_index({it})"),
            "itemAtIndex" => self.view_copy_named(el, &format!("{{ let dil_i = {}; cx.tree.path_view({it}).and_then(|dil_v| dil_v.item_at_index(dil_i)) }}", arg(0, &int))),
            "decrementCurrentIndex" => format!("cx.tree.path_decrement_current_index({it})"),
            "indexAt" => format!("{{ let (dil_x, dil_y) = ({}, {}); cx.tree.path_index_at({it}, (dil_x * (c.scale as f64)) as f32, (dil_y * (c.scale as f64)) as f32) }}", arg(0, &real), arg(1, &real)),
            other => self.todo(&format!("a PathView's {other}")),
        }
    }

    /// `PathView.onPath` and the path's attributes, as a copy reads them.
    pub(super) fn view_path_read(&self, b: &Element, what: u8, k: i32) -> String {
        let Some(v) = b.parent.map(|p| self.el(p)) else { return self.todo("a place on no path") };
        let (view, at) = (self.item(v), format!("{}i{}", self.copy_path(b), self.view_from(b)));
        if what == b'o' {
            return format!("cx.tree.path_view({view}).expect(\"a PathView\").on_path({at})");
        }
        format!("(cx.tree.path_view({view}).expect(\"a PathView\").attribute({at}, {k}) as f64)")
    }

    /// `ListView.delayRemove`, written and read, of the copy the code is running for.
    pub(super) fn view_delay_write(&self, b: &Element, value: &str) -> String {
        let view = b.parent.map_or_else(String::new, |p| self.item(self.el(p)));
        format!("{{ let dil_v = {value}; let dil_copy = u64::from({}owner); cx.tree.list_set_delay_remove({view}, dil_copy, dil_v); }}", self.copy_path(b))
    }

    pub(super) fn view_delay_read(&self, b: &Element) -> String {
        let view = b.parent.map_or_else(String::new, |p| self.item(self.el(p)));
        format!("cx.tree.list_delay_remove({view}, u64::from({}owner))", self.copy_path(b))
    }

    /// The call that has a block's view place its rows again.
    pub(super) fn view_copies_changed(&self, view: &Element) -> String {
        let how = match view.kind.as_str() {
            "PathView" => "path_copies_changed",
            k if super::table_views::is_table(k) => "table_copies_changed",
            _ => "list_copies_changed",
        };
        format!("cx.tree.{how}({});", self.item(view))
    }

    /// What is written of a view's block; the rest is refused by name.
    /// The view code of a block written in another, which is written as for one at the
    /// top: its copies, queue and owner are the outer copy's, and every method of it
    /// takes the outer copies' places.
    pub(super) fn nest_view(&self, b: &Element, code: String) -> String {
        if b.owning_repeat.is_none() {
            return code;
        }
        let n = b.repeat_index;
        let (sp, kp, ka, kf) = (self.block_scope(b), self.outer_params(b), self.outer_args(b), self.outer_first(b));
        // (a copy's handler: onReused, onPooled, onAdd, onCommit)
        let mut s = code.replace("(cx, c, up, k)", &format!("(cx, c, up{ka}, k)"));
        if let Some(sec) = self.view_section_block(b) {
            let m = sec.repeat_index;
            s = s.replace(&format!("self.rep{m}_new(cx, "), &format!("self.rep{m}_new(cx{ka}, "));
            s = s.replace(&format!("self.rep{m}_flush(cx, c, k, "), &format!("self.rep{m}_flush(cx, c{ka}, k, "));
            // the setter of its `section`
            let set = format!("self.rep{m}_set_");
            let mut from = 0;
            while let Some(at) = s[from..].find(&set).map(|i| i + from) {
                let Some(open) = s[at..].find("(k, ").map(|i| i + at) else { break };
                s.insert_str(open + 1, &kf);
                from = open + 1;
            }
            for member in [".", "["] {
                s = s.replace(&format!("self.rep{m}{member}"), &format!("{sp}rep{m}{member}"));
            }
        }
        for name in ["resize", "apply"] {
            s = s.replace(&format!("fn rep{n}_{name}(&mut self, cx: &mut Cx"), &format!("fn rep{n}_{name}(&mut self, cx: &mut Cx{kp}"));
        }
        s = s.replace(&format!("fn rep{n}_set_cell(&mut self, "), &format!("fn rep{n}_set_cell(&mut self{kp}, "));
        for name in [format!("view{n}"), format!("view{n}_data")] {
            s = s.replace(&format!("fn {name}(&mut self, cx: &mut Cx"), &format!("fn {name}(&mut self, cx: &mut Cx{kp}"));
            s = s.replace(&format!("self.{name}(cx, "), &format!("self.{name}(cx{ka}, "));
        }
        s = s.replace(&format!("self.rep{n}_new(cx, "), &format!("self.rep{n}_new(cx{ka}, "));
        for name in ["renumber", "set_cell", "row_changed"] {
            s = s.replace(&format!("self.rep{n}_{name}(k, "), &format!("self.rep{n}_{name}({kf}k, "));
        }
        s = s.replace(&format!("self.rep{n}_flush(cx, c, k, "), &format!("self.rep{n}_flush(cx, c{ka}, k, "));
        for member in [".", "[", "_n ", "_n;", "_n)", "_n,", "_from", "_q."] {
            s = s.replace(&format!("self.rep{n}{member}"), &format!("{sp}rep{n}{member}"));
        }
        s = s.replace("self.dirty.or_sparse", &format!("{sp}dirty.or_sparse"));
        s.replace("owner: self.owner,", &format!("owner: {sp}owner,"))
    }

    /// What takes a copy's number back to its view's row: over a range the number counts
    /// from the range's start.
    pub(super) fn view_from(&self, b: &Element) -> String {
        if b.model_kind == b'r' { format!(".wrapping_sub({}rep{}_from)", self.block_scope(b), b.repeat_index) } else { String::new() }
    }

    pub(super) fn view_gate(&self, b: &Element) {
        let Some(v) = b.parent.map(|p| self.el(p)) else { return };
        if self.table_block(b) {
            return self.table_gate(b);
        }
        if !is_view(&v.kind) && v.kind != "PathView" {
            self.todo(&format!("a {}", v.kind));
        }
        if b.view_section {
            if self.view_root(b).is_none() {
                self.todo("a section delegate of this shape");
            }
            return;
        }
        if !v.section_role.is_empty() && (!Self::block_follows(b) || self.view_label(b).is_none()) {
            self.todo("sections over this model or role");
        }
        if !matches!(b.model_kind, b'i' | b'r' | b'l' | b'v' | b'm') {
            self.todo("a view over this kind of model");
        }
        if v.children.iter().map(|&k| self.el(k)).filter(|k| k.repeat && !k.view_section).count() != 1 || self.view_root(b).is_none() {
            self.todo("a view's delegate of this shape");
        }
    }

    /// The handler of `ListView.onAdd` and the like on a view block's delegate.
    pub(super) fn view_handler(&self, b: &Element, which: &str) -> Option<i32> {
        self.view_root(b)?.handlers.iter().find(|h| h.kind == HandlerKind::ViewEvent && h.rt_field == which).map(|h| h.index)
    }

    /// The handler of a MasonryView's onEndReached, which its view asks for.
    pub(super) fn view_end_reached(v: &Element) -> Option<i32> {
        if v.instance_of.is_some() || v.kind != "MasonryView" {
            return None;
        }
        v.handlers.iter().find(|h| h.kind == HandlerKind::Signal && h.rt_field == "on_end_reached" && !h.own_signal && h.signal_global.is_none()).map(|h| h.index)
    }

    /// onPooled runs as the copy is set aside, which a new count or a model's notice does
    /// too: what tells the view those then needs the frame's context.
    pub(super) fn view_needs_ctx(&self, b: &Element) -> bool {
        b.in_view && (self.view_handler(b, "onPooled").is_some() || self.table_block(b) && (!self.table_signals(b).is_empty() || self.table_commit(b).is_some()))
    }

    /// What the generated build() runs after its recompute: onAdd and onRemove for what it
    /// changed.
    pub(super) fn view_events(&self, blocks: &[&Element]) -> String {
        let mut o = String::new();
        for b in blocks.iter().filter(|b| b.in_view) {
            if self.view_handler(b, "onAdd").is_some() || self.view_handler(b, "onRemove").is_some() {
                let view = b.parent.map_or_else(String::new, |p| self.item(self.el(p)));
                let around = self.blocks_around(b);
                for &m in &around {
                    if let Some(x) = blocks.iter().find(|x| x.repeat_index == m) {
                        let _ = writeln!(o, "        for k{m} in 0..{}.len() {{", self.vec_path(x));
                    }
                }
                let closing = "        }\n".repeat(around.len());
                let _ = writeln!(o, "        {{\n            let dil_view = {view};\n            if rdil_ui::listview::run_events(cx, &mut |cx, f, args| {{ self.dispatch(cx, c, f, args, &mut NoUp); }}, dil_view) {{\n                self.update(cx, c, up);\n            }}\n        }}");
                o.push_str(&closing);
            }
        }
        o
    }

    /// The view of block `b` reuses its copies: reuseItems written, and not as false.
    fn view_reuses(&self, b: &Element) -> bool {
        let Some(v) = b.parent.map(|p| self.el(p)) else { return false };
        v.props.iter().any(|a| a.name == "reuseItems" && a.value.as_deref().is_none_or(|x| !(x.kind == ExprKind::BoolLit && !x.bval)))
    }

    /// The copies of block `b` may be set aside for reuse: a view's or a table's.
    pub(super) fn copies_wait(&self, b: &Element) -> bool {
        b.in_view && self.view_reuses(b) && !b.view_section
    }

    /// The section delegate's block, in the view that holds block `b`.
    fn view_section_block(&self, b: &Element) -> Option<&'a Element> {
        let v = self.el(b.parent?);
        v.children.iter().map(|&k| self.el(k)).find(|k| k.view_section)
    }

    /// The label of row `*row`'s section (dilc's section_label_def).
    fn view_label(&self, b: &Element) -> Option<String> {
        self.view_label_at(b, "*row")
    }

    /// ...of the row the text row names.
    fn view_label_at(&self, b: &Element, row: &str) -> Option<String> {
        let v = self.el(b.parent?);
        if v.section_role.is_empty() || !Self::block_follows(b) || b.row_type.kind != TypeKind::Struct {
            return None;
        }
        let st = b.row_type.st.map(|id| crate::sema::declare::struct_decl(self.f, id))?;
        let fd = st.fields.iter().find(|f| f.name == v.section_role)?;
        let value = format!("{}.{}", self.block_row(b, row), self.field_name(&fd.cxx));
        let text = match fd.ty.kind {
            TypeKind::String => value,
            TypeKind::Int => format!("{value}.to_string()"),
            TypeKind::Enum => format!("{value}.name().to_string()"),
            _ => return None,
        };
        // section.criteria: FirstCharacter
        Some(if v.section_first { format!("{text}.chars().take(1).collect::<String>()") } else { text })
    }

    /// The one element a copy of a view's block puts in the view.
    /// The copy's member holding the delegate's item: of an instance, its root.
    pub(super) fn view_root_field(&self, root: &Element) -> String {
        if root.instance_of.is_some() { format!("{}_root", self.var(root)) } else { self.var(root) }
    }

    pub(super) fn view_root(&self, b: &Element) -> Option<&'a Element> {
        let mut own = b.children.iter().map(|&k| self.el(k)).filter(|e| !e.pseudo && !e.is_handler && e.attached_as.is_empty());
        // (an element, or an instance: a repeated block holds one)
        let root = own.next().filter(|e| !e.repeat);
        root.filter(|_| own.next().is_none())
    }

    /// The count a view over a number was last given, kept beside the block.
    pub(super) fn view_members(&self, b: &Element) -> String {
        let mut o = String::new();
        if !b.in_view {
            return o;
        }
        let n = b.repeat_index;
        if !Self::block_follows(b) {
            let _ = writeln!(o, "    /// how many rows the view was last told\n    rep{n}_n: i32,");
        }
        if b.model_kind == b'r' {
            let _ = writeln!(o, "    /// the number of the view's first row\n    rep{n}_from: i32,");
        }
        o
    }

    pub(super) fn view_inits(&self, b: &Element) -> String {
        let mut o = String::new();
        if !b.in_view {
            return o;
        }
        let n = b.repeat_index;
        if !Self::block_follows(b) {
            let _ = writeln!(o, "            rep{n}_n: 0,");
        }
        if b.model_kind == b'r' {
            let _ = writeln!(o, "            rep{n}_from: 0,");
        }
        o
    }

    /// The view told whom to ask, and the dispatcher it is told through: no copy is made
    /// by what tells it a count or a notice, only dropped, renumbered or told.
    fn view_tell(&self, b: &Element, call: &str) -> String {
        let n = b.repeat_index;
        let view = b.parent.map_or_else(String::new, |p| self.item(self.el(p)));
        let mut flags = String::new();
        if self.view_reuses(b) {
            flags.push_str(" dil_dg.pools = true;");
        }
        if self.dm_persists(b).is_some() {
            flags.push_str(" dil_dg.persisted = true;");
        }
        if self.view_handler(b, "onAdd").is_some() {
            flags.push_str(" dil_dg.added = true;");
        }
        if self.view_handler(b, "onRemove").is_some() {
            flags.push_str(" dil_dg.removing = true;");
        }
        let v = b.parent.map(|p| self.el(p));
        if v.and_then(|v| Self::view_end_reached(v)).is_some() {
            flags.push_str(" dil_dg.end_reached = true;");
        }
        if v.is_some_and(|v| !v.section_role.is_empty()) && self.view_section_block(b).is_some() {
            flags.push_str(" dil_dg.sections = true;");
        }
        let answer = if self.view_needs_ctx(b) {
            format!("if matches!(**call, ViewCall::Pooled {{ .. }}) {{\n                    self.view{n}(cx, c, &mut NoUp, call);\n                }} else {{\n                    self.view{n}_data(cx, call);\n                }}")
        } else {
            format!("self.view{n}_data(cx, call);")
        };
        let path = v.is_some_and(|v| v.kind == "PathView");
        let (module, holder) = if path { ("pathview", "path_view_mut") } else { ("listview", "list_view_mut") };
        if path && b.path_place_slot >= 0 {
            flags.push_str(" dil_dg.placed = true;");
        }
        let call = call.replace("rdil_ui::listview::", &format!("rdil_ui::{module}::"));
        format!(
            "        let dil_view = {view};\n        {{ let dil_dg = &mut cx.tree.{holder}(dil_view).expect(\"a view\").delegate; dil_dg.fire = Some(Fire {{ owner: self.owner, index: {fire} }});{flags} }}\n        let dil_d = &mut |cx: &mut Cx, _: Fire, args: &mut Args| {{\n            if let Args::View(call) = args {{\n                {answer}\n            }}\n        }};\n        {call}\n",
            fire = VIEW_FIRE + n as u32
        )
    }

    /// A view's block over a number: the view counts the rows.
    pub(super) fn view_resize(&self, o: &mut String, b: &Element) {
        if self.table_block(b) {
            return self.table_resize(o, b);
        }
        let n = b.repeat_index;
        let ctx = if self.view_needs_ctx(b) { ", c: &Ctx" } else { "" };
        let tell = self.view_tell(b, "rdil_ui::listview::set_count(cx, dil_d, dil_view, n);");
        // (a range that moved renumbers the copies there are)
        let numbered = if b.model_kind == b'r' {
            format!("        if from != self.rep{n}_from {{\n            let dil_by = from.wrapping_sub(self.rep{n}_from);\n            self.rep{n}_from = from;\n            for k in 0..self.rep{n}.len() {{\n                self.rep{n}_renumber(k, self.rep{n}[k].i.wrapping_add(dil_by));\n            }}\n        }}\n")
        } else {
            "        let _ = from;\n".to_string()
        };
        let _ = writeln!(o, "\n    fn rep{n}_resize(&mut self, cx: &mut Cx{ctx}, n: i32, from: i32) {{\n{numbered}        self.rep{n}_n = n.max(0);\n{tell}    }}");
    }

    /// ...over a model or a list: the view decides which rows have copies, and hears what
    /// changed.
    pub(super) fn view_apply(&self, o: &mut String, b: &Element, g: &str) {
        if self.table_block(b) {
            return self.table_apply(o, b, g);
        }
        let n = b.repeat_index;
        let rows = self.block_len(b);
        let ctx = if self.view_needs_ctx(b) { ", c: &Ctx" } else { "" };
        let tell = self.view_tell(b, "rdil_ui::listview::model_ops(cx, dil_d, dil_view, &ops, rows);");
        let _ = writeln!(o, "\n    /// What block {n}'s model said, handed to its view.\n    fn rep{n}_apply(&mut self, cx: &mut Cx{ctx}) {{\n        let ops = self.rep{n}_q.take();\n        let rows = {rows};\n{tell}        self.dirty.or_sparse({g}::MASKS[{g}::S_rep{n}_count_]);\n    }}");
    }

    /// For a new copy of block `b`, at `k`: the components it holds are told where they
    /// are, before it is first computed.
    pub(super) fn view_sync(&self, b: &Element, info: &Info) -> String {
        let n = b.repeat_index;
        let Some(top) = self.comp_of(info).root.map(|r| self.item(self.el(r))) else { return String::new() };
        let Some(item) = self.view_root(b).map(|r| self.view_root_field(r)) else { return String::new() };
        self.copy_instances(info)
            .iter()
            .filter(|e| e.owning_repeat.is_some_and(|o| self.el(o).repeat_index == n))
            .map(|e| format!("            {{\n                let dil_hidden = self.st.hidden_in || !cx.tree.n({top}).visible || !cx.tree.n(self.rep{n}[k].{item}).visible;\n                {};\n            }}\n", self.ask_kid(e, &format!("{}[k].", self.vec_path(b)), "Sync(dil_hidden)", "up")))
            .collect()
    }

    /// What the view of block `b` asks (dilc's dil_view<N>_make_ and the rest).
    pub(super) fn view_calls(&self, o: &mut String, b: &Element, g: &str, info: &Info) {
        if self.table_block(b) {
            return self.table_calls(o, b, g, info);
        }
        let n = b.repeat_index;
        let Some(root) = self.view_root(b) else { return };
        let root = self.view_root_field(root);
        let count = if Self::block_follows(b) { self.block_len(b) } else { format!("self.rep{n}_n") };
        let changed = if Self::block_follows(b) {
            format!("            ViewCall::Changed {{ copy, fields }} => {{\n                if let Some(k) = self.rep{n}.iter().position(|r| u64::from(r.owner) == *copy) {{\n                    self.rep{n}_row_changed(k, *fields);\n                }}\n            }}\n")
        } else {
            String::new()
        };
        // a copy taken back from the pool shows another row: computed again, now
        let on_reused = self.view_handler(b, "onReused").map_or_else(String::new, |h| format!("                self.h{h}(cx, c, up, k);\n"));
        // ...and those that need the handler's context
        let mut events = String::new();
        for (call, which) in [("Pooled", "onPooled"), ("Added", "onAdd"), ("Removing", "onRemove")] {
            if let Some(h) = self.view_handler(b, which) {
                let _ = writeln!(events, "        if let ViewCall::{call} {{ copy }} = call {{\n            if let Some(k) = self.rep{n}.iter().position(|r| u64::from(r.owner) == *copy) {{\n                self.h{h}(cx, c, up, k);\n            }}\n            return;\n        }}");
            }
        }
        if let Some(h) = b.parent.and_then(|p| Self::view_end_reached(self.el(p))) {
            let _ = writeln!(events, "        if matches!(call, ViewCall::EndReached) {{\n            self.h{h}(cx, c, up{});\n            return;\n        }}", self.outer_args(b));
        }
        if let Some(slot) = usize::try_from(b.path_place_slot).ok().and_then(|i| info.slots.get(i)) {
            let id = self.slot_id(slot, info);
            let _ = writeln!(events, "        if let ViewCall::Placed {{ copy }} = call {{\n            if let Some(k) = self.rep{n}.iter().position(|r| u64::from(r.owner) == *copy) {{\n                self.rep{n}[k].dirty.or_sparse({g}::MASKS[{g}::{id}]);\n                for level in 0..={g}::PASSES {{\n                    self.rep{n}_flush(cx, c, k, level, up);\n                }}\n            }}\n            return;\n        }}");
        }
        let synced = self.view_sync(b, info);
        let up = self.cur_name.borrow().clone();
        let at = |row: &str| if b.model_kind == b'r' { format!("self.rep{n}_from.wrapping_add({row})") } else { row.to_string() };
        let (made_at, shown_at) = (at("*row"), at("*row"));
        let reused = if self.view_reuses(b) {
            let told = if Self::block_follows(b) { format!("                self.rep{n}_row_changed(k, ALL_FIELDS);\n") } else { String::new() };
            format!("        if let ViewCall::Reused {{ copy, row }} = call {{\n            if let Some(k) = self.rep{n}.iter().position(|r| u64::from(r.owner) == *copy) {{\n                self.rep{n}_renumber(k, {shown_at});\n{told}{on_reused}                for level in 0..={g}::PASSES {{\n                    self.rep{n}_flush(cx, c, k, level, up);\n                }}\n            }}\n            return;\n        }}\n")
        } else {
            String::new()
        };
        let persisted = self.dm_persists(b).map_or_else(String::new, |dm| {
            let m = format!("self.{}", self.var(dm));
            format!("            ViewCall::Persisted {{ row, out_kept }} => {{\n                *out_kept = groupmodel::groups(cx, {m}).is_some_and(|g| (g.groups_at(g.filter_group(), *row) >> 31) & 1 != 0);\n            }}\n")
        });
        let changed = format!("{changed}{persisted}");
        // the section delegate's copies are the view's too
        let (mut section_make, mut section_data) = (String::new(), String::new());
        if let Some(sec) = self.view_section_block(b).filter(|_| self.view_label(b).is_some())
            && let Some(sroot) = self.view_root(sec)
        {
            let m = sec.repeat_index;
            let label = self.view_label(b).unwrap_or_default();
            let setter = sroot.block_props.iter().find(|p| p.name == "section" && p.slot >= 0).map(|p| self.prop_field(&p.name).trim_start_matches("r#").to_string());
            let given = setter.as_ref().map_or_else(String::new, |f| format!("            self.rep{m}_set_{f}(k, text.clone());\n"));
            let retold = setter.as_ref().map_or_else(String::new, |f| format!("                    self.rep{m}_set_{f}(k, text.clone());\n"));
            let sroot = self.view_root_field(sroot);
            section_make = format!("        if let ViewCall::MakeSection {{ text, out }} = call {{\n            self.rep{m}_new(cx, -1);\n            let k = self.rep{m}.len() - 1;\n{given}            let _ = &text;\n            for level in 0..={g}::PASSES {{\n                self.rep{m}_flush(cx, c, k, level, up);\n            }}\n            *out = Some((u64::from(self.rep{m}[k].owner), self.rep{m}[k].{sroot}));\n            return;\n        }}\n");
            section_data = format!("            ViewCall::Section {{ row, out_text }} => *out_text = {label},\n            ViewCall::DropSection {{ copy }} => {{\n                if let Some(k) = self.rep{m}.iter().position(|r| u64::from(r.owner) == *copy) {{\n                    let r = self.rep{m}.remove(k);\n                    Self::rep{m}_drop(cx, r);\n                }}\n            }}\n            ViewCall::SectionText {{ copy, text }} => {{\n                if let Some(k) = self.rep{m}.iter().position(|r| u64::from(r.owner) == *copy) {{\n{retold}                    let _ = (k, &text);\n                }}\n            }}\n");
        }
        let _ = writeln!(
            o,
            "\n    /// What block {n}'s view asks: a copy for a row, computed once, so it can be measured.\n    #[allow(unused_variables)]\n    fn view{n}(&mut self, cx: &mut Cx, c: &Ctx, up: &mut dyn {up}Up, call: &mut ViewCall) {{\n        if let ViewCall::Make {{ row, out }} = call {{\n            self.rep{n}_new(cx, {made_at});\n            let k = self.rep{n}.len() - 1;\n{synced}            for level in 0..={g}::PASSES {{\n                self.rep{n}_flush(cx, c, k, level, up);\n            }}\n            *out = Some((u64::from(self.rep{n}[k].owner), self.rep{n}[k].{root}));\n            return;\n        }}\n{reused}{events}{section_make}        self.view{n}_data(cx, call);\n    }}"
        );
        let _ = writeln!(
            o,
            "\n    /// ...and what needs no frame's context.\n    fn view{n}_data(&mut self, cx: &mut Cx, call: &mut ViewCall) {{\n        match call {{\n            ViewCall::Count {{ out_rows }} => *out_rows = {count},\n            ViewCall::Drop {{ copy }} => {{\n                if let Some(k) = self.rep{n}.iter().position(|r| u64::from(r.owner) == *copy) {{\n                    let r = self.rep{n}.remove(k);\n                    Self::rep{n}_drop(cx, r);\n                }}\n            }}\n            ViewCall::Index {{ copy, row }} => {{\n                if let Some(k) = self.rep{n}.iter().position(|r| u64::from(r.owner) == *copy) {{\n                    self.rep{n}_renumber(k, {shown_at});\n                }}\n            }}\n{changed}{section_data}            _ => {{}}\n        }}\n    }}"
        );
    }
}
