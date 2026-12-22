//! "Repeater and ListModel, before anything else reads the tree" (dil_sema.cpp
//! 12123..16137): the per-component block passes of run() -- calendars, delegate_choosers,
//! delegate_models, views, repeaters, loaders, ... -- ported in run()'s order.

use super::elements::{delegate_view_kind, table_kind, view_kind};
use super::lower::{declares_overlay, file_component};
use crate::ast::{PropDecl, Type, TypeKind};
use crate::parser::type_name;
use super::lower::bump_id_generation;
use super::run::Sema;
use std::collections::{BTreeMap, BTreeSet};
use crate::ast::{Assignment, Body, ElemId, Element, Expr, ExprKind, File, InterpPart, Stmt};
use crate::diag::Loc;
use std::cell::RefCell;
use std::rc::Rc;

// ---- copies, as Sema makes them ----

/// Sema's clone_expr(): the parser's copy, and what a function literal carries too
/// (inline_params, inline_body_elem).
pub fn clone_expr(e: &Expr) -> Expr {
    let mut c = Expr::new(e.kind, e.loc);
    c.num = e.num;
    c.unit = e.unit;
    c.is_int = e.is_int;
    c.bval = e.bval;
    c.text = e.text.clone();
    c.qual = e.qual.clone();
    c.op = e.op.clone();
    c.fields = e.fields.clone();
    c.css_color = e.css_color;
    // `a?.b ?? c` stays optional, and a block binding keeps its own statements
    c.optional_chain = e.optional_chain;
    c.inline_fn = e.inline_fn;
    c.inline_params = e.inline_params;
    c.inline_body_elem = e.inline_body_elem;
    if let Some(b) = &e.block {
        let stmts = b.borrow().stmts.iter().map(clone_stmt).collect();
        c.block = Some(Rc::new(RefCell::new(Body { stmts, locals: Vec::new() })));
    }
    c.object = e.object.as_deref().map(|o| Box::new(clone_expr(o)));
    c.a = e.a.iter().map(clone_expr).collect();
    c.parts = e.parts.iter().map(|p| InterpPart { is_expr: p.is_expr, literal: p.literal.clone(), expr: p.expr.as_deref().map(|x| Box::new(clone_expr(x))) }).collect();
    c
}

/// A copy of statements as parsed, before sema has filled anything in.
pub fn clone_stmt(s: &Stmt) -> Stmt {
    let mut c = Stmt::new(s.kind, s.loc);
    c.name = s.name.clone();
    c.decl = s.decl.clone();
    c.op = s.op.clone();
    c.is_const = s.is_const;
    c.target = s.target.as_deref().map(|x| Box::new(clone_expr(x)));
    c.value = s.value.as_deref().map(|x| Box::new(clone_expr(x)));
    c.end = s.end.as_deref().map(|x| Box::new(clone_expr(x)));
    c.body = s.body.iter().map(clone_stmt).collect();
    c.else_body = s.else_body.iter().map(clone_stmt).collect();
    c
}

pub fn num_lit(v: f64, loc: Loc) -> Expr {
    let mut n = Expr::new(ExprKind::Number, loc);
    n.num = v;
    n.is_int = true;
    n
}

pub fn bool_lit(v: bool, loc: Loc) -> Expr {
    let mut n = Expr::new(ExprKind::BoolLit, loc);
    n.bval = v;
    n
}

/// `Date.now()`, and on top of it `.getMonth()` or `.getFullYear()`: what a MonthGrid
/// shows when it is not told a month.
fn today_part(getter: &str, loc: Loc) -> Expr {
    let mut now = Expr::new(ExprKind::Call, loc);
    now.qual = "Date".into();
    now.text = "now".into();
    let mut part = Expr::new(ExprKind::Call, loc);
    part.text = getter.into();
    part.object = Some(Box::new(now));
    part
}

/// `delegate: Component { Card { } }`: the element it holds, taken out of it.
fn component_inner(f: &mut File, k: ElemId) -> Option<ElemId> {
    let pos = f.elem(k).children.iter().position(|&x| f.elem(x).attached_as.is_empty())?;
    Some(f.elem_mut(k).children.remove(pos))
}

impl Sema<'_> {
    /// A MonthGrid or a DayOfWeekRow becomes a seven-column GridLayout of equal cells over a
    /// Repeater of Calendar.days(year, month), or of Calendar.weekdays().
    pub fn calendars(&mut self, f: &mut File, e: ElemId) {
        for ch in f.elem(e).children.clone() {
            self.calendars(f, ch);
        }
        let grid = f.elem(e).kind == "MonthGrid";
        if !grid && f.elem(e).kind != "DayOfWeekRow" {
            return;
        }
        let el = f.elem_mut(e);
        el.spelled = std::mem::replace(&mut el.kind, "GridLayout".into());
        let spelled = el.spelled.clone();
        let eloc = el.loc;

        let (mut month, mut year) = (None, None);
        let mut kept = Vec::new();
        for mut a in std::mem::take(&mut el.props) {
            if a.name == "locale" {
                // DIL has the one language the app is in: nothing to choose
            } else if grid && a.name == "month" && a.value.is_some() {
                month = a.value.take();
            } else if grid && a.name == "year" && a.value.is_some() {
                year = a.value.take();
            } else if a.name == "delegate" {
                self.d.error(a.loc, "'delegate' takes an element, as in delegate: Label { }");
            } else {
                kept.push(a);
            }
        }
        f.elem_mut(e).props = kept;

        let mut delegate: Option<ElemId> = None;
        for ch in std::mem::take(&mut f.elem_mut(e).children) {
            if f.elem(ch).attached_as == "delegate" && delegate.is_none() {
                let mut d = ch;
                if f.elem(ch).kind == "Component" {
                    match component_inner(f, ch) {
                        Some(inner) => d = inner,
                        None => {
                            self.d.error(f.elem(ch).loc, "a Component holds exactly one element");
                            continue;
                        }
                    }
                }
                f.elem_mut(d).attached_as.clear();
                delegate = Some(d);
            } else {
                self.d.error(f.elem(ch).loc, format!("a {spelled} holds its delegate and nothing else"));
            }
        }
        let Some(delegate) = delegate else {
            self.d.error(eloc, format!("a {spelled} needs a delegate, as in delegate: Label {{ }}"));
            return;
        };

        // every cell as big as the biggest, and each delegate filling its own
        for fill in ["Layout.fillWidth", "Layout.fillHeight"] {
            let de = f.elem_mut(delegate);
            if !de.props.iter().any(|a| a.name == fill) {
                let loc = de.loc;
                de.props.push(Assignment::new(loc, fill, Some(Box::new(bool_lit(true, loc)))));
            }
        }
        let el = f.elem_mut(e);
        el.props.push(Assignment::new(eloc, "columns", Some(Box::new(num_lit(7.0, eloc)))));
        el.props.push(Assignment::new(eloc, "uniformCellSizes", Some(Box::new(bool_lit(true, eloc)))));

        let mut model = Expr::new(ExprKind::Call, eloc);
        model.qual = "Calendar".into();
        if grid {
            let month = month.unwrap_or_else(|| Box::new(today_part("getMonth", eloc)));
            let year = year.unwrap_or_else(|| Box::new(today_part("getFullYear", eloc)));
            model.text = "days".into();
            model.a.push(clone_expr(&year));
            model.a.push(clone_expr(&month));
            el.cal_month = Some(month);
            el.cal_year = Some(year);
        } else {
            model.text = "weekdays".into();
        }
        let mut rep = Element { loc: eloc, kind: "Repeater".into(), ..Element::default() };
        rep.props.push(Assignment::new(eloc, "model", Some(Box::new(model))));
        f.elem_mut(delegate).attached_as = "delegate".into();
        rep.children.push(delegate);
        let rid = f.add_element(rep);
        f.elem_mut(e).children.push(rid);
    }

    /// Every DelegateChooser made a Loader over its choices, before views and Repeaters take
    /// their delegates.
    pub fn delegate_choosers(&mut self, f: &mut File, e: ElemId) {
        for i in 0..f.elem(e).children.len() {
            let ch = f.elem(e).children[i];
            if f.elem(ch).kind == "DelegateChooser" {
                let l = self.chooser_loader(f, ch);
                f.elem_mut(e).children[i] = l;
            }
            let ch = f.elem(e).children[i];
            self.delegate_choosers(f, ch);
        }
    }

    fn chooser_loader(&mut self, f: &mut File, ch: ElemId) -> ElemId {
        let mut role = String::new();
        for a in &f.elem(ch).props {
            if a.name == "role" && a.value.as_ref().is_some_and(|v| v.kind == ExprKind::StringLit && v.op.is_empty()) {
                role = a.value.as_ref().expect("checked").text.clone();
            } else if a.name == "role" {
                self.d.error(a.loc, "a DelegateChooser's role names a field of the rows as a literal, as in role: \"type\"");
            } else {
                self.d.error(a.loc, format!("a DelegateChooser takes a role and its DelegateChoices; not '{}'", a.name));
            }
        }
        for h in &f.elem(ch).handlers {
            self.d.error(h.loc, "a DelegateChooser has no handlers");
        }
        let chloc = f.elem(ch).loc;
        let mut loader = Element { loc: chloc, kind: "Loader".into(), attached_as: f.elem(ch).attached_as.clone(), ..Element::default() };

        // built from the last choice back: c0 ? n0 : (c1 ? n1 : ... none)
        let mut picks: Vec<(Expr, ElemId, Loc)> = Vec::new();
        for choice in f.elem(ch).children.clone() {
            if f.elem(choice).kind != "DelegateChoice" {
                self.d.error(f.elem(choice).loc, format!("a DelegateChooser holds DelegateChoices, not a {}", f.elem(choice).kind));
                continue;
            }
            let cloc = f.elem(choice).loc;
            let mut cond: Option<Expr> = None;
            for a in std::mem::take(&mut f.elem_mut(choice).props) {
                let Some(v) = a.value else { continue };
                let lhs = if a.name == "roleValue" {
                    if role.is_empty() {
                        ident(a.loc, "modelData")
                    } else {
                        let mut m = Expr::new(ExprKind::Member, a.loc);
                        m.text = role.clone();
                        m.a.push(ident(a.loc, "model"));
                        m
                    }
                } else if matches!(a.name.as_str(), "index" | "row" | "column") {
                    ident(a.loc, &a.name)
                } else {
                    self.d.error(a.loc, format!("a DelegateChoice takes roleValue, index, row and column, and the element it makes; not '{}'", a.name));
                    continue;
                };
                let eq = join("==", lhs, *v);
                cond = Some(match cond {
                    Some(c) => join("&&", c, eq),
                    None => eq,
                });
            }
            for h in &f.elem(choice).handlers {
                self.d.error(h.loc, "a DelegateChoice has no handlers");
            }
            let mut item: Option<ElemId> = None;
            for x in std::mem::take(&mut f.elem_mut(choice).children) {
                let mut it = Some(x);
                if f.elem(x).attached_as == "delegate" && f.elem(x).kind == "Component" {
                    it = component_inner(f, x);
                } else if f.elem(x).attached_as == "delegate" {
                    f.elem_mut(x).attached_as.clear();
                }
                let Some(it) = it.filter(|&it| f.elem(it).attached_as.is_empty()) else { continue };
                if item.is_some() {
                    self.d.error(f.elem(it).loc, "a DelegateChoice makes one element");
                    continue;
                }
                item = Some(it);
            }
            let Some(item) = item else {
                self.d.error(cloc, "a DelegateChoice makes an element: write it inside, as in DelegateChoice { roleValue: \"a\"; Text { } }");
                continue;
            };
            picks.push((cond.unwrap_or_else(|| bool_lit(true, cloc)), item, cloc));
        }
        if picks.is_empty() {
            self.d.error(chloc, "a DelegateChooser needs at least one DelegateChoice");
            return f.add_element(loader);
        }
        let mut source = ident(chloc, "dilNoChoice");
        let mut items = Vec::new();
        for (i, (cond, item, loc)) in picks.into_iter().enumerate().rev() {
            let name = format!("dilChoice{i}");
            let mut t = Expr::new(ExprKind::Ternary, loc);
            t.a.push(cond);
            t.a.push(ident(loc, &name));
            t.a.push(source);
            source = t;
            let it = f.elem_mut(item);
            it.attached_as = "choice".into();
            it.from_component = name;
            items.push(item);
        }
        items.reverse();
        loader.props.push(Assignment::new(chloc, "sourceComponent", Some(Box::new(source))));
        loader.children = items;
        f.add_element(loader)
    }
}

impl Sema<'_> {
    /// Before views and Repeaters take their delegates: a DelegateModel written as a view's
    /// model joins the root under a name, as a ListModel does, and a DelegateModel's
    /// delegate becomes the delegate of the view whose model it is.
    pub fn delegate_models(&mut self, f: &mut File, ci: usize, inline_models: &mut i32) {
        let Some(root) = f.components[ci].root else { return };
        let mut users = Vec::new();
        let mut models = Vec::new();
        // the models a view inside a template names: compiled where the template is used
        let mut in_templates = BTreeSet::new();
        dm_walk(f, root, &mut users, &mut models, &mut in_templates);

        // an inline one stays where it is written (dilc review pass 2, 2026-10-18)
        for &u in &users {
            for i in 0..f.elem(u).children.len() {
                let k = f.elem(u).children[i];
                if f.elem(k).attached_as != "model" || f.elem(k).kind != "DelegateModel" {
                    continue;
                }
                f.elem_mut(k).attached_as.clear();
                if f.elem(k).id.is_empty() {
                    let ke = f.elem_mut(k);
                    ke.id = format!("dilModel{inline_models}");
                    *inline_models += 1;
                    bump_id_generation();
                    ke.made_id = true;
                }
                let (kloc, kid) = (f.elem(k).loc, f.elem(k).id.clone());
                if f.elem(u).props.iter().any(|ma| ma.name == "model") {
                    self.d.error(kloc, format!("the {}'s model is given twice", f.elem(u).kind));
                } else {
                    f.elem_mut(u).props.push(Assignment::new(kloc, "model", Some(Box::new(ident(kloc, &kid)))));
                }
            }
        }

        let mut given_to: BTreeMap<ElemId, ElemId> = BTreeMap::new();
        let mut explained: BTreeSet<ElemId> = BTreeSet::new(); // its mistake was said already
        for &u in &users {
            let Some(ma) = f.elem(u).props.iter().rfind(|x| x.name == "model" && x.value.as_ref().is_some_and(|v| v.kind == ExprKind::Ident)) else { continue };
            let (maloc, mtext) = (ma.loc, ma.value.as_ref().expect("checked").text.clone());
            let Some(dm) = models.iter().copied().rfind(|&x| f.elem(x).id == mtext) else { continue };
            let at = f.elem(dm).children.iter().position(|&k| f.elem(k).attached_as == "delegate");
            if given_to.contains_key(&dm) {
                self.d.error(maloc, format!("'{}' gives its delegate to one view, and it is the model of another already", f.elem(dm).id));
                explained.insert(dm);
                continue;
            }
            let Some(at) = at else { continue }; // without a delegate it is a model like any other
            let own = f.elem(u).children.iter().any(|&k| f.elem(k).attached_as == "delegate" || (f.elem(k).repeat && f.elem(k).kind != "if"));
            if own {
                self.d.error(maloc, format!("the delegate is given twice: '{}' has one, which is this view's", f.elem(dm).id));
                explained.insert(dm);
                continue;
            }
            let d = f.elem_mut(dm).children.remove(at);
            f.elem_mut(u).children.push(d);
            given_to.insert(dm, u);
        }
        for &dm in &models {
            let mut i = 0;
            while i < f.elem(dm).children.len() {
                let k = f.elem(dm).children[i];
                if f.elem(k).attached_as != "delegate" {
                    i += 1;
                    continue;
                }
                let id = f.elem(dm).id.clone();
                if !explained.contains(&dm) && !(in_templates.contains(&id) && !given_to.contains_key(&dm)) {
                    let msg = if given_to.contains_key(&dm) {
                        "a DelegateModel has one delegate".to_string()
                    } else {
                        format!("'{id}' has a delegate for the view whose model it is, and no ListView, GridView or Repeater names it")
                    };
                    self.d.error(f.elem(k).loc, msg);
                }
                f.elem_mut(dm).children.remove(i);
            }
        }
    }
}

/// The popups a view's drawn child may be: drawn over the screen wherever it is written.
const VIEW_POPUPS: [&str; 9] = ["Menu", "Dialog", "MessageDialog", "Popup", "Drawer", "FileDialog", "FolderDialog", "ColorDialog", "Window"];

/// `columns: ["name", "age"]`: the names, or false.
fn column_names(v: &Expr, out: &mut Vec<String>) -> bool {
    if v.kind != ExprKind::ListLit {
        return false;
    }
    for x in &v.a {
        if x.kind != ExprKind::StringLit || !x.op.is_empty() {
            return false;
        }
        out.push(x.text.clone());
    }
    true
}

/// The element with id `id` and kind `kind` anywhere in the component but a template.
pub fn element_by_id(f: &File, root: ElemId, id: &str, kind: &str) -> Option<ElemId> {
    let mut found = None;
    fn walk(f: &File, x: ElemId, id: &str, kind: &str, found: &mut Option<ElemId>) {
        let e = f.elem(x);
        if e.kind == "Component" {
            return;
        }
        if e.id == id && e.kind == kind {
            *found = Some(x);
        }
        for &ch in &e.children {
            walk(f, ch, id, kind, found);
        }
    }
    walk(f, root, id, kind, &mut found);
    found
}

impl Sema<'_> {
    /// Whether something was said at `loc` already.
    pub fn said_at(&self, loc: Loc) -> bool {
        self.d.items().iter().any(|d| d.loc.line == loc.line && d.loc.col == loc.col && d.loc.file == loc.file)
    }

    /// A view's section.property, section.criteria and section.labelPositioning.
    fn section_prop(&mut self, view: &mut Element, a: &Assignment) {
        let Some(v) = &a.value else { return };
        if a.name == "section.property" {
            if v.kind != ExprKind::StringLit || !v.op.is_empty() {
                self.d.error(a.loc, "section.property names a field of the rows, written as a string, as in \"group\"");
                return;
            }
            view.section_role = v.text.clone();
            view.section_loc = a.loc;
            return;
        }
        let word = |x: &Expr| if x.kind == ExprKind::Member && !x.a.is_empty() && x.a[0].kind == ExprKind::Ident && x.a[0].text == "ViewSection" { x.text.clone() } else { String::new() };
        if a.name == "section.criteria" {
            let w = word(v);
            if w == "FullString" || w == "FirstCharacter" {
                view.section_first = w == "FirstCharacter";
            } else {
                self.d.error(a.loc, "section.criteria is ViewSection.FullString or ViewSection.FirstCharacter");
            }
            return;
        }
        let mut flags = Vec::new();
        super::elements::alignment_flags(v, &mut flags);
        let mut bits = 0;
        for fl in flags {
            match word(fl).as_str() {
                "InlineLabels" => bits |= 1,
                "CurrentLabelAtStart" => bits |= 2,
                "NextLabelAtEnd" => bits |= 4,
                _ => {
                    self.d.error(
                        fl.loc,
                        "section.labelPositioning takes ViewSection.InlineLabels, ViewSection.CurrentLabelAtStart and ViewSection.NextLabelAtEnd, joined with '|'",
                    );
                    return;
                }
            }
        }
        view.section_labels = bits;
    }

    /// What a table says about itself rather than as a binding, read and taken off (true);
    /// syncDirection stays a binding, of orientation flags turned into a number.
    fn table_prop(&mut self, e: &mut Element, a: &mut Assignment) -> bool {
        let Some(v) = &a.value else { return false };
        match a.name.as_str() {
            "columns" => {
                e.table_columns_given = true;
                e.table_columns_loc = a.loc;
                if !column_names(v, &mut e.table_column_names) {
                    self.d.error(v.loc, "'columns' names fields of the rows as literals, as in columns: [\"name\", \"age\"]");
                }
                true
            }
            "syncView" => {
                if v.kind != ExprKind::Ident {
                    self.d.error(v.loc, "'syncView' names a TableView or a header view by its id");
                } else {
                    e.sync_name = v.text.clone();
                    e.sync_loc = v.loc;
                }
                true
            }
            "columnWidthProvider" | "rowHeightProvider" => {
                let col = a.name == "columnWidthProvider";
                if v.kind != ExprKind::Ident {
                    self.d.error(v.loc, format!("'{}' names a function of this component, as in {}{}", a.name, a.name, if col { ": widthOf" } else { ": heightOf" }));
                } else if col {
                    e.col_provider_name = v.text.clone();
                    e.col_provider_loc = v.loc;
                } else {
                    e.row_provider_name = v.text.clone();
                    e.row_provider_loc = v.loc;
                }
                true
            }
            "syncDirection" => {
                fn flags(x: &Expr, bits: &mut i32) -> bool {
                    if x.kind == ExprKind::Binary && x.op == "|" {
                        return flags(&x.a[0], bits) && flags(&x.a[1], bits);
                    }
                    if x.kind == ExprKind::Member && !x.a.is_empty() && x.a[0].kind == ExprKind::Ident && x.a[0].text == "Dil" && (x.text == "Horizontal" || x.text == "Vertical") {
                        *bits |= if x.text == "Horizontal" { 1 } else { 2 };
                        return true;
                    }
                    false
                }
                let mut bits = 0;
                if flags(v, &mut bits) {
                    a.value = Some(Box::new(num_lit(bits as f64, v.loc)));
                }
                false // a binding
            }
            _ => false,
        }
    }

    /// What a header view without a model shows: its table's column names, or the table's
    /// columns or rows counted.
    fn header_model(&mut self, f: &File, root: ElemId, hv: ElemId) -> Option<Expr> {
        let h = f.elem(hv);
        let mut sync = h.sync_name.clone();
        if sync.is_empty() {
            for a in &h.props {
                if a.name == "syncView"
                    && let Some(v) = &a.value
                    && v.kind == ExprKind::Ident
                {
                    sync = v.text.clone();
                }
            }
        }
        if sync.is_empty() {
            self.d.error(h.loc, format!("a {} without a model heads its syncView: give it one, or a model of titles", h.kind));
            return None;
        }
        fn walk(f: &File, x: ElemId, sync: &str, table: &mut Option<ElemId>) {
            let e = f.elem(x);
            if e.kind == "Component" {
                return;
            }
            if e.id == sync {
                *table = Some(x);
            }
            for &ch in &e.children {
                walk(f, ch, sync, table);
            }
        }
        let mut table = None;
        walk(f, root, &sync, &mut table);
        let across = h.kind == "HorizontalHeaderView";
        if let Some(t) = table
            && across
        {
            let te = f.elem(t);
            let mut names = te.table_column_names.clone();
            let mut given = te.table_columns_given;
            for a in &te.props {
                if a.name == "columns"
                    && let Some(v) = &a.value
                {
                    given = column_names(v, &mut names) || given;
                }
            }
            if given {
                let mut list = Expr::new(ExprKind::ListLit, h.loc);
                for n in names {
                    let mut s = Expr::new(ExprKind::StringLit, h.loc);
                    s.text = n;
                    list.a.push(s);
                }
                return Some(list);
            }
        }
        // `table.columns` or `table.rows`: numbered
        let mut m = Expr::new(ExprKind::Member, h.loc);
        m.text = if across { "columns" } else { "rows" }.into();
        m.a.push(ident(h.loc, &sync));
        Some(m)
    }

    /// A ListView's model and delegate become a block inside it, whose copies the view
    /// makes for the rows in view; so does a `for` block written inside one. Anything else
    /// it holds is attached to it -- a scroll bar.
    pub fn views(&mut self, f: &mut File, ci: usize, e: ElemId, inline_models: &mut i32) {
        // by index: a view's inline ListModel joins the root's children
        let mut i = 0;
        while i < f.elem(e).children.len() {
            let ch = f.elem(e).children[i];
            self.views(f, ci, ch, inline_models);
            i += 1;
        }
        let kind = f.elem(e).kind.clone();
        if !delegate_view_kind(&kind) || f.elem(e).repeat {
            return;
        }
        let root = f.components[ci].root.expect("checked");
        let mut model: Option<Box<Expr>> = None;
        let mut model_loc = f.elem(e).loc;
        let mut i = 0;
        while i < f.elem(e).props.len() {
            let name = f.elem(e).props[i].name.clone();
            if matches!(name.as_str(), "section.property" | "section.criteria" | "section.labelPositioning") {
                let sa = f.elem_mut(e).props.remove(i);
                if !view_kind(&kind) {
                    self.d.error(sa.loc, format!("a {kind} has no sections"));
                } else {
                    let mut el = std::mem::take(f.elem_mut(e));
                    self.section_prop(&mut el, &sa);
                    *f.elem_mut(e) = el;
                }
                continue;
            }
            if table_kind(&kind) {
                let mut a = f.elem_mut(e).props.remove(i);
                let mut el = std::mem::take(f.elem_mut(e));
                let taken = self.table_prop(&mut el, &mut a);
                *f.elem_mut(e) = el;
                if taken {
                    continue;
                }
                f.elem_mut(e).props.insert(i, a);
            }
            let a = &f.elem(e).props[i];
            if a.name == "model" && a.value.is_some() {
                let mut a = f.elem_mut(e).props.remove(i);
                model = a.value.take();
                model_loc = a.loc;
            } else if a.name == "delegate" {
                let loc = a.loc;
                self.d.error(loc, "'delegate' takes an element, as in delegate: Text { }, or the id of a Component written in this component");
                f.elem_mut(e).props.remove(i);
            } else {
                i += 1;
            }
        }

        let kids = std::mem::take(&mut f.elem_mut(e).children);
        let mut delegate: Option<ElemId> = None;
        let mut block = false;
        for mut k in kids {
            let ke = f.elem(k);
            if ke.attached_as == "model" && ke.kind == "ObjectModel" && model.is_none() {
                model = Some(Box::new(self.inline_model_id(f, k, inline_models)));
                model_loc = f.elem(k).loc;
                // beside the view rather than at the root (dilc review pass 2, 2026-10-18)
                f.elem_mut(e).children.push(k);
                continue;
            }
            if ke.attached_as == "model" {
                if ke.kind != "ListModel" || model.is_some() {
                    let msg = if ke.kind != "ListModel" { "'model' takes a ListModel { }, or an int, a list or a model by name".to_string() } else { format!("the {kind}'s model is given twice") };
                    self.d.error(ke.loc, msg);
                    continue;
                }
                model = Some(Box::new(self.inline_model_id(f, k, inline_models)));
                model_loc = f.elem(k).loc;
                f.elem_mut(e).children.push(k);
                continue;
            }
            if ke.attached_as == "delegate" {
                if ke.kind == "Component" {
                    match component_inner(f, k) {
                        Some(inner) => k = inner,
                        None => {
                            self.d.error(f.elem(k).loc, "a Component holds exactly one element");
                            continue;
                        }
                    }
                }
                f.elem_mut(k).attached_as.clear();
                if delegate.is_some() || block {
                    self.d.error(f.elem(k).loc, format!("a {kind} has one delegate"));
                }
                delegate = Some(k);
                continue;
            }
            if ke.repeat && ke.kind != "if" {
                if delegate.is_some() || block {
                    self.d.error(ke.loc, format!("a {kind} has one delegate: one block written inside it, or a model and a delegate"));
                }
                let km = f.elem_mut(k);
                km.in_view = true;
                km.detached = true;
                block = true;
                f.elem_mut(e).children.push(k);
                continue;
            }
            if ke.attached_as == "section.delegate" {
                if ke.kind == "Component" {
                    match component_inner(f, k) {
                        Some(inner) => k = inner,
                        None => {
                            self.d.error(f.elem(k).loc, "a Component holds exactly one element");
                            continue;
                        }
                    }
                }
                f.elem_mut(k).attached_as.clear();
                // what it shows: `section`, a string of its own
                let mut has = false;
                let mut bps = std::mem::take(&mut f.elem_mut(k).block_props);
                for bp in bps.iter_mut().filter(|bp| bp.name == "section") {
                    has = true;
                    bp.required = false;
                    // the view gives it the section's text
                    if bp.ty.kind != TypeKind::String && bp.ty.kind != TypeKind::Unknown {
                        self.d.error(
                            bp.loc,
                            format!("a section delegate's 'section' is the section's text; declare it `required property string section`, not {}", type_name(&bp.ty)),
                        );
                        bp.ty = Type::of(TypeKind::String);
                    }
                }
                let kloc = f.elem(k).loc;
                if !has {
                    bps.push(PropDecl { loc: kloc, name: "section".into(), ty: Type::of(TypeKind::String), ..PropDecl::new() });
                }
                f.elem_mut(k).block_props = bps;
                let mut from = Expr::new(ExprKind::Number, Loc::default());
                from.is_int = true;
                let mut to = Expr::new(ExprKind::Number, Loc::default());
                to.is_int = true;
                let rep = Element {
                    loc: kloc,
                    kind: "for".into(),
                    repeat: true,
                    detached: true,
                    view_section: true,
                    repeat_model_loc: kloc,
                    repeat_from: Some(Box::new(from)),
                    repeat_to: Some(Box::new(to)),
                    children: vec![k],
                    ..Element::default()
                };
                let rid = f.add_element(rep);
                f.elem_mut(e).children.push(rid);
                continue;
            }
            if matches!(ke.attached_as.as_str(), "header" | "footer" | "highlight") && ke.kind == "Component" {
                let slot = ke.attached_as.clone();
                match component_inner(f, k) {
                    Some(inner) => {
                        f.elem_mut(inner).attached_as = slot;
                        k = inner;
                    }
                    None => {
                        self.d.error(f.elem(k).loc, "a Component holds exactly one element");
                        continue;
                    }
                }
            }
            // a WheelHandler stays on the view itself, where it hears the wheel first
            let ke = f.elem(k);
            if !ke.attached_as.is_empty()
                || matches!(ke.kind.as_str(), "Connections" | "Binding" | "Component" | "Timer" | "Request" | "Query" | "DelegateModel")
                || (view_kind(&kind) && ke.kind == "WheelHandler")
            {
                f.elem_mut(e).children.push(k);
                continue;
            }
            // a popup written in the view is drawn over the screen: beside the root
            let popup = VIEW_POPUPS.contains(&ke.kind.as_str()) || file_component(f, &ke.kind).is_some_and(|kc| declares_overlay(f, kc));
            if popup {
                f.elem_mut(k).overlay_written_in = Some(e);
                f.elem_mut(root).children.push(k);
                continue;
            }
            let more = if view_kind(&kind) { String::new() } else { " (a ListView or a GridView takes one, drawn over its rows)".into() };
            self.d.error(ke.loc, format!("a {kind}'s rows come from its model and its delegate; a {} cannot be written inside it{more}", ke.kind));
        }
        // a TreeView shows its tree through rows the component holds: a TreeRows beside
        // the root under a name, whose model is the tree
        if kind == "TreeView"
            && let Some(m) = model.take()
        {
            let id = format!("dilTree{inline_models}");
            *inline_models += 1;
            bump_id_generation();
            let mut rows = Element { loc: model_loc, kind: "TreeRows".into(), id: id.clone(), ..Element::default() };
            rows.props.push(Assignment::new(model_loc, "model", Some(m)));
            f.elem_mut(e).tree_rows_name = id.clone();
            model = Some(Box::new(ident(model_loc, &id)));
            let rid = f.add_element(rows);
            f.elem_mut(root).children.push(rid);
        }
        // a header view heads its syncView, and shows each title as a Text unless told
        if kind == "HorizontalHeaderView" || kind == "VerticalHeaderView" {
            if model.is_none() {
                model = self.header_model(f, root, e).map(Box::new);
                model_loc = f.elem(e).loc;
            }
            if model.is_some() && delegate.is_none() && !block {
                let eloc = f.elem(e).loc;
                let mut t = Element { loc: eloc, kind: "Text".into(), ..Element::default() };
                t.props.push(Assignment::new(eloc, "text", Some(Box::new(ident(eloc, "display")))));
                delegate = Some(f.add_element(t));
            }
        }
        // over an ObjectModel, the rows are its items: no block
        if let Some(m) = &model
            && m.kind == ExprKind::Ident
            && !table_kind(&kind)
            && element_by_id(f, root, &m.text, "ObjectModel").is_some()
        {
            if delegate.is_some() || block {
                self.d.error(model_loc, format!("an ObjectModel's items are the rows; a {kind} over one has no delegate"));
            }
            let el = f.elem_mut(e);
            el.object_model_name = m.text.clone();
            el.object_model_loc = model_loc;
            return;
        }
        if let Some(d) = delegate {
            if model.is_none() {
                self.d.error(f.elem(e).loc, format!("a {kind} needs a model: an int, a list, a ListModel or a model"));
            }
            let rep = Element {
                loc: f.elem(d).loc,
                kind: "Repeater".into(),
                repeat: true,
                repeat_element: true,
                in_view: true,
                detached: true,
                repeat_model: model,
                repeat_model_loc: model_loc,
                children: vec![d],
                ..Element::default()
            };
            let rid = f.add_element(rep);
            f.elem_mut(e).children.push(rid);
        } else if model.is_some() && !self.said_at(model_loc) {
            // (a DelegateModel's own mistake said there already)
            self.d.error(model_loc, format!("a {kind}'s model goes with a delegate, as in delegate: Text {{ }}; or write a for block inside the {kind}"));
        }
    }

    /// An inline model's id (made if it has none), as an identifier to name it by.
    fn inline_model_id(&mut self, f: &mut File, k: ElemId, inline_models: &mut i32) -> Expr {
        let ke = f.elem_mut(k);
        ke.attached_as.clear();
        if ke.id.is_empty() {
            ke.id = format!("dilModel{inline_models}");
            *inline_models += 1;
            bump_id_generation();
            ke.made_id = true;
        }
        ident(ke.loc, &ke.id)
    }

    /// Every Repeater under `e`, made into the repeated block it stands for.
    pub fn repeaters(&mut self, f: &mut File, e: ElemId, inline_models: &mut i32) {
        let mut i = 0;
        while i < f.elem(e).children.len() {
            let r = f.elem(e).children[i];
            let re = f.elem(r);
            if (re.kind == "Repeater" || re.kind == "Instantiator") && !re.repeat && re.attached_as.is_empty() {
                self.repeater(f, e, r, inline_models);
            }
            // indexed again: making a Repeater can add a ListModel beside it
            let r = f.elem(e).children[i];
            self.repeaters(f, r, inline_models);
            i += 1;
        }
    }

    fn repeater(&mut self, f: &mut File, parent: ElemId, r: ElemId, inline_models: &mut i32) {
        let inst = f.elem(r).kind == "Instantiator";
        let what = if inst { "an Instantiator" } else { "a Repeater" };
        let mut bad_delegate = false; // said already: no "needs a delegate" after it
        {
            let re = f.elem_mut(r);
            re.repeat = true;
            re.repeat_element = true;
            re.detached = inst;
            re.repeat_model_loc = re.loc;
        }
        for mut a in std::mem::take(&mut f.elem_mut(r).props) {
            if a.name == "model" && a.value.is_some() {
                let re = f.elem_mut(r);
                re.repeat_model = a.value.take();
                re.repeat_model_loc = a.loc;
            } else if inst && a.name == "active" && a.value.is_some() {
                f.elem_mut(r).repeat_active = a.value.take();
            } else if inst && a.name == "asynchronous" {
                // DIL makes copies at once; there is nothing to wait for
            } else if a.name == "delegate" {
                self.d.error(a.loc, "'delegate' takes an element, as in delegate: Text { }, or the id of a Component written in this component");
                bad_delegate = true;
            } else {
                let takes = if inst { "an Instantiator takes a model, a delegate and active" } else { "a Repeater takes a model and a delegate" };
                self.d.error(a.loc, format!("{takes}; '{}' is not one of them", a.name));
            }
        }
        // its handlers stay on the block: they run where the block is written
        for h in &f.elem(r).handlers {
            let ok = if inst { h.name == "onObjectAdded" || h.name == "onObjectRemoved" } else { h.name == "onItemAdded" || h.name == "onItemRemoved" };
            if !ok {
                let has = if inst { "onObjectAdded and onObjectRemoved" } else { "onItemAdded and onItemRemoved" };
                self.d.error(h.loc, format!("'{}' is not a signal of {what}; it has {has}", h.name));
            }
        }
        for mut k in std::mem::take(&mut f.elem_mut(r).children) {
            let ke = f.elem(k);
            if ke.attached_as == "model" {
                if ke.kind != "ListModel" {
                    self.d.error(ke.loc, format!("'model' takes a ListModel {{ }}, or an int, a list or a model by name, not a {}", ke.kind));
                    continue;
                }
                if f.elem(r).repeat_model.is_some() {
                    self.d.error(ke.loc, "the Repeater's model is given twice");
                    continue;
                }
                // a ListModel is data: it stays beside the Repeater (dilc review pass 2)
                let id = self.inline_model_id(f, k, inline_models);
                let kloc = f.elem(k).loc;
                let re = f.elem_mut(r);
                re.repeat_model = Some(Box::new(id));
                re.repeat_model_loc = kloc;
                f.elem_mut(parent).children.push(k);
                continue;
            }
            // an inline DelegateModel, already taken as the model: data beside the Repeater
            if ke.kind == "DelegateModel" && ke.attached_as.is_empty() {
                f.elem_mut(parent).children.push(k);
                continue;
            }
            if ke.attached_as == "delegate" && ke.kind == "Component" {
                match component_inner(f, k) {
                    Some(inner) => k = inner,
                    None => {
                        self.d.error(f.elem(k).loc, "a Component holds exactly one element");
                        continue;
                    }
                }
            } else if ke.attached_as == "delegate" {
                f.elem_mut(k).attached_as.clear();
            } else if !ke.attached_as.is_empty() {
                self.d.error(ke.loc, format!("a Repeater takes a model and a delegate, not '{}'", ke.attached_as));
                continue;
            }
            f.elem_mut(r).children.push(k);
        }
        let re = f.elem(r);
        let (rloc, empty, n) = (re.loc, re.children.is_empty(), re.children.len());
        let who = if inst { "an Instantiator" } else { "a Repeater" };
        if re.repeat_model.is_none() {
            self.d.error(rloc, format!("{who} needs a model: an int, a list, a ListModel or a model"));
        }
        if empty && !bad_delegate {
            self.d.error(rloc, format!("{who} needs a delegate, as in delegate: Text {{ }}"));
        } else if n > 1 {
            let second = f.elem(f.elem(r).children[1]).loc;
            self.d.error(second, format!("{who} has one delegate"));
        }
    }
}

/// When `source` -- `a`, or `c ? a : b` -- names Component `name`: an expression that holds
/// exactly then. None when it never does; `ok` false when `source` is not such a choice.
fn picks(source: &Expr, name: &str, ok: &mut bool) -> Option<Expr> {
    if source.kind == ExprKind::Ident {
        return (source.text == name).then(|| bool_lit(true, source.loc));
    }
    if source.kind == ExprKind::Ternary && source.a.len() == 3 {
        let t = picks(&source.a[1], name, ok);
        let f = picks(&source.a[2], name, ok);
        let yes = t.map(|t| join("&&", clone_expr(&source.a[0]), t));
        let no = f.map(|f| join("&&", negate(clone_expr(&source.a[0])), f));
        return match (yes, no) {
            (Some(y), Some(n)) => Some(join("||", y, n)),
            (y, n) => y.or(n),
        };
    }
    *ok = false;
    None
}

impl Sema<'_> {
    /// Whether every Component `source` can name is in `known`, saying which is not.
    fn names_known(&mut self, source: &Expr, known: &[String]) -> bool {
        if source.kind == ExprKind::Ternary && source.a.len() == 3 {
            let t = self.names_known(&source.a[1], known);
            let f = self.names_known(&source.a[2], known);
            return t && f;
        }
        // (dilNoChoice is what a DelegateChooser's last "else" is lowered to.)
        if source.kind != ExprKind::Ident || matches!(source.text.as_str(), "undefined" | "null" | "dilNoChoice") {
            return true; // not a name: picks() says what is wrong with it
        }
        if known.contains(&source.text) {
            return true;
        }
        self.d.error(source.loc, format!("sourceComponent names '{}', which is no Component written in this component", source.text));
        false
    }

    pub fn loaders(&mut self, f: &mut File, e: ElemId) {
        let mut i = 0;
        while i < f.elem(e).children.len() {
            let ch = f.elem(e).children[i];
            if f.elem(ch).kind == "Loader" && !f.elem(ch).repeat {
                self.loader(f, ch);
            }
            self.loaders(f, ch);
            i += 1;
        }
    }

    /// `Loader { sourceComponent: wide ? a : b; active: shown }`: one block per Component it
    /// can name, each with a copy while it is the one named and the Loader is active.
    fn loader(&mut self, f: &mut File, l: ElemId) {
        let mut source: Option<Box<Expr>> = None;
        let mut active: Option<Box<Expr>> = None;
        let mut source_loc = f.elem(l).loc;
        let mut keep = Vec::new();
        for mut a in std::mem::take(&mut f.elem_mut(l).props) {
            if a.name == "sourceComponent" && a.value.is_some() {
                source = a.value.take();
                source_loc = a.loc;
            } else if a.name == "active" && a.value.is_some() {
                active = a.value.take();
            } else if a.name == "asynchronous" {
                // DIL makes the element at once; there is nothing to wait for
            } else if a.name == "source" {
                self.d.error(
                    a.loc,
                    "a Loader's source is a file loaded while running, which is v12's; DIL's Loader makes the Components written in this component, named by sourceComponent",
                );
            } else if a.name == "item" || a.name == "progress" {
                self.d.error(a.loc, format!("'{}' is what the Loader reports; it cannot be given a value", a.name));
            } else {
                keep.push(a);
            }
        }
        f.elem_mut(l).props = keep;

        let mut choices = Vec::new();
        for k in std::mem::take(&mut f.elem_mut(l).children) {
            let ke = f.elem(k);
            if ke.attached_as == "choice" {
                choices.push(k);
                continue;
            }
            if ke.attached_as == "sourceComponent" {
                // `sourceComponent: Component { Card { } }`
                if source.is_some() {
                    self.d.error(ke.loc, "the Loader's sourceComponent is given twice");
                }
                let is_comp = f.elem(k).kind == "Component";
                let inner = component_inner(f, k);
                let Some(inner) = inner.filter(|_| is_comp) else {
                    self.d.error(f.elem(k).loc, "sourceComponent takes a Component, as in sourceComponent: Component { Text { } }, or a Component's id");
                    continue;
                };
                f.elem_mut(inner).from_component.clear();
                choices.push(inner);
                continue;
            }
            if !ke.attached_as.is_empty() || matches!(ke.kind.as_str(), "TapHandler" | "HoverHandler" | "DragHandler" | "WheelHandler" | "PinchHandler") {
                f.elem_mut(l).children.push(k);
                continue;
            }
            self.d.error(ke.loc, "a Loader holds what its sourceComponent makes; write this in a Component and name that");
        }

        // every name the choice can come to is one of them (or nothing at all)
        if let Some(s) = &source {
            let known: Vec<String> = choices.iter().map(|&c| f.elem(c).from_component.clone()).filter(|n| !n.is_empty()).collect();
            if !known.is_empty() && !self.names_known(s, &known) {
                return;
            }
        }

        let mut n = 0;
        for ch in choices {
            let fc = f.elem(ch).from_component.clone();
            let chloc = f.elem(ch).loc;
            let mut cond = if fc.is_empty() {
                Some(bool_lit(true, chloc)) // written inline: always this one
            } else if let Some(s) = &source {
                let mut ok = true;
                let c = picks(s, &fc, &mut ok);
                if !ok {
                    self.d.error(source_loc, "sourceComponent names a Component: its id, or a choice between ids, as in wide ? big : small");
                    return;
                }
                c
            } else {
                None
            };
            let Some(c) = cond.take() else { continue };
            let c = match &active {
                Some(a) => join("&&", clone_expr(a), c),
                None => c,
            };
            f.elem_mut(ch).attached_as.clear();
            let rep = Element {
                loc: chloc,
                repeat: true,
                kind: "if".into(),
                branch: n,
                loader_choice: true,
                repeat_cond: Some(Box::new(c)),
                repeat_model_loc: source_loc,
                children: vec![ch],
                ..Element::default()
            };
            n += 1;
            let rid = f.add_element(rep);
            f.elem_mut(l).children.push(rid);
        }
        if source.is_some() && n == 0 {
            self.d.error(source_loc, "sourceComponent names a Component written in this component, by its id");
        }
    }
}

fn dm_template(f: &File, e: ElemId, in_templates: &mut BTreeSet<String>) {
    let el = f.elem(e);
    if delegate_view_kind(&el.kind) || el.kind == "Repeater" || el.kind == "Instantiator" {
        for x in &el.props {
            if x.name == "model"
                && let Some(v) = &x.value
                && v.kind == ExprKind::Ident
            {
                in_templates.insert(v.text.clone());
            }
        }
    }
    for &ch in &el.children {
        dm_template(f, ch, in_templates);
    }
}

fn dm_walk(f: &File, e: ElemId, users: &mut Vec<ElemId>, models: &mut Vec<ElemId>, in_templates: &mut BTreeSet<String>) {
    let el = f.elem(e);
    if el.kind == "Component" {
        dm_template(f, e, in_templates);
        return; // a template, compiled where it is used
    }
    if delegate_view_kind(&el.kind) || el.kind == "Repeater" || el.kind == "Instantiator" {
        users.push(e);
    }
    if el.kind == "DelegateModel" {
        models.push(e);
    }
    for &ch in &el.children {
        dm_walk(f, ch, users, models, in_templates);
    }
}

pub fn ident(loc: Loc, text: &str) -> Expr {
    let mut x = Expr::new(ExprKind::Ident, loc);
    x.text = text.into();
    x
}

/// `l op r`, at l.
pub fn join(op: &str, l: Expr, r: Expr) -> Expr {
    let mut b = Expr::new(ExprKind::Binary, l.loc);
    b.op = op.into();
    b.a.push(l);
    b.a.push(r);
    b
}

/// `!x`, at x.
pub fn negate(x: Expr) -> Expr {
    let mut n = Expr::new(ExprKind::Unary, x.loc);
    n.op = "!".into();
    n.a.push(x);
    n
}
