//! Statements. One that cannot be translated is written as its C++ in a comment and
//! `rdil::todo_cxx!` (D77); the rest of the body goes on.

use super::expr::E;
use super::types::T;
use super::{R, Xl};
use crate::ast::{NodeId, k};

/// A string as a Rust literal's contents (one short line).
pub fn lit_escape(s: &str) -> String {
    short(s).replace('\\', "\\\\").replace('"', "\\\"")
}

/// A reason on one line, not too long for a comment or a literal.
pub fn short(s: &str) -> String {
    let first = s.lines().next().unwrap_or("").trim();
    let mut out: String = first.chars().take(140).collect();
    if out.len() < first.len() || s.lines().count() > 1 {
        out.push_str("...");
    }
    out
}

impl Xl<'_> {
    /// The statements of a compound statement, each on its lines (indented by
    /// `self.indent`), `ret` the type a `return` gives.
    pub fn block_body(&mut self, compound: NodeId, ret: &T) -> String {
        let mut out = String::new();
        let kids = if self.kind(compound) == k::COMPOUND { self.tree.kids(compound).to_vec() } else { vec![compound] };
        self.push_scope();
        for s in kids {
            self.stmt(s, ret, &mut out);
        }
        self.pop_scope();
        out
    }

    /// One statement, written to `out`.
    pub fn stmt(&mut self, id: NodeId, ret: &T, out: &mut String) {
        match self.try_stmt(id, ret) {
            Ok(text) => out.push_str(&text),
            Err(why) => {
                let p = self.pad();
                for l in self.cxx_text(id) {
                    out.push_str(&format!("{p}// C++: {}\n", l.trim_end()));
                }
                let here = self.tree.n(id);
                let place = format!("{}:{}", here.pfile.rsplit('/').next().unwrap_or(""), here.pline);
                let why = short(&why);
                self.fails.push(format!("{place}: {why}"));
                out.push_str(&format!("{p}rdil::todo_cxx!(\"{place}: {}\");\n", lit_escape(&why)));
            }
        }
    }

    fn try_stmt(&mut self, id: NodeId, ret: &T) -> R<String> {
        let p = self.pad();
        let n = self.tree.n(id).clone();
        let kids = self.parts(id);
        match n.kind {
            k::COMPOUND => {
                self.indent += 1;
                let b = self.block_body(id, ret);
                self.indent -= 1;
                Ok(format!("{p}{{\n{b}{p}}}\n"))
            }
            k::NULL_STMT => Ok(String::new()),
            k::DECL_STMT => {
                let mut s = String::new();
                for &v in &kids {
                    if self.kind(v) != k::VAR {
                        return Err("a declaration that is not a variable".into());
                    }
                    s.push_str(&self.var_decl(v)?);
                }
                Ok(s)
            }
            k::RETURN => {
                let Some(&e) = kids.first() else { return Ok(format!("{p}return;\n")) };
                let r = ret.clone();
                let r = match r {
                    T::Ref(x) if *x == T::String => T::Str,
                    r => r,
                };
                let (_, wrapped) = self.full(|me| me.wanted(e, &r), |c| c.clone())?;
                Ok(format!("{p}return {wrapped};\n"))
            }
            k::BREAK => Ok(format!("{p}break;\n")),
            k::CONTINUE => Ok(format!("{p}continue;\n")),
            k::IF => {
                if kids.iter().any(|&c| self.kind(c) == k::DECL_STMT || self.kind(c) == k::VAR) {
                    return Err("if with a declaration".into());
                }
                let c = kids.first().copied().ok_or("an if without a condition")?;
                let (_, cond) = self.full(|me| me.wanted(c, &T::Bool), |c| c.clone())?;
                let then = kids.get(1).copied().ok_or("an if without a body")?;
                let mut s = format!("{p}if {cond} {{\n");
                self.indent += 1;
                s.push_str(&self.block_body(then, ret));
                self.indent -= 1;
                if let Some(&els) = kids.get(2) {
                    if self.kind(els) == k::IF {
                        let inner = self.try_stmt(els, ret)?;
                        s.push_str(&format!("{p}}} else {}", inner.trim_start()));
                        return Ok(s);
                    }
                    s.push_str(&format!("{p}}} else {{\n"));
                    self.indent += 1;
                    s.push_str(&self.block_body(els, ret));
                    self.indent -= 1;
                }
                s.push_str(&format!("{p}}}\n"));
                Ok(s)
            }
            k::WHILE => {
                if kids.len() != 2 {
                    return Err("a while with a declaration".into());
                }
                let (_, cond) = self.full(|me| me.wanted(kids[0], &T::Bool), |c| c.clone())?;
                self.indent += 1;
                let b = self.block_body(kids[1], ret);
                self.indent -= 1;
                Ok(format!("{p}while {cond} {{\n{b}{p}}}\n"))
            }
            k::DO => {
                if kids.len() != 2 {
                    return Err("a do-while of an unusual shape".into());
                }
                if self.has_continue(kids[0]) {
                    return Err("continue in a do-while".into());
                }
                self.indent += 1;
                let b = self.block_body(kids[0], ret);
                let (_, cond) = self.full(|me| me.wanted(kids[1], &T::Bool), |c| c.clone())?;
                let pp = self.pad();
                self.indent -= 1;
                Ok(format!("{p}loop {{\n{b}{pp}if !({cond}) {{\n{pp}    break;\n{pp}}}\n{p}}}\n"))
            }
            k::FOR => {
                if kids.len() != 4 {
                    return Err("a for without all of init; condition; step".into());
                }
                let body = kids[3];
                if self.has_continue(body) {
                    return Err("continue in a for (its step would be skipped)".into());
                }
                self.push_scope();
                let mut s = format!("{p}{{\n");
                self.indent += 1;
                let init = self.try_stmt(kids[0], ret);
                let init = match init {
                    Ok(i) => i,
                    Err(e) => {
                        self.indent -= 1;
                        self.pop_scope();
                        return Err(e);
                    }
                };
                s.push_str(&init);
                let pp = self.pad();
                let cond = self.full(|me| me.wanted(kids[1], &T::Bool), |c| c.clone());
                let step = self.expr_stmt(kids[2]);
                let (cond, step) = match (cond, step) {
                    (Ok((_, c)), Ok(st)) => (c, st),
                    (Err(e), _) | (_, Err(e)) => {
                        self.indent -= 1;
                        self.pop_scope();
                        return Err(e);
                    }
                };
                s.push_str(&format!("{pp}while {cond} {{\n"));
                self.indent += 1;
                s.push_str(&self.block_body(body, ret));
                let ppp = self.pad();
                s.push_str(&format!("{ppp}{step};\n"));
                self.indent -= 2;
                self.pop_scope();
                s.push_str(&format!("{pp}}}\n{p}}}\n"));
                Ok(s)
            }
            k::FOR_RANGE => self.for_range(id, &kids, ret),
            k::SWITCH => self.switch(id, &kids, ret),
            _ if n.kind >= 100 && n.kind < 200 => {
                let s = self.expr_stmt(id)?;
                Ok(format!("{p}{s};\n"))
            }
            kd => Err(format!("C++ statement kind {kd}")),
        }
    }

    fn has_continue(&self, id: NodeId) -> bool {
        let mut found = false;
        // (a continue inside an inner loop is that loop's)
        fn walk(t: &crate::ast::Tree, id: NodeId, top: bool, found: &mut bool) {
            let kd = t.n(id).kind;
            if kd == k::CONTINUE {
                *found = true;
            }
            if !top && matches!(kd, k::FOR | k::WHILE | k::DO | k::FOR_RANGE) {
                return;
            }
            for &c in &t.n(id).kids {
                walk(t, c, false, found);
            }
        }
        walk(self.tree, id, true, &mut found);
        found
    }

    /// An expression used as a statement (no `;`).
    pub fn expr_stmt(&mut self, id: NodeId) -> R<String> {
        let b = self.tree.bare(id);
        let n = self.tree.n(b).clone();
        // `a, b` (a for's step `++i, --j`): one after the other
        if n.kind == k::BINARY && n.op == 33 {
            let kids = self.parts(b);
            if kids.len() == 2 {
                let x = self.expr_stmt(kids[0])?;
                let y = self.expr_stmt(kids[1])?;
                return Ok(format!("{x}; {y}"));
            }
        }
        // ++x / x++ / --x / x--
        if n.kind == k::UNARY && (1..=4).contains(&n.op) {
            let kids = self.parts(b);
            let x = *kids.first().ok_or("++ of nothing")?;
            let op = if matches!(n.op, 1 | 3) { "+=" } else { "-=" };
            let (_, text) = self.full(
                |me| {
                    let e = me.ex(x, None)?;
                    if !e.place {
                        return Err("++ of a temporary".into());
                    }
                    Ok(e)
                },
                |e: &E| {
                    let target = if matches!(e.ty, T::RefMut(_)) { format!("*{}", e.code) } else { e.code.clone() };
                    format!("{target} {op} 1")
                },
            )?;
            return Ok(text);
        }
        if n.kind == k::CALL && (n.name == "operator++" || n.name == "operator--") {
            return Err(format!("{} on a class", n.name));
        }
        let (e, text) = self.full(
            |me| me.ex(b, None),
            |e: &E| match &e.moved_from {
                // a builder chain on a place: the result goes back into it
                Some(p) => format!("{p} = {}", e.code),
                None => e.code.clone(),
            },
        )?;
        if e.moved_from.is_some() {
            return Ok(text);
        }
        // (a value nobody reads: said so, as C++ drops it)
        if matches!(e.ty, T::Unit) || n.kind == k::BINARY || n.kind == k::COMPOUND_ASSIGN || text.contains(".with_borrow_mut(") && text.contains(" = ") {
            Ok(text)
        } else {
            Ok(format!("let _ = {text}"))
        }
    }

    fn var_decl(&mut self, v: NodeId) -> R<String> {
        let p = self.pad();
        let n = self.tree.n(v).clone();
        let name = super::names::ident(&n.name);
        let mut ty = self.ty_of(v);
        let usr = self.decl_usr(v);
        if n.storage == 3
            && let T::ModelRows(row) = &ty
        {
            // `static dil::VecModel<T> m;`: the app's model, in a slot of its own (D78)
            let upper = super::names::snake_plain(&n.name).trim_start_matches("r#").to_uppercase();
            let cx = self.cx().ok_or(super::NO_CX)?.to_string();
            self.declare(&usr, &format!("rdil_ui::model::app_model({cx}, &{upper})"), ty.clone());
            return Ok(format!("{p}thread_local! {{\n{p}    static {upper}: rdil_ui::model::AppModelSlot<{}> = const {{ std::cell::Cell::new(None) }};\n{p}}}\n", row.rust()));
        }
        if n.storage == 3 {
            // a static local: a thread-local of its own, borrowed as a global is
            if !ty.known() {
                return Err(format!("the static `{}` of the C++ type `{}`", n.name, n.cty));
            }
            let init = self.tree.init_of(v);
            let value = match init {
                Some(i) => self.wanted(i, &ty)?,
                None => ty.default_value(),
            };
            let upper = super::names::snake_plain(&n.name).trim_start_matches("r#").to_uppercase();
            let g = super::Global { path: upper.clone(), ty: ty.clone(), constant: false, init: None };
            self.local_globals.insert(usr, g);
            return Ok(format!("{p}thread_local! {{\n{p}    static {upper}: std::cell::RefCell<{}> = std::cell::RefCell::new({value});\n{p}}}\n", ty.rust()));
        }
        // the initialiser: what is not a type reference (a char buffer's size is not one)
        let mut init = self.tree.init_of(v);
        if (n.cty.starts_with("char[") || n.cty.starts_with("char [") || n.ty.starts_with("char[") || n.ty.starts_with("char ["))
            && init.is_some_and(|i| self.kind(i) == k::INT_LIT)
        {
            init = None;
        }
        // `T& m = db();`: `m` is the accessor's thread-local, borrowed where it is used
        if (matches!(ty, T::Ref(_) | T::RefMut(_)) || n.ty.trim_end().ends_with('&'))
            && let Some(i) = init
            && let Some(a) = self.accessor_call(i)
        {
            self.aliases.insert(usr, a);
            return Ok(String::new());
        }
        // `auto* screen = &self;` -- the screen kept for later
        if let Some(i) = init {
            let b = self.tree.bare(i);
            if self.kind(b) == k::UNARY && self.tree.n(b).op == 5 {
                let inner = self.parts(b);
                if let Some(&x) = inner.first()
                    && let Ok(e) = self.ex(x, None)
                    && let T::View(c, m) = &e.ty
                {
                    self.asked_me.insert(c.clone());
                    self.declare(&usr, &name, T::Me(c.clone(), m.clone()));
                    return Ok(format!("{p}let {name} = {}.me();\n", e.code));
                }
            }
        }
        if !ty.known() {
            // `auto`, or a type a template leaves open: the initialiser's
            let Some(i) = init else { return Err(format!("`{}` of the C++ type `{}`", n.name, n.cty)) };
            let (e, text) = self.full(|me| me.ex(i, None), |e: &E| e.code.clone())?;
            let t = match e.ty {
                T::IntLit => T::I32,
                T::FloatLit => T::F64,
                T::StrLit => T::Str,
                t => t,
            };
            if !t.known() {
                return Err(format!("`{}` of the C++ type `{}`", n.name, n.cty));
            }
            if matches!(t, T::Me(..) | T::View(..)) {
                self.declare(&usr, &name, t);
                return Ok(format!("{p}let mut {name} = {text};\n"));
            }
            ty = t;
            let _ = &ty;
            self.declare(&usr, &name, ty.clone());
            return Ok(format!("{p}let mut {name} = {text};\n"));
        }
        if let T::View(..) | T::RefMut(_) = ty {
            // a reference kept in a variable
            if let Some(i) = init {
                let (e, text) = self.full(|me| me.ex(i, None), |e: &E| e.code.clone())?;
                if let T::RefMut(inner) = &ty
                    && e.place
                    && e.ty.base() == &**inner
                    && !matches!(e.ty, T::RefMut(_))
                {
                    if !self.globals_free(&text) {
                        return Err("a reference into a global kept in a variable".into());
                    }
                    self.declare(&usr, &name, ty.clone());
                    return Ok(format!("{p}let {name} = &mut {text};\n"));
                }
                self.declare(&usr, &name, e.ty.clone());
                return Ok(format!("{p}let mut {name} = {text};\n"));
            }
            return Err("a reference without its object".into());
        }
        let decl_t = match &ty {
            T::Ref(x) if **x == T::String => T::Str,
            t => t.clone(),
        };
        let code = match init {
            None => decl_t.default_value(),
            Some(i) => {
                // `T x(args)`: the constructor is the initialiser itself
                let (_, text) = self.full(|me| me.wanted(i, &decl_t), |c| c.clone())?;
                text
            }
        };
        let annot = match &decl_t {
            T::Named(_) | T::Fn(..) | T::Me(..) | T::Shared(_) | T::Ref(_) => String::new(),
            t => format!(": {}", t.rust()),
        };
        self.declare(&usr, &name, decl_t);
        Ok(format!("{p}let mut {name}{annot} = {code};\n"))
    }

    pub fn decl_usr(&self, id: NodeId) -> String {
        let n = self.tree.n(id);
        if n.usr.is_empty() { self.param_usr(id) } else { n.usr.clone() }
    }

    fn for_range(&mut self, _id: NodeId, kids: &[NodeId], ret: &T) -> R<String> {
        let p = self.pad();
        // [the loop variable, the range, the body]
        let var = kids.iter().copied().find(|&c| self.kind(c) == k::VAR).ok_or("a range-for without its variable")?;
        let body = *kids.last().ok_or("a range-for without a body")?;
        let range = kids.iter().copied().find(|&c| c != var && c != body).ok_or("a range-for without its range")?;
        let vn = self.tree.n(var).clone();
        let name = super::names::ident(&vn.name);
        let vt = self.ty_of(var);
        let (e, text) = self.full(|me| me.ex(range, None), |e: &E| e.code.clone())?;
        let (iter, elem) = match e.ty.base() {
            // `for (auto& x : v)`: changed in place
            T::Vec(x) if matches!(vt, T::RefMut(_)) => (format!("{}.iter_mut()", if e.place { text.clone() } else { format!("({text})") }), T::RefMut(x.clone())),
            T::Vec(x) => (format!("{}.iter()", if e.place { text.clone() } else { format!("({text})") }), T::Ref(x.clone())),
            T::Named(pth) => {
                let sig = self.index.method(pth, "iter").cloned().ok_or_else(|| format!("a range-for over {pth} (no iter() in rdil)"))?;
                let _ = sig;
                let elem = match &vt {
                    T::Ref(x) => T::Ref(x.clone()),
                    t => T::Ref(Box::new(t.clone())),
                };
                (format!("{text}.iter()"), elem)
            }
            T::Str | T::String if matches!(vt, T::RefMut(_)) => return Err("a string's bytes changed in place".into()),
            T::Str | T::String => (format!("{text}.bytes()"), T::U8),
            t => return Err(format!("a range-for over {}", t.rust())),
        };
        let usr = self.decl_usr(var);
        self.push_scope();
        let (bind, t) = match (&vt, &elem) {
            (T::Ref(_) | T::RefMut(_), _) => (name.clone(), elem.clone()),
            (t, T::Ref(x)) if t.is_copy() && **x == *t => (format!("&{name}"), t.clone()),
            (t, T::Ref(x)) if **x == *t => (name.clone(), elem.clone()),
            (t, _) => (name.clone(), t.clone()),
        };
        self.declare(&usr, &name, t);
        self.indent += 1;
        let b = self.block_body(body, ret);
        self.indent -= 1;
        self.pop_scope();
        Ok(format!("{p}for {bind} in {iter} {{\n{b}{p}}}\n"))
    }

    fn switch(&mut self, _id: NodeId, kids: &[NodeId], ret: &T) -> R<String> {
        let p = self.pad();
        if kids.len() != 2 || self.kind(kids[1]) != k::COMPOUND {
            return Err("a switch of an unusual shape".into());
        }
        let (e, subject) = self.full(|me| me.written(kids[0]), |e: &E| e.code.clone())?;
        let t = e.ty.clone();
        // case X: ... break;  -- each case's statements up to its break
        let mut arms: Vec<(Vec<String>, Vec<NodeId>)> = Vec::new();
        let mut default: Option<Vec<NodeId>> = None;
        let mut cur: Option<(Vec<String>, Vec<NodeId>, bool)> = None;
        let body = self.tree.kids(kids[1]).to_vec();
        let mut flatten = Vec::new();
        for s in body {
            // case A: case B: stmt -- nested
            let mut at = s;
            loop {
                let kd = self.kind(at);
                if kd == k::CASE {
                    let ck = self.parts(at);
                    let v = self.ex(ck[0], Some(&t))?;
                    let v = self.coerce(&v, &t).unwrap_or(v.code);
                    flatten.push((Some(v), None));
                    at = *ck.last().ok_or("an empty case")?;
                    continue;
                }
                if kd == k::DEFAULT {
                    flatten.push((None, Some(true)));
                    at = *self.parts(at).last().ok_or("an empty default")?;
                    continue;
                }
                flatten.push((None, None));
                let last = flatten.len() - 1;
                flatten[last] = (Some(format!("\u{1}{at}")), None);
                break;
            }
        }
        for (label, is_default) in flatten {
            match (label, is_default) {
                (None, Some(true)) => {
                    if let Some((labels, stmts, d)) = cur.take() {
                        if !stmts.is_empty() {
                            return Err("a case falling through into default".into());
                        }
                        cur = Some((labels, stmts, d || true));
                    } else {
                        cur = Some((Vec::new(), Vec::new(), true));
                    }
                }
                (Some(l), _) if l.starts_with('\u{1}') => {
                    let sid: NodeId = l[1..].parse().unwrap_or(0);
                    let c = cur.as_mut().ok_or("a statement before any case")?;
                    c.1.push(sid);
                    if self.kind(sid) == k::BREAK || self.kind(sid) == k::RETURN {
                        let (labels, mut stmts, d) = cur.take().unwrap_or_default();
                        if self.kind(sid) == k::BREAK {
                            stmts.pop();
                        }
                        if d {
                            default = Some(stmts.clone());
                        }
                        if !labels.is_empty() {
                            arms.push((labels, stmts));
                        }
                    }
                }
                (Some(l), _) => match cur.as_mut() {
                    Some(c) if c.1.is_empty() => c.0.push(l),
                    Some(_) => return Err("a case falling through".into()),
                    None => cur = Some((vec![l], Vec::new(), false)),
                },
                _ => {}
            }
        }
        if let Some((labels, stmts, d)) = cur
            && (!labels.is_empty() || d)
        {
            if d {
                default = Some(stmts.clone());
            }
            if !labels.is_empty() {
                arms.push((labels, stmts));
            }
        }
        let mut s = format!("{p}match {subject} {{\n");
        for (labels, stmts) in &arms {
            s.push_str(&format!("{p}    {} => {{\n", labels.join(" | ")));
            self.indent += 2;
            self.push_scope();
            for &st in stmts {
                self.stmt(st, ret, &mut s);
            }
            self.pop_scope();
            self.indent -= 2;
            s.push_str(&format!("{p}    }}\n"));
        }
        s.push_str(&format!("{p}    _ => {{\n"));
        if let Some(d) = default {
            self.indent += 2;
            self.push_scope();
            for st in d {
                self.stmt(st, ret, &mut s);
            }
            self.pop_scope();
            self.indent -= 2;
        }
        s.push_str(&format!("{p}    }}\n{p}}}\n"));
        Ok(s)
    }
}

impl Xl<'_> {
    /// Whether a translated expression borrows none of the app's globals (a reference into
    /// one cannot outlive its `with_borrow_mut`).
    pub fn globals_free(&self, text: &str) -> bool {
        !text.contains(".with_borrow_mut(")
    }
}
