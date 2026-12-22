//! The row struct of a ListModel (dil_sema.cpp 15744, list_model_struct): one field per
//! role, typed by what is written into it, worked out from the literals alone -- its
//! ListElements, and every append(), insert(), set() and setProperty() on it in the file.
//!
//! dilc keeps pointers to the nested rows' struct literals and names them as their struct
//! once it is made. Here that is two steps: everything is worked out with the File only
//! read, the literals to name recorded by address (an identity, never dereferenced); then
//! the structs go in and the literals are named, nothing having moved in between.

use super::run::Sema;
use crate::ast::{Block, ElemId, Expr, ExprKind, FieldDecl, File, StmtKind, StructDecl, Type, TypeKind, Unit};
use crate::diag::Loc;
use std::collections::HashMap;

/// One role: 'i' int, 'r' real, 'b' bool, 's' string, 'e' enum, 'l' a list of plain
/// values, 'n' a nested model.
struct Role<'f> {
    name: String,
    loc: Loc,
    kind: u8,
    /// 'l': its values' kind
    elem: u8,
    en: String,
    /// every string written parses as a colour
    colors: bool,
    /// 'n': every row written into it, as struct literals
    nested: Vec<&'f Expr>,
}

/// What the read-only step decided.
enum Outcome {
    /// nothing to do (said why, or nothing to say)
    Nothing,
    /// the rows are a named struct
    Named(String),
    /// these structs, in this order, the model's last; and the literals to name
    Made(Vec<StructDecl>, HashMap<*const Expr, String>),
}

struct Lit<'f> {
    f: &'f File,
}

impl<'f> Lit<'f> {
    /// The kind a literal says: one of Role's, or 0 when it says none.
    fn kind_of_lit(&self, v0: &'f Expr, en: &mut String, colour: &mut bool, elem: &mut u8) -> u8 {
        let mut v = v0;
        if v.kind == ExprKind::Unary && (v.op == "-" || v.op == "+") && v.a.len() == 1 {
            v = &v.a[0];
        }
        let same = std::ptr::eq(v, v0);
        if v.kind == ExprKind::Number && v.unit == Unit::None {
            return if v.is_int { b'i' } else { b'r' };
        }
        if v.kind == ExprKind::BoolLit && v0.kind == ExprKind::BoolLit {
            return b'b';
        }
        // a string is a string
        if v.kind == ExprKind::StringLit && v0.kind == ExprKind::StringLit && v.op.is_empty() && v.parts.is_empty() {
            *colour = false;
            return b's';
        }
        // dTr("Apple") in a ListElement: a string
        if same
            && v.kind == ExprKind::Call
            && v.object.is_none()
            && v.qual.is_empty()
            && matches!(v.text.as_str(), "dTr" | "dTranslate" | "DT_NOOP" | "DT_TRANSLATE_NOOP")
            && v.a.first().is_some_and(|x| x.kind == ExprKind::StringLit)
        {
            *colour = false;
            return b's';
        }
        if v.kind == ExprKind::Member && v.a.len() == 1 && v.a[0].kind == ExprKind::Ident && v.a[0].text.as_bytes().first().is_some_and(u8::is_ascii_uppercase) {
            // Math.PI is a number, Dil.AlignLeft an int
            let base = &v.a[0].text;
            if base == "Math" {
                return b'r';
            }
            if base == "Dil" {
                return b'i';
            }
            if !same {
                return 0;
            }
            let known = self.f.enums.iter().any(|ed| &ed.name == base) || self.f.components.iter().any(|fc| &fc.name == base);
            if !known {
                return 0;
            }
            *en = base.clone();
            return b'e';
        }
        if v.kind == ExprKind::ListLit && same {
            if v.a.is_empty() {
                return 0;
            }
            if v.a.iter().all(|x| x.kind == ExprKind::StructLit && (x.text.is_empty() || x.text == "ListElement")) {
                return b'n';
            }
            let mut k = 0u8;
            for x in &v.a {
                let (mut e2, mut c2, mut l2) = (String::new(), false, 0);
                let xk = self.kind_of_lit(x, &mut e2, &mut c2, &mut l2);
                if !matches!(xk, b'i' | b'r' | b'b' | b's') {
                    return 0;
                }
                k = if (k == b'i' && xk == b'r') || (k == b'r' && xk == b'i') {
                    b'r'
                } else if k != 0 {
                    if k == xk { k } else { b'?' }
                } else {
                    xk
                };
                if k == b'?' {
                    return 0;
                }
            }
            *elem = k;
            return b'l';
        }
        0
    }

    fn literal(&self, v: &'f Expr) -> bool {
        let (mut en, mut c, mut l) = (String::new(), false, 0);
        self.kind_of_lit(v, &mut en, &mut c, &mut l) != 0
    }
}

impl Sema<'_> {
    /// One role written: added, widened (int to real), or refused when it is something
    /// else elsewhere.
    fn add_role<'f>(&mut self, lit: &Lit<'f>, roles: &mut Vec<Role<'f>>, name: &str, v: &'f Expr, loc: Loc, where_: &str) -> bool {
        let (mut en, mut colour, mut elem) = (String::new(), false, 0u8);
        let kind = lit.kind_of_lit(v, &mut en, &mut colour, &mut elem);
        if kind == 0 {
            self.d.error(loc, format!("{where_}'{name}' is a literal: a number, a string, true or false, an enum's value, a list of those or a list of rows"));
            return false;
        }
        let r = match roles.iter().rposition(|x| x.name == name) {
            None => {
                roles.push(Role { name: name.into(), loc, kind, elem, en: en.clone(), colors: true, nested: Vec::new() });
                roles.last_mut().expect("pushed")
            }
            Some(i) => {
                let r = &mut roles[i];
                if matches!(r.kind, b'i' | b'r') && matches!(kind, b'i' | b'r') {
                    if kind == b'r' {
                        r.kind = b'r';
                    }
                } else if r.kind == b'l' && kind == b'l' && ((r.elem == b'i' && elem == b'r') || (r.elem == b'r' && elem == b'i')) {
                    r.elem = b'r';
                } else if r.kind != kind || r.en != en || (kind == b'l' && r.elem != elem) {
                    let what = match kind {
                        b's' => "a string".to_string(),
                        b'b' => "a bool".into(),
                        b'e' => format!("a {en}"),
                        b'l' => "a list".into(),
                        b'n' => "a list of rows".into(),
                        _ => "a number".into(),
                    };
                    self.d.error(loc, format!("'{name}' is written as {what} here and as something else elsewhere; a role holds one type"));
                    return false;
                }
                r
            }
        };
        if kind == b's' && !colour {
            r.colors = false;
        }
        if kind == b'n' {
            r.nested.extend(v.a.iter());
        }
        true
    }

    /// A field's type, from its role (and the nested struct it names, made first).
    #[allow(clippy::too_many_arguments)]
    fn role_field<'f>(&mut self, lit: &Lit<'f>, r: &Role<'f>, nested_name: impl FnOnce() -> String, out: &mut Vec<StructDecl>, names: &mut HashMap<*const Expr, String>, lm_loc: Loc, imported: bool) -> FieldDecl {
        let ty = match r.kind {
            b'n' => Type::list_of(Type::named(&self.nested_struct(lit, &nested_name(), &r.nested, out, names, lm_loc, imported))),
            b'l' => Type::list_of(Type::of(match r.elem {
                b'i' => TypeKind::Int,
                b'r' => TypeKind::Real,
                b'b' => TypeKind::Bool,
                _ => TypeKind::String,
            })),
            b'i' => Type::of(TypeKind::Int),
            b'r' => Type::of(TypeKind::Real),
            b'b' => Type::of(TypeKind::Bool),
            b'e' => Type::named(&r.en),
            _ if r.colors => Type::of(TypeKind::Color),
            _ => Type::of(TypeKind::String),
        };
        FieldDecl { loc: r.loc, name: r.name.clone(), ty, cxx: r.name.clone() }
    }

    /// A nested model's rows: a struct of their own, made the same way, and each row literal
    /// named as it.
    #[allow(clippy::too_many_arguments)]
    fn nested_struct<'f>(&mut self, lit: &Lit<'f>, name: &str, lits: &[&'f Expr], out: &mut Vec<StructDecl>, names: &mut HashMap<*const Expr, String>, lm_loc: Loc, imported: bool) -> String {
        let mut nr: Vec<Role<'f>> = Vec::new();
        for &x in lits {
            for (k, v) in x.a.iter().enumerate().take(x.fields.len()) {
                self.add_role(lit, &mut nr, &x.fields[k], v, v.loc, "a nested row's ");
            }
        }
        let mut sd = StructDecl { loc: lm_loc, name: name.into(), cxx: name.into(), imported, ..StructDecl::default() };
        for r in &nr {
            let stem = name[..name.len() - 3].to_string();
            let rn = r.name.clone();
            let fd = self.role_field(lit, r, || format!("{stem}_{rn}Row"), out, names, lm_loc, imported);
            sd.fields.push(fd);
        }
        for &x in lits {
            names.insert(x as *const Expr, name.to_string());
        }
        out.push(sd);
        name.to_string()
    }

    pub fn list_model_struct(&mut self, f: &mut File, ci: usize, lm: ElemId) {
        let outcome = self.list_model_rows(f, ci, lm);
        match outcome {
            Outcome::Nothing => {}
            Outcome::Named(n) => f.elem_mut(lm).row_struct_name = n,
            Outcome::Made(structs, names) => {
                let row = structs.last().map(|s| s.name.clone()).unwrap_or_default();
                if !names.is_empty() {
                    name_literals(f, ci, lm, &names);
                }
                f.elem_mut(lm).row_struct_name = row;
                f.structs.extend(structs);
            }
        }
    }

    fn list_model_rows(&mut self, f: &File, ci: usize, lm: ElemId) -> Outcome {
        let lit = Lit { f };
        let l = f.elem(lm);
        let c = &f.components[ci];
        if l.id.is_empty() {
            self.d.error(l.loc, "a ListModel needs an id, which is how a Repeater or a view names it");
            return Outcome::Nothing;
        }
        if let Some(rt) = l.props.iter().find(|a| a.name == "rowType") {
            match &rt.value {
                Some(v) if v.kind == ExprKind::Ident => return Outcome::Named(v.text.clone()), // checked as the struct it names
                _ => {
                    self.d.error(rt.loc, "'rowType' names a struct, as in rowType: Fruit");
                    return Outcome::Nothing;
                }
            }
        }
        let mut roles: Vec<Role> = Vec::new();
        let mut rows = 0;
        for &ch in &l.children {
            let ce = f.elem(ch);
            if ce.kind != "ListElement" {
                continue; // said when the ListModel is checked
            }
            rows += 1;
            for a in &ce.props {
                if let Some(v) = &a.value {
                    self.add_role(&lit, &mut roles, &a.name, v, a.loc, "a ListElement's ");
                }
            }
        }

        // what the file writes into it: append(row), insert(i, row), set(i, row) and
        // setProperty(i, "role", value), each wherever it is written
        let mut w = Writes { id: &l.id, given: Vec::new(), one: Vec::new() };
        for func in &c.funcs {
            if !func.params.iter().any(|p| p.name == l.id) {
                w.blk(&func.body.stmts);
            }
        }
        if let Some(r) = c.root {
            w.el(f, r);
        }
        let Writes { given, one, .. } = w;

        // a row given as a named struct names the rows, when nothing else does
        if rows == 0
            && let Some(g) = given.iter().find(|g| g.kind == ExprKind::StructLit && !g.text.is_empty() && g.text != "ListElement")
        {
            return Outcome::Named(g.text.clone());
        }
        // values that are not literals say nothing here
        let mut unknown: Vec<(String, Loc)> = Vec::new();
        for &g in &given {
            if g.kind != ExprKind::StructLit {
                continue;
            }
            for (k, v) in g.a.iter().enumerate().take(g.fields.len()) {
                if lit.literal(v) {
                    self.add_role(&lit, &mut roles, &g.fields[k], v, v.loc, "");
                } else {
                    unknown.push((g.fields[k].clone(), v.loc));
                }
            }
        }
        for (name, v) in &one {
            if lit.literal(v) {
                self.add_role(&lit, &mut roles, name, v, v.loc, "");
            } else {
                unknown.push((name.clone(), v.loc));
            }
        }
        for (name, loc) in &unknown {
            if !roles.iter().any(|r| &r.name == name) {
                self.d.error(
                    *loc,
                    format!("'{name}' is never written as a literal, so nothing says what {}'s rows hold in it; name the rows' struct, as in rowType: Row", l.id),
                );
                return Outcome::Nothing;
            }
        }
        if roles.is_empty() {
            self.d.error(
                l.loc,
                format!(
                    "a ListModel with no ListElement takes what its rows hold from what it is given -- {}.append({{ name: \"x\" }}) with literals -- or from a struct it names: rowType: Row, or {}.append(Row {{ ... }})",
                    l.id, l.id
                ),
            );
            return Outcome::Nothing;
        }
        let mut out = Vec::new();
        let mut names = HashMap::new();
        let sname = format!("{}_{}Row", c.name, l.id);
        let mut sd = StructDecl { loc: l.loc, name: sname.clone(), cxx: sname.clone(), imported: c.imported, ..StructDecl::default() };
        for r in &roles {
            let stem = format!("{}_{}_{}Row", c.name, l.id, r.name);
            let fd = self.role_field(&lit, r, || stem, &mut out, &mut names, l.loc, c.imported);
            sd.fields.push(fd);
        }
        out.push(sd);
        Outcome::Made(out, names)
    }
}

/// The calls that write into the model, found with the shadows dilc honours (dilc review
/// 2026-10-18 and pass 2).
struct Writes<'f, 'i> {
    id: &'i str,
    /// rows given whole
    given: Vec<&'f Expr>,
    /// setProperty's
    one: Vec<(String, &'f Expr)>,
}

impl<'f> Writes<'f, '_> {
    fn ex(&mut self, x: &'f Expr) {
        if x.kind == ExprKind::Call
            && let Some(o) = &x.object
            && o.kind == ExprKind::Ident
            && o.text == self.id
            && !x.a.is_empty()
        {
            if x.text == "append" || x.text == "insert" || (x.text == "set" && x.a.len() == 2) {
                self.given.push(x.a.last().expect("not empty"));
            }
            // a plain literal names the role; an interpolated string is no role name
            if x.text == "setProperty" && x.a.len() == 3 && x.a[1].kind == ExprKind::StringLit && x.a[1].op.is_empty() {
                self.one.push((x.a[1].text.clone(), &x.a[2]));
            }
        }
        if let Some(o) = &x.object {
            self.ex(o);
        }
        for a in &x.a {
            self.ex(a);
        }
    }

    fn blk(&mut self, b: &'f Block) {
        for st in b {
            if st.kind == StmtKind::Let && st.name == self.id {
                return; // the statements after it read the local
            }
            for x in [&st.target, &st.value, &st.end].into_iter().flatten() {
                self.ex(x);
            }
            if st.kind == StmtKind::For && st.name == self.id {
                continue; // its body reads the loop variable
            }
            self.blk(&st.body);
            self.blk(&st.else_body);
        }
    }

    fn el(&mut self, f: &'f File, e: ElemId) {
        let el = f.elem(e);
        // a block whose row, variable or own property is named like the model hides it
        if el.repeat && (el.repeat_row == self.id || el.repeat_var == self.id) {
            return;
        }
        if el.block_props.iter().any(|bp| bp.name == self.id) {
            return;
        }
        for h in &el.handlers {
            if !h.param_names.iter().any(|p| p == self.id) {
                self.blk(&h.body.stmts);
            }
        }
        // functions written on a child element: still on it at this point
        for func in &el.local_func_decls {
            if !func.params.iter().any(|p| p.name == self.id) {
                self.blk(&func.body.stmts);
            }
        }
        for &ch in &el.children {
            self.el(f, ch);
        }
    }
}

/// Every struct literal recorded by address gets the name of its struct.
fn name_literals(f: &mut File, ci: usize, lm: ElemId, names: &HashMap<*const Expr, String>) {
    fn expr(x: &mut Expr, names: &HashMap<*const Expr, String>) {
        if let Some(n) = names.get(&(x as *const Expr)) {
            x.text = n.clone();
        }
        if let Some(o) = &mut x.object {
            expr(o, names);
        }
        for a in &mut x.a {
            expr(a, names);
        }
    }
    fn blk(b: &mut Block, names: &HashMap<*const Expr, String>) {
        for st in b.iter_mut() {
            for x in [&mut st.target, &mut st.value, &mut st.end].into_iter().flatten() {
                expr(x, names);
            }
            blk(&mut st.body, names);
            blk(&mut st.else_body, names);
        }
    }
    fn el(f: &mut File, e: ElemId, names: &HashMap<*const Expr, String>) {
        let em = f.elem_mut(e);
        for a in &mut em.props {
            if let Some(v) = &mut a.value {
                expr(v, names);
            }
        }
        for h in &mut em.handlers {
            blk(&mut h.body.stmts, names);
        }
        for func in &mut em.local_func_decls {
            blk(&mut func.body.stmts, names);
        }
        for ch in f.elem(e).children.clone() {
            el(f, ch, names);
        }
    }
    el(f, lm, names);
    for func in &mut f.components[ci].funcs {
        blk(&mut func.body.stmts, names);
    }
    if let Some(r) = f.components[ci].root {
        el(f, r, names);
    }
}
