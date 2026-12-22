//! Tables, trees and SortFilterModel (dil_sema.cpp 13419..13859): table_block(),
//! table_cell_read(), table_state_read(), tree_node_read(), table_links(), tree_rows(),
//! assignment_named(), sort_filter(), sortable().

use super::declare::struct_decl;
use super::did_you_mean::did_you_mean;
use super::elements::table_kind;
use super::env::Env;
use super::info::Slot;
use super::lookup::find_id;
use super::members::{comp_func, comp_prop};
use super::methods::find_func;
use super::run::Sema;
use crate::ast::*;
use crate::parser::type_name;

/// The index of the first assignment of that name on `e`.
pub fn assignment_named(e: &Element, name: &str) -> Option<usize> {
    e.props.iter().position(|a| a.name == name)
}

pub fn sortable(t: &Type) -> bool {
    matches!(t.kind, TypeKind::Int | TypeKind::Real | TypeKind::Bool | TypeKind::String | TypeKind::Enum)
}

impl Sema<'_> {
    /// The block of the table a delegate is in, or None.
    pub fn table_block(&self, f: &File, at: Option<ElemId>) -> Option<ElemId> {
        let mut r = at.and_then(|x| f.elem(x).owning_repeat);
        while let Some(x) = r {
            let re = f.elem(x);
            if re.in_view {
                return re.parent.filter(|&p| table_kind(&f.elem(p).kind)).map(|_| x);
            }
            r = re.owning_repeat;
        }
        None
    }

    /// `row`, `column` and `display` in a table's delegate.
    pub fn table_cell_read(&mut self, f: &mut File, e: &mut Expr, blk: ElemId, env: &mut Env) -> Type {
        let what = match e.text.as_str() {
            "row" => b'r',
            "column" => b'c',
            _ => b'd',
        };
        let b = f.elem(blk);
        if what == b'd' && b.table_cells && b.row_type.kind == TypeKind::Struct {
            let first = b.row_type.st.and_then(|st| struct_decl(f, st).fields.first().map(|x| x.name.clone())).unwrap_or_else(|| "value".into());
            self.d.error(e.loc, format!("a cell of {} is read by its fields, as in model.{first}; display is a single value's text", b.row_type.name));
            e.ty = Type::default();
            return e.ty.clone();
        }
        if let Some(at) = env.slot
            && env.info
        {
            if f.elem(blk).cell_slot < 0 {
                let slots = self.info_slots();
                let index = slots.len() as i32;
                slots.push(Slot { index, is_row: true, row_field: -3, elem: Some(blk), ..Slot::default() });
                f.elem_mut(blk).cell_slot = index;
            }
            let cs = f.elem(blk).cell_slot;
            self.slot_mut(at).deps.push(cs);
            if what == b'd' {
                let ris = f.elem(blk).repeat_index_slot;
                if ris >= 0 {
                    self.slot_mut(at).deps.push(ris);
                }
                if matches!(f.elem(blk).model_kind, b'm' | b'l' | b'v') {
                    let rs = self.row_slot(f, blk, -1);
                    self.slot_mut(at).deps.push(rs);
                }
            }
        }
        e.kind = ExprKind::Ident;
        e.a.clear();
        e.r#ref = Ref::TableCell;
        e.ref_elem = Some(blk);
        e.ref_what = what;
        // `display` is the cell as text, which a list, a map, a struct or a handle has none
        // of: the C++ said so (no dil::append for it) where dilc said nothing. Once per
        // table, where it is first read.
        if what == b'd' && !f.elem(blk).table_display_read {
            f.elem_mut(blk).table_display_read = true;
            let b = f.elem(blk);
            let rt = &b.row_type;
            if !b.table_cells
                && rt.kind == TypeKind::Struct
                && let (Some(st), Some(p)) = (rt.st, b.parent)
            {
                for n in &f.elem(p).table_column_names {
                    for fd in &struct_decl(f, st).fields {
                        let fk = fd.ty.kind;
                        if fd.name == *n && !matches!(fk, TypeKind::Int | TypeKind::Real | TypeKind::Bool | TypeKind::String | TypeKind::Color | TypeKind::Enum | TypeKind::Unknown | TypeKind::Named) {
                            self.d.error(
                                e.loc,
                                format!("`display` cannot show the column '{n}' as text: it is a {}; read the row's field in the delegate instead, or leave the column out", type_name(&fd.ty)),
                            );
                        }
                    }
                }
            }
        }
        e.ty = Type::of(if what == b'd' { TypeKind::String } else { TypeKind::Int });
        e.ty.clone()
    }

    /// `column`, read for the cell a state read is about.
    fn which_cell(&mut self, f: &mut File, e: &Expr, blk: ElemId, env: &mut Env) {
        let mut col = Expr::new(ExprKind::Ident, e.loc);
        col.text = "column".into();
        self.table_cell_read(f, &mut col, blk, env);
    }

    /// `selected`, `current`, `editing` and `alternate` in a table's delegate: what the view
    /// holds about this cell. They follow the view's selectionRevision, which any change to
    /// the selection, the current cell, the cell being edited or alternatingRows moves.
    pub fn table_state_read(&mut self, f: &mut File, e: &mut Expr, blk: ElemId, env: &mut Env) -> Type {
        let what = match e.text.as_str() {
            "selected" => b'S',
            "current" => b'U',
            "editing" => b'G',
            _ => b'A',
        };
        // Which cell it is.
        self.which_cell(f, e, blk, env);
        if let Some(p) = f.elem(blk).parent {
            let mut probe = Expr::new(ExprKind::Member, e.loc);
            probe.text = "selectionRevision".into();
            self.read_element(f, &mut probe, p, "selectionRevision", env);
        }
        e.kind = ExprKind::Ident;
        e.a.clear();
        e.r#ref = Ref::TableCell;
        e.ref_elem = Some(blk);
        e.ref_what = what;
        e.ty = Type::of(TypeKind::Bool);
        e.ty.clone()
    }

    /// `depth`, `expanded`, `hasChildren` and `isTreeNode` in a TreeView's delegate.
    pub fn tree_node_read(&mut self, f: &mut File, e: &mut Expr, blk: ElemId, env: &mut Env) -> Type {
        let what = match e.text.as_str() {
            "depth" => b'D',
            "expanded" => b'E',
            "hasChildren" => b'H',
            _ => b'T',
        };
        if let Some(at) = env.slot
            && env.info
        {
            let ris = f.elem(blk).repeat_index_slot;
            if ris >= 0 {
                self.slot_mut(at).deps.push(ris);
            }
            let rs = self.row_slot(f, blk, -1);
            self.slot_mut(at).deps.push(rs);
        }
        if what == b'T' {
            // The tree's column is the first.
            self.which_cell(f, e, blk, env);
        }
        e.kind = ExprKind::Ident;
        e.a.clear();
        e.r#ref = Ref::TableCell;
        e.ref_elem = Some(blk);
        e.ref_what = what;
        e.ty = Type::of(if what == b'D' { TypeKind::Int } else { TypeKind::Bool });
        e.ty.clone()
    }

    /// A table's syncView and providers, once its elements are known.
    pub fn table_links(&mut self, f: &mut File, c: CompId, e: ElemId) {
        let ci = c.idx();
        let el = f.elem(e);
        if !el.sync_name.is_empty() {
            let (sn, sloc) = (el.sync_name.clone(), el.sync_loc);
            let t = find_id(f, self.info(), &sn, Some(e));
            match t {
                Some(t) if f.elem(t).instance_of.is_none() && table_kind(&f.elem(t).kind) => {
                    if t == e {
                        self.d.error(sloc, "a view cannot follow itself");
                    } else if f.elem(t).owning_repeat != f.elem(e).owning_repeat {
                        self.d.error(sloc, format!("'{sn}' is in another block; a view follows one written beside it"));
                    } else {
                        f.elem_mut(e).sync_target = Some(t);
                    }
                }
                _ => self.d.error(sloc, format!("'syncView' names a TableView or a header view; '{sn}' is not one")),
            }
        }
        let el = f.elem(e);
        let header = el.kind == "HorizontalHeaderView" || el.kind == "VerticalHeaderView";
        if header && el.table_columns_given {
            self.d.error(el.table_columns_loc, format!("a {}'s columns are its model's; 'columns' is a TableView's", el.kind));
        }
        for col in [true, false] {
            let el = f.elem(e);
            let n = if col { el.col_provider_name.clone() } else { el.row_provider_name.clone() };
            if n.is_empty() {
                continue;
            }
            let loc = if col { el.col_provider_loc } else { el.row_provider_loc };
            if header && el.sync_target.is_some() {
                self.d.error(loc, format!("a {} with a syncView takes its sizes from it", el.kind));
                continue;
            }
            let what = if col { "column" } else { "row" };
            match find_func(&f.components[ci], &n) {
                None => self.d.error(loc, format!("'{n}' is not a function of this component; a provider is one, as in function {n}({what}: int) -> real")),
                Some(fi) => {
                    let fd = &f.components[ci].funcs[fi];
                    if fd.params.len() != 1 || fd.params[0].ty.kind != TypeKind::Int || (fd.ret.kind != TypeKind::Real && fd.ret.kind != TypeKind::Int) {
                        let size = if col { "width" } else { "height" };
                        self.d.error(loc, format!("'{n}' gives a {what}'s {size}: it takes one, as in function {n}({what}: int) -> real"));
                    } else if col {
                        f.elem_mut(e).col_provider = Some(comp_func(c, fi));
                    } else {
                        f.elem_mut(e).row_provider = Some(comp_func(c, fi));
                    }
                }
            }
        }

        // The `TableView.editDelegate` its delegate wrote, found where lower_edit_delegates()
        // left it.
        let blk = f.elem(e).children.iter().rev().copied().find(|&ch| f.elem(ch).in_view);
        if let Some(blk) = blk
            && let Some(&root) = f.elem(blk).children.first()
        {
            fn find(f: &File, x: ElemId, eds: &mut Vec<ElemId>) {
                for &ch in &f.elem(x).children {
                    if !f.elem(ch).in_view {
                        if f.elem(ch).edit_delegate {
                            eds.push(ch);
                        }
                        find(f, ch, eds);
                    }
                }
            }
            let mut eds = Vec::new();
            find(f, root, &mut eds);
            let kind = f.elem(e).kind.clone();
            for (i, &ed) in eds.iter().enumerate() {
                if header {
                    self.d.error(f.elem(ed).loc, format!("a {kind} has no editor; its titles are not edited"));
                    f.elem_mut(ed).edit_delegate = false;
                } else if i > 0 {
                    self.d.error(f.elem(ed).loc, "a delegate has one TableView.editDelegate");
                    f.elem_mut(ed).edit_delegate = false;
                } else {
                    f.elem_mut(blk).edit_elem = Some(ed);
                }
            }
        }
    }

    /// A TreeView's tree: a tree<T>, or a list property of a struct with a field that is a
    /// list of itself -- its children.
    pub fn tree_rows(&mut self, f: &mut File, c: CompId, tr: ElemId) {
        if f.elem(tr).sf_state == 2 {
            return;
        }
        f.elem_mut(tr).sf_state = 2;
        let Some(mi) = assignment_named(f.elem(tr), "model") else { return };
        let Some(mut v) = f.elem_mut(tr).props[mi].value.take() else { return };
        let parent = f.elem(tr).parent;
        let sink = self.scratch.sink();
        let mut env = Env { comp: Some(c), info: true, elem: parent, slot: Some(sink), ..Env::default() };
        let t = self.check(f, &mut v, &mut env, Type::default());
        let (vref, vpi, vloc) = (v.r#ref, v.prop_index, v.loc);
        f.elem_mut(tr).props[mi].value = Some(v);
        if t.kind == TypeKind::Tree
            && let Some(el) = t.elem.as_deref()
        {
            f.elem_mut(tr).sf_row = el.clone();
        } else if t.kind == TypeKind::List
            && let Some(el) = t.elem.as_deref()
            && el.kind == TypeKind::Struct
            && let Some(st) = el.st
            && vref == Ref::Prop
            && vpi >= 0
        {
            let sd = struct_decl(f, st);
            let found = sd.fields.iter().position(|x| x.ty.kind == TypeKind::List && x.ty.elem.as_deref().is_some_and(|y| y.kind == TypeKind::Struct && y.name == sd.name));
            let n = sd.name.clone();
            let el = el.clone();
            if let Some(i) = found {
                f.elem_mut(tr).tree_children_field = i as i32;
            }
            if f.elem(tr).tree_children_field < 0 {
                self.d.error(vloc, format!("a TreeView's list is of a struct whose children are a list of itself, as in struct {n} {{ name: string, children: list<{n}> }}; {n} has no such field"));
            } else {
                let x = f.elem_mut(tr);
                x.sf_row = el.clone();
                x.sf_list = Some(comp_prop(c, vpi as usize));
            }
        } else if t.kind == TypeKind::List && t.elem.as_deref().is_some_and(|y| y.kind == TypeKind::Struct) {
            self.d.error(vloc, "a TreeView's list is a property of this component, which it follows as it changes");
        } else if t.kind != TypeKind::Unknown {
            self.d.error(vloc, format!("a TreeView's model is a tree<T>, or a list of a struct whose children are a list of itself; not {}", type_name(&t)));
        }
        let deps = self.scratch.take_sink(sink).deps;
        let s0 = f.elem(tr).sf_slot[0] as usize;
        self.info_mut().slots[s0].deps = deps;

        // expandKey: a field of the node's struct that says what it is.
        let tv = self.info().elements.iter().rev().copied().find(|&x| f.elem(x).tree_rows == Some(tr)); // the TreeView these are the rows of
        let row = f.elem(tr).sf_row.clone();
        if let Some(tv) = tv
            && row.kind == TypeKind::Struct
            && let Some(st) = row.st
            && let Some(ki) = assignment_named(f.elem(tv), "expandKey")
        {
            // Read from the value written: this runs before the element's assignments are
            // checked (sequence_assignment() fills `literal` later), so `literal` is still
            // empty here.
            let key = &f.elem(tv).props[ki];
            let lit = if !key.literal.is_empty() {
                key.literal.clone()
            } else {
                match key.value.as_deref() {
                    Some(v) if v.kind == ExprKind::StringLit && v.op.is_empty() => v.text.clone(),
                    _ => String::new(),
                }
            };
            if !lit.is_empty() {
                let sd = struct_decl(f, st);
                match sd.fields.iter().rev().find(|x| x.name == lit) {
                    None => {
                        let names: Vec<String> = sd.fields.iter().map(|x| x.name.clone()).collect();
                        let m = format!("'{lit}' is not a field of {}; expandKey names one that says which node is which{}", sd.name, did_you_mean(&lit, &names));
                        self.d.error(key.loc, m);
                    }
                    Some(fd) if !matches!(fd.ty.kind, TypeKind::String | TypeKind::Int | TypeKind::Bool | TypeKind::Enum) => {
                        self.d.error(key.loc, format!("expandKey names a string, int, bool or enum field; '{lit}' is {}", type_name(&fd.ty)));
                    }
                    _ => {}
                }
            }
        }
    }

    /// A SortFilterModel's model, sortBy, ascending and filter, checked once, before anything
    /// reads it -- another SortFilterModel included.
    pub fn sort_filter(&mut self, f: &mut File, c: CompId, sf: ElemId) {
        let ci = c.idx();
        if f.elem(sf).sf_state == 2 {
            return;
        }
        if f.elem(sf).sf_state == 1 {
            self.d.error(f.elem(sf).loc, format!("'{}' is its own model, through another SortFilterModel", f.elem(sf).id));
            return;
        }
        f.elem_mut(sf).sf_state = 1;
        let (mut model, mut sort, mut asc, mut filt, mut aware) = (None, None, None, None, None);
        for (i, a) in f.elem(sf).props.iter().enumerate() {
            match a.name.as_str() {
                "model" => model = Some(i),
                "sortBy" => sort = Some(i),
                "ascending" => asc = Some(i),
                "filter" => filt = Some(i),
                "sortLocaleAware" => aware = Some(i),
                _ => self.d.error(a.loc, format!("a SortFilterModel takes model, sortBy, ascending, sortLocaleAware and filter; not '{}'", a.name)),
            }
        }
        for hd in &f.elem(sf).handlers {
            self.d.error(hd.loc, "a SortFilterModel has no handlers");
        }

        let parent = f.elem(sf).parent;
        let mut env = Env { comp: Some(c), info: true, elem: parent, ..Env::default() };

        match model.filter(|&i| f.elem(sf).props[i].value.is_some()) {
            None => self.d.error(f.elem(sf).loc, "a SortFilterModel needs a model: a model<T>, a ListModel, a list property or another SortFilterModel"),
            Some(mi) => {
                let sink = self.scratch.sink();
                env.slot = Some(sink);
                let mut v = f.elem_mut(sf).props[mi].value.take().expect("checked");
                let t = self.check(f, &mut v, &mut env, Type::default());
                let (vref, vpi, vloc) = (v.r#ref, v.prop_index, v.loc);
                f.elem_mut(sf).props[mi].value = Some(v);
                if t.kind == TypeKind::Model
                    && let Some(el) = t.elem.as_deref()
                {
                    f.elem_mut(sf).sf_row = el.clone();
                } else if t.kind == TypeKind::List
                    && let Some(el) = t.elem.as_deref()
                    && vref == Ref::Prop
                    && vpi >= 0
                {
                    // A list property, followed exactly, as a block follows one.
                    f.components[ci].props[vpi as usize].as_model = true;
                    let x = f.elem_mut(sf);
                    x.sf_list = Some(comp_prop(c, vpi as usize));
                    x.sf_row = el.clone();
                } else if t.kind != TypeKind::Unknown {
                    self.d.error(vloc, format!("a SortFilterModel's model is a model<T>, a ListModel, a list property or another SortFilterModel, not {}", type_name(&t)));
                }
                let deps = self.scratch.take_sink(sink).deps;
                let s0 = f.elem(sf).sf_slot[0] as usize;
                self.info_mut().slots[s0].deps = deps;
            }
        }

        let st = f.elem(sf).sf_row.st.filter(|_| f.elem(sf).sf_row.kind == TypeKind::Struct);
        let sink = self.scratch.sink();
        env.slot = Some(sink);
        if let Some(si) = sort
            && let Some(mut v) = f.elem_mut(sf).props[si].value.take()
        {
            let t = self.check(f, &mut v, &mut env, Type::of(TypeKind::String));
            self.require_assignable(f, &t, &Type::of(TypeKind::String), v.loc, "'sortBy'");
            match st {
                None => self.d.error(v.loc, "sortBy names a field of the rows, and these rows have none"),
                Some(st) if v.kind == ExprKind::StringLit => {
                    let n = v.text.clone();
                    f.elem_mut(sf).sf_key = -1;
                    if !n.is_empty() {
                        let sd = struct_decl(f, st);
                        let key = sd.fields.iter().rposition(|x| x.name == n);
                        match key {
                            None => self.d.error(v.loc, format!("'{n}' is not a field of {}", sd.name)),
                            Some(k) if !sortable(&sd.fields[k].ty) => self.d.error(
                                v.loc,
                                format!("'{n}' is {}, which does not sort; sort by a number, a string, a bool or an enum", type_name(&sd.fields[k].ty)),
                            ),
                            _ => {}
                        }
                        f.elem_mut(sf).sf_key = key.map_or(-1, |k| k as i32);
                    }
                }
                Some(_) => f.elem_mut(sf).sf_key = -2, // a field named while running
            }
            f.elem_mut(sf).props[si].value = Some(v);
        }
        if let Some(ai) = asc
            && let Some(mut v) = f.elem_mut(sf).props[ai].value.take()
        {
            let t = self.check(f, &mut v, &mut env, Type::of(TypeKind::Bool));
            self.require_assignable(f, &t, &Type::of(TypeKind::Bool), v.loc, "'ascending'");
            f.elem_mut(sf).props[ai].value = Some(v);
        }
        // sortLocaleAware : string keys by the active language's
        // collation, sorted again when the language changes.
        if let Some(wi) = aware
            && let Some(mut v) = f.elem_mut(sf).props[wi].value.take()
        {
            let t = self.check(f, &mut v, &mut env, Type::of(TypeKind::Bool));
            self.require_assignable(f, &t, &Type::of(TypeKind::Bool), v.loc, "'sortLocaleAware'");
            f.elem_mut(sf).props[wi].value = Some(v);
            let ls = self.language_slot();
            self.slot_mut(sink).deps.push(ls);
        }
        let deps = self.scratch.take_sink(sink).deps;
        let s1 = f.elem(sf).sf_slot[1] as usize;
        self.info_mut().slots[s1].deps = deps;

        if let Some(fi_) = filt
            && let Some(v) = f.elem(sf).props[fi_].value.as_deref()
        {
            let row = f.elem(sf).sf_row.clone();
            let func = if v.kind == ExprKind::Ident { find_func(&f.components[ci], &v.text) } else { None };
            match func {
                None => self.d.error(v.loc, "a SortFilterModel's filter is a function of this component, taking a row and returning bool, as in filter: adults"),
                Some(k) => {
                    let fd = &f.components[ci].funcs[k];
                    if fd.params.len() != 1 || fd.ret.kind != TypeKind::Bool || (row.kind != TypeKind::Unknown && fd.params[0].ty != row) {
                        let rn = type_name(&row);
                        self.d.error(v.loc, format!("'{0}' filters rows of {rn}: it takes one, as in function {0}(row: {rn}) -> bool", fd.name));
                    } else {
                        f.elem_mut(sf).sf_filter = Some(comp_func(c, k));
                    }
                }
            }
        }
        f.elem_mut(sf).sf_state = 2;
    }
}
