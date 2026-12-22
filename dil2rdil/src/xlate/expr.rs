//! Expressions.

use super::names::{snake, snake_plain, string_lit};
use super::types::{T, of_rust};
use super::{R, Xl};
use crate::ast::{NodeId, k};
use crate::index::Sig;

/// A translated expression: its Rust, its type, and whether it names a place (a variable,
/// a field) that can be written or borrowed.
/// The C library's names reached as `std::` too (`std::snprintf`).
const C_FNS: &[&str] = &["snprintf", "sprintf", "printf", "fprintf", "fabs", "isnan", "isinf", "isfinite", "strtod", "atof", "atoi", "atol", "atoll", "strlen", "strcmp", "time", "asin", "acos", "atan", "atan2", "fmod", "hypot", "fmin", "fmax", "log10", "log2", "cbrt", "sinh", "cosh", "tanh", "labs", "llabs"];

/// A printf format as Rust's: the format string, and for each argument its conversion
/// (`c` a char from a number, `*` a precision argument, `s`, `f`, `d`, `x`).
pub fn printf_format(f: &str) -> R<(String, Vec<char>)> {
    let mut out = String::new();
    let mut kinds = Vec::new();
    let mut it = f.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '{' => out.push_str("{{"),
            '}' => out.push_str("}}"),
            '%' => {
                if it.peek() == Some(&'%') {
                    it.next();
                    out.push('%');
                    continue;
                }
                let mut flags = String::new();
                while let Some(&x) = it.peek() {
                    if "-+0 #".contains(x) {
                        flags.push(x);
                        it.next();
                    } else {
                        break;
                    }
                }
                let mut width = String::new();
                while let Some(&x) = it.peek().filter(|x| x.is_ascii_digit()) {
                    width.push(x);
                    it.next();
                }
                let mut prec: Option<String> = None;
                if it.peek() == Some(&'.') {
                    it.next();
                    let mut p = String::new();
                    if it.peek() == Some(&'*') {
                        it.next();
                        p.push('*');
                    } else {
                        while let Some(&x) = it.peek().filter(|x| x.is_ascii_digit()) {
                            p.push(x);
                            it.next();
                        }
                        if p.is_empty() {
                            p.push('0');
                        }
                    }
                    prec = Some(p);
                }
                while let Some(&x) = it.peek() {
                    if "hlLqjzt".contains(x) {
                        it.next();
                    } else {
                        break;
                    }
                }
                let conv = it.next().ok_or("a format ending in %")?;
                if flags.contains('#') || flags.contains(' ') {
                    return Err(format!("the printf flag in %{flags}{conv}"));
                }
                let mut spec = String::new();
                if flags.contains('-') {
                    spec.push('<');
                } else if !width.is_empty() && matches!(conv, 'd' | 'i' | 'u' | 'f' | 'x' | 'X') {
                    spec.push('>');
                }
                if flags.contains('+') {
                    spec.push('+');
                }
                if flags.contains('0') && !flags.contains('-') {
                    spec.clear();
                    if flags.contains('+') {
                        spec.push('+');
                    }
                    spec.push('0');
                }
                spec.push_str(&width);
                match &prec {
                    Some(p) if p == "*" => {
                        spec.push_str(".*");
                        kinds.push('*');
                    }
                    Some(p) => {
                        if matches!(conv, 'd' | 'i' | 'u' | 'x' | 'X') {
                            return Err(format!("an integer precision (%.{p}{conv})"));
                        }
                        spec.push('.');
                        spec.push_str(p);
                    }
                    None if matches!(conv, 'f' | 'F') => spec.push_str(".6"),
                    None => {}
                }
                match conv {
                    'd' | 'i' | 'u' => kinds.push('d'),
                    'f' | 'F' => kinds.push('f'),
                    's' => kinds.push('s'),
                    'c' => kinds.push('c'),
                    'x' => {
                        spec.push('x');
                        kinds.push('x');
                    }
                    'X' => {
                        spec.push('X');
                        kinds.push('x');
                    }
                    other => return Err(format!("the printf conversion %{other} (no Rust twin)")),
                }
                if spec.is_empty() {
                    out.push_str("{}");
                } else {
                    out.push_str(&format!("{{:{spec}}}"));
                }
            }
            c => out.push(c),
        }
    }
    Ok((out, kinds))
}

#[derive(Clone, Debug)]
pub struct E {
    pub code: String,
    pub ty: T,
    pub place: bool,
    /// a chain of builder calls (rdil's methods taking `self`) started on this place: a
    /// statement of it assigns the result back (`body = body.field(..).field(..)`), as the
    /// C++ changed the object itself
    pub moved_from: Option<String>,
}

impl E {
    pub fn new(code: impl Into<String>, ty: T) -> E {
        E { code: code.into(), ty, place: false, moved_from: None }
    }

    pub fn place(code: impl Into<String>, ty: T) -> E {
        E { code: code.into(), ty, place: true, moved_from: None }
    }
}

/// The wrapping method for `op` on an unsigned type (C++'s unsigned arithmetic is modulo
/// 2^n), None for anything else.
fn wrapping(t: &T, op: &str) -> Option<&'static str> {
    if !matches!(t, T::U8 | T::U16 | T::U32 | T::U64 | T::Usize) {
        return None;
    }
    match op {
        "+" => Some("wrapping_add"),
        "-" => Some("wrapping_sub"),
        "*" => Some("wrapping_mul"),
        _ => None,
    }
}

fn paren(s: &str) -> String {
    if s.starts_with('"') && s.ends_with('"') && s.len() >= 2 && !s[1..s.len() - 1].contains('"') {
        return s.to_string();
    }
    let simple = s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == ':') || (s.ends_with(')') && !s.starts_with('(') && !s.contains(' '));
    if simple { s.to_string() } else { format!("({s})") }
}

fn lit_float(code: &str) -> String {
    if code.contains('.') || code.contains('e') || code.contains('E') { code.to_string() } else { format!("{code}.0") }
}

/// The crate a Rust path is in (`rdil_net::Response` -> rdil_net).
fn krate(path: &str) -> String {
    path.split("::").next().unwrap_or("").to_string()
}

impl Xl<'_> {
    /// `e` as a `to`.
    pub fn coerce(&self, e: &E, to: &T) -> R<String> {
        let from = &e.ty;
        let c = &e.code;
        if from == to {
            // (C++ copies what it passes by value; a place of a type that is not Copy is
            // cloned rather than moved out of)
            if e.place && !to.is_copy() && self.clones(to) && !matches!(to, T::View(..) | T::Fn(..)) && c != "self" {
                return Ok(format!("{}.clone()", paren(c)));
            }
            return Ok(c.clone());
        }
        if from.rust() == to.rust() && from.known() && !matches!(from, T::IntLit | T::FloatLit | T::StrLit) {
            return Ok(c.clone());
        }
        Ok(match (from, to) {
            (_, T::Unknown(s)) => return Err(format!("a value of the C++ type `{s}`")),
            (T::Unknown(s), _) => return Err(format!("a value of the C++ type `{s}`")),
            (T::IntLit, t) if t.is_int() => c.clone(),
            (T::IntLit, t) if t.is_float() => lit_float(c),
            (T::FloatLit, t) if t.is_float() => c.clone(),
            (a, b) if a.is_num() && b.is_num() => format!("({c}) as {}", b.rust()),
            // an ASCII char literal against a byte: a byte literal
            (T::Char, T::U8) if c.len() >= 3 && c.starts_with('\'') && c.ends_with('\'') && c.is_ascii() => format!("b{c}"),
            (T::Char, b) if b.is_int() => format!("({c}) as {}", b.rust()),
            (a, T::Char) if a.is_int() => format!("char::from(({c}) as u8)"),
            (T::StrLit | T::Str, T::String) => format!("{}.to_string()", paren(c)),
            (T::StrLit, T::Str) => c.clone(),
            (T::String, T::Str) => {
                if e.place {
                    format!("&{c}")
                } else {
                    format!("{}.as_str()", paren(c))
                }
            }
            (T::RefMut(a), T::Str) if **a == T::String => format!("{}.as_str()", paren(c)),
            (T::RefMut(a), T::String) if **a == T::String => format!("{}.clone()", paren(c)),
            (T::Ref(a) | T::RefMut(a), b) if **a == *b && b.is_copy() => format!("*{}", paren(c)),
            (T::Ref(a) | T::RefMut(a), b) if **a == *b => {
                if self.clones(b) {
                    format!("{}.clone()", paren(c))
                } else {
                    return Err(format!("a copy of {} (not Clone in rdil)", b.rust()));
                }
            }
            (a, T::Ref(b)) if *a == **b => {
                if e.place {
                    format!("&{c}")
                } else {
                    format!("&{}", paren(c))
                }
            }
            (a, T::RefMut(b)) if *a == **b => {
                if e.place {
                    format!("&mut {c}")
                } else {
                    return Err("a temporary where a place is wanted".into());
                }
            }
            (T::RefMut(a), T::Ref(b)) if a == b => format!("&*{c}"),
            (T::Ref(a), T::Ref(b)) if **a == T::String && **b == T::Str => c.clone(),
            (T::String, T::Ref(b)) if **b == T::Str => format!("&{c}"),
            (a, T::Bool) if a.is_int() => format!("{} != 0", paren(c)),
            (T::Named(p), b) if b.is_num() && self.model.enums.values().any(|e| e == p) => format!("({}) as {}", paren(c), b.rust()),
            (T::Me(a, _), T::Me(b, _)) if a == b => c.clone(),
            (T::View(a, _), T::View(b, _)) if a == b => c.clone(),
            (T::Named(a), T::Named(b)) if a == b => c.clone(),
            (T::Vec(a), T::Ref(b)) if matches!(&**b, T::Vec(x) if x == a) => format!("&{c}"),
            (T::Named(a), T::Opt(b)) if matches!(&**b, T::Named(x) if x == a) => format!("Some({c})"),
            (a, T::Opt(b)) if *a == **b => format!("Some({c})"),
            (a, b) => return Err(format!("{} where {} is wanted", a.rust(), b.rust())),
        })
    }

    /// Whether rdil's (or the app's) type can be cloned.
    pub fn clones(&self, t: &T) -> bool {
        match t {
            T::String | T::Vec(_) | T::BTreeMap(..) | T::HashMap(..) | T::BTreeSet(_) | T::Opt(_) | T::Shared(_) => true,
            T::Named(p) if p.starts_with("crate::") => self.model.clone_structs.contains(p) || self.model.enums.values().any(|e| e == p) || !self.model.structs.values().any(|(sp, _)| sp == p),
            T::Named(p) => self.index.has_trait(p, "Clone"),
            t => t.is_copy(),
        }
    }

    /// The node translated and made a `want`.
    pub fn wanted(&mut self, id: NodeId, want: &T) -> R<String> {
        let e = self.ex(id, Some(want))?;
        self.coerce(&e, want)
    }

    /// The node at the type C++ converted it to (an implicit conversion's node carries it).
    pub fn written(&mut self, id: NodeId) -> R<E> {
        let t = self.ty_of(id);
        let inner = self.tree.bare(id);
        let e = self.ex(inner, Some(&t))?;
        if !t.known() || matches!(t, T::Ref(_) | T::RefMut(_)) || matches!(e.ty, T::View(..) | T::Me(..)) {
            return Ok(e);
        }
        let ty = match (&e.ty, &t) {
            // a literal stays one: it adapts to the other side
            (T::IntLit | T::FloatLit, _) | (T::StrLit, T::Str) => return Ok(e),
            (T::Str, T::String) | (T::StrLit, T::String) => return Ok(e),
            _ => t.clone(),
        };
        let code = self.coerce(&e, &ty)?;
        Ok(E { place: e.place && code == e.code, code, ty, moved_from: e.moved_from })
    }

    pub fn ex(&mut self, id: NodeId, want: Option<&T>) -> R<E> {
        let id = self.tree.bare(id);
        let n = self.tree.n(id).clone();
        let kids = self.parts(id);
        match n.kind {
            k::PAREN => {
                let e = self.ex(kids[0], want)?;
                Ok(E { code: format!("({})", e.code), ..e })
            }
            k::INT_LIT => {
                let t = n.toks.first().cloned().unwrap_or_default();
                let t = t.trim_end_matches(['u', 'U', 'l', 'L']).replace('\'', "_");
                Ok(E::new(t, T::IntLit))
            }
            k::FLOAT_LIT => {
                let t = n.toks.first().cloned().unwrap_or_default();
                let f32_ = t.ends_with(['f', 'F']);
                let t = t.trim_end_matches(['f', 'F', 'l', 'L']).to_string();
                Ok(E::new(lit_float(&t), if f32_ { T::F32 } else { T::FloatLit }))
            }
            k::STRING_LIT => {
                // a raw string, whole
                if n.toks.len() == 1 && n.toks[0].contains("R\"") {
                    let l = string_lit(&n.toks[0]).ok_or("a raw string literal of an unusual shape")?;
                    return Ok(E::new(l, T::StrLit));
                }
                // adjacent literals are one ("a" "b"); their bytes are UTF-8 together
                let mut bytes = Vec::new();
                for t in &n.toks {
                    let b = super::names::cxx_lit_bytes(t).ok_or_else(|| format!("the string literal {}", super::stmt::short(t)))?;
                    bytes.extend(b);
                }
                let s = String::from_utf8(bytes).map_err(|_| format!("the string literal {} (not UTF-8)", super::stmt::short(&n.toks.join(" "))))?;
                Ok(E::new(super::names::rust_str_lit(&s), T::StrLit))
            }
            k::CHAR_LIT => {
                let t = n.toks.first().cloned().unwrap_or_default();
                Ok(E::new(t, T::Char))
            }
            k::BOOL_LIT => Ok(E::new(n.toks.first().cloned().unwrap_or_else(|| "false".into()), T::Bool)),
            k::NULLPTR => match want {
                Some(T::Opt(_)) => Ok(E::new("None", want.cloned().unwrap_or(T::Unit))),
                _ => Err("nullptr".into()),
            },
            k::DECL_REF => self.decl_ref(id),
            k::MEMBER_REF_EXPR => self.member(id, &kids),
            k::CALL => self.call(id, &kids, want),
            k::UNARY => self.unary(id, &kids, want),
            k::BINARY | k::COMPOUND_ASSIGN => self.binary(id, &kids),
            k::CONDITIONAL => {
                if kids.len() != 3 {
                    return Err("a ?: without its three parts".into());
                }
                let c = self.wanted(kids[0], &T::Bool)?;
                let t = self.ty_of(id);
                let t = if t.known() { t } else { return Err("?: of an unknown type".into()) };
                let t = match t {
                    T::Ref(x) if *x == T::String => T::Str,
                    t => t,
                };
                let a = self.wanted(kids[1], &t)?;
                let b = self.wanted(kids[2], &t)?;
                Ok(E::new(format!("if {c} {{ {a} }} else {{ {b} }}"), t))
            }
            k::C_CAST | k::STATIC_CAST | k::FUNCTIONAL_CAST => {
                let t = self.ty_of(id);
                let Some(&inner) = kids.last() else { return Err("a cast of nothing".into()) };
                // `(void)x`: worked out, dropped
                if t == T::Unit {
                    let e = self.ex(inner, None)?;
                    return Ok(E::new(format!("{{ let _ = {}; }}", e.code), T::Unit));
                }
                if !t.is_num() && t != T::Bool {
                    // std::string(x) and the like: a conversion C++ writes as a cast
                    if t == T::String {
                        let e = self.ex(inner, Some(&T::String))?;
                        return Ok(E::new(self.coerce(&e, &T::String)?, T::String));
                    }
                    if n.kind == k::FUNCTIONAL_CAST
                        && let Ok(e) = self.ex(inner, Some(&t))
                    {
                        return Ok(e);
                    }
                    return Err(format!("a cast to {}", t.rust()));
                }
                let e = self.ex(inner, Some(&t))?;
                if t == T::Bool {
                    return Ok(E::new(self.coerce(&e, &T::Bool)?, T::Bool));
                }
                if e.ty == t {
                    return Ok(e);
                }
                if e.ty == T::IntLit && t.is_int() {
                    return Ok(E::new(e.code, t));
                }
                Ok(E::new(format!("({}) as {}", e.code, t.rust()), t))
            }
            k::SUBSCRIPT => {
                let a = self.ex(kids[0], None)?;
                let i = self.wanted(kids[1], &T::Usize)?;
                let elem = match a.ty.base() {
                    T::Vec(t) => (**t).clone(),
                    // a std::string's char: its byte (read only)
                    T::Str | T::String => return Ok(E::new(format!("{}.as_bytes()[{i}]", paren(&a.code)), T::U8)),
                    t => return Err(format!("{} indexed", t.rust())),
                };
                Ok(E::place(format!("{}[{i}]", paren(&a.code)), elem))
            }
            k::LAMBDA => match want {
                Some(T::Fn(ps, ret)) => {
                    let code = self.lambda(id, ps, ret, true)?;
                    Ok(E::new(code, want.cloned().unwrap_or(T::Unit)))
                }
                _ => Err("a lambda where no callback is wanted".into()),
            },
            k::INIT_LIST => {
                if let Some(T::Vec(elem)) = want
                    && !kids.is_empty()
                {
                    let elem = (**elem).clone();
                    let mut xs = Vec::new();
                    for &c in &kids {
                        xs.push(self.wanted(c, &elem)?);
                    }
                    return Ok(E::new(format!("vec![{}]", xs.join(", ")), T::Vec(Box::new(elem))));
                }
                if kids.is_empty() {
                    let t = want.cloned().unwrap_or_else(|| self.ty_of(id));
                    if t.known() {
                        return Ok(E::new(t.default_value(), t));
                    }
                }
                Err("a braced list".into())
            }
            k::THIS => match &self.this_struct {
                Some(p) => Ok(E::place("self", T::Named(p.clone()))),
                None => Err("this".into()),
            },
            k::UNEXPOSED_EXPR => {
                // a default argument (nothing written), or what libclang does not expose
                if kids.is_empty() {
                    return Err("an expression libclang does not show".into());
                }
                if kids.len() == 1 {
                    return self.ex(kids[0], want);
                }
                if kids.len() == 2
                    && let Some(op) = assign_op(&n.toks)
                {
                    return self.assign(kids[0], kids[1], &op);
                }
                // `T x(a, b)` in a template: the constructor's arguments, unresolved
                if let Some(w @ T::Named(_)) = want {
                    let w = w.clone();
                    return self.construct(id, &kids, Some(&w));
                }
                Err("an expression libclang does not show".into())
            }
            kd => Err(format!("C++ expression kind {kd}")),
        }
    }

    fn decl_ref(&mut self, id: NodeId) -> R<E> {
        let n = self.tree.n(id).clone();
        let Some(r) = &n.refd else { return Err(format!("`{}` (unresolved)", n.name)) };
        match r.kind {
            k::VAR | k::PARM => {
                if let Some((name, g)) = self.aliases.get(&r.usr).cloned() {
                    self.use_global(&name, &g);
                    return Ok(E::place(name, T::RefMut(Box::new(g.ty))));
                }
                if let Some(v) = self.var(&r.usr).cloned() {
                    return Ok(E::place(v.name, v.ty));
                }
                let g = self.local_globals.get(&r.usr).or_else(|| self.model.globals.get(&r.usr)).or_else(|| self.model.globals.get(&r.qual)).cloned();
                if let Some(g) = g {
                    if let T::ModelRows(_) = &g.ty {
                        let cx = self.cx().ok_or(super::NO_CX)?.to_string();
                        return Ok(E::new(format!("rdil_ui::model::app_model({cx}, &{})", g.path), g.ty.clone()));
                    }
                    if g.constant {
                        return Ok(E::new(g.path.clone(), g.ty.clone()));
                    }
                    let name = super::names::ident(&r.name);
                    self.use_global(&name, &g);
                    // (inside its `with_borrow_mut` the global is a `&mut`)
                    return Ok(E::place(name, T::RefMut(Box::new(g.ty))));
                }
                Err(format!("the variable `{}`", r.qual))
            }
            k::ENUM_CONST => self.enum_const(&r.qual),
            k::FIELD if self.this_struct.is_some() => {
                let t = self.ty_of(id);
                Ok(E::place(format!("self.{}", super::names::ident(&r.name)), t))
            }
            _ => Err(format!("`{}` used as a value", r.qual)),
        }
    }

    pub fn enum_const(&self, qual: &str) -> R<E> {
        let q = qual.trim_start_matches("::");
        let (ety, v) = q.rsplit_once("::").ok_or("an enumerator")?;
        if let Some(p) = self.model.enums.get(ety) {
            return Ok(E::new(format!("{p}::{v}"), T::Named(p.clone())));
        }
        if let Some(rest) = ety.strip_prefix("dil::")
            && let Some(p) = self.types.rdil_type(rest)
        {
            let st = self.index.types.get(&p);
            if st.is_some_and(|s| s.variants.iter().any(|x| x == v)) {
                return Ok(E::new(format!("{p}::{v}"), T::Named(p.clone())));
            }
            return Err(format!("{q}: rdil's {p} has no {v}"));
        }
        Err(format!("the enumerator {q}"))
    }

    /// `obj.field` (not called).
    fn member(&mut self, id: NodeId, kids: &[NodeId]) -> R<E> {
        let n = self.tree.n(id).clone();
        let name = n.name.clone();
        let Some(&obj) = kids.first() else {
            // an implicit this->x
            if self.this_struct.is_some() {
                let t = self.ty_of(id);
                return Ok(E::place(format!("self.{}", super::names::ident(&name)), t));
            }
            return Err(format!("the member `{name}`"));
        };
        let o = self.ex(obj, None)?;
        let field_t = |me: &Self, path: &str| -> Option<T> {
            if let Some((_, fields)) = me.model.structs.values().find(|(p, _)| p == path) {
                return fields.get(&name).cloned();
            }
            let st = me.index.types.get(path)?;
            let ft = st.fields.get(&name)?;
            Some(of_rust(ft, path, &krate(path), me.index))
        };
        match o.ty.base() {
            T::Named(p) if self.model.ui_structs.contains_key(p) => {
                let (rust, t) = self.model.ui_structs[p].get(&name).cloned().ok_or_else(|| format!("the field {p}::{name}"))?;
                let t = match t {
                    T::Str => T::String,
                    t => t,
                };
                Ok(E::place(format!("{}.{}", o.code, super::names::ident(&rust)), t))
            }
            T::Named(p) => {
                let t = field_t(self, p).ok_or_else(|| format!("the field {p}::{name}"))?;
                Ok(E::place(format!("{}.{}", o.code, super::names::ident(&name)), t))
            }
            T::Shared(inner) => match &**inner {
                T::Named(p) => {
                    let t = field_t(self, p).ok_or_else(|| format!("the field {p}::{name}"))?;
                    Ok(E::place(format!("{}.borrow_mut().{}", o.code, super::names::ident(&name)), t))
                }
                _ => Err("a field through a shared pointer".into()),
            },
            t => Err(format!("the field `{name}` of {}", t.rust())),
        }
    }

    fn unary(&mut self, id: NodeId, kids: &[NodeId], want: Option<&T>) -> R<E> {
        let op = self.tree.n(id).op;
        let Some(&x) = kids.first() else { return Err("an operator without operand".into()) };
        match op {
            // &x
            5 => {
                let e = self.ex(x, None)?;
                match &e.ty {
                    T::ModelRows(r) => Ok(E::new(format!("{}.id()", e.code), T::ModelPtr(r.clone()))),
                    T::View(c, m) => {
                        self.asked_me.insert(c.clone());
                        Ok(E::new(format!("{}.me()", e.code), T::Me(c.clone(), m.clone())))
                    }
                    t if e.place => {
                        if matches!(want, Some(T::RefMut(_))) {
                            Ok(E::new(format!("&mut {}", e.code), T::RefMut(Box::new(t.clone()))))
                        } else {
                            Ok(E::new(format!("&{}", e.code), T::Ref(Box::new(t.clone()))))
                        }
                    }
                    _ => Err("the address of a temporary".into()),
                }
            }
            // *x
            6 => {
                let e = self.ex(x, None)?;
                match &e.ty {
                    T::View(..) => Ok(e),
                    T::Me(..) => Err("a screen reached outside a callback's `with`".into()),
                    T::Ref(t) | T::RefMut(t) => Ok(E::place(format!("(*{})", e.code), (**t).clone())),
                    T::Shared(t) => Ok(E::place(format!("(*{}.borrow_mut())", e.code), (**t).clone())),
                    T::Boxed(t) => Ok(E::place(format!("(*{})", e.code), (**t).clone())),
                    t => Err(format!("*{}", t.rust())),
                }
            }
            7 => self.ex(x, want),
            8 => {
                let e = self.written(x)?;
                if !e.ty.is_num() {
                    return Err("- of a non-number".into());
                }
                Ok(E::new(format!("-{}", paren(&e.code)), e.ty))
            }
            9 => {
                let e = self.written(x)?;
                Ok(E::new(format!("!{}", paren(&e.code)), e.ty))
            }
            10 => {
                let c = self.wanted(x, &T::Bool)?;
                Ok(E::new(format!("!{}", paren(&c)), T::Bool))
            }
            // x++ / x-- / ++x / --x used as a value: a block that steps it and gives the old
            // value or the new one
            op @ 1..=4 => {
                let e = self.ex(x, None)?;
                if !e.place {
                    return Err("++/-- of a temporary".into());
                }
                let t = e.ty.base().clone();
                if !t.is_num() {
                    return Err(format!("++/-- of a {}", t.rust()));
                }
                let target = if matches!(e.ty, T::RefMut(_)) { format!("*{}", e.code) } else { e.code.clone() };
                let step = if op == 1 || op == 3 { "+=" } else { "-=" };
                Ok(if op >= 3 {
                    E::new(format!("{{ {target} {step} 1; {target} }}"), t)
                } else {
                    E::new(format!("{{ let dil_old = {target}; {target} {step} 1; dil_old }}"), t)
                })
            }
            o => Err(format!("unary operator {o}")),
        }
    }

    fn binary(&mut self, id: NodeId, kids: &[NodeId]) -> R<E> {
        let n = self.tree.n(id).clone();
        if kids.len() != 2 {
            return Err("a binary operator without two operands".into());
        }
        let op = match n.op {
            3 => "*",
            4 => "/",
            5 => "%",
            6 => "+",
            7 => "-",
            8 => "<<",
            9 => ">>",
            11 => "<",
            12 => ">",
            13 => "<=",
            14 => ">=",
            15 => "==",
            16 => "!=",
            17 => "&",
            18 => "^",
            19 => "|",
            20 => "&&",
            21 => "||",
            22 => "=",
            23 => "*=",
            24 => "/=",
            25 => "%=",
            26 => "+=",
            27 => "-=",
            28 => "<<=",
            29 => ">>=",
            30 => "&=",
            31 => "^=",
            32 => "|=",
            o => return Err(format!("binary operator {o}")),
        };
        if op == "&&" || op == "||" {
            let a = self.wanted(kids[0], &T::Bool)?;
            let b = self.wanted(kids[1], &T::Bool)?;
            return Ok(E::new(format!("{} {op} {}", paren(&a), paren(&b)), T::Bool));
        }
        if op.ends_with('=') && !matches!(op, "==" | "!=" | "<=" | ">=") {
            let l = self.ex(kids[0], None)?;
            if !l.place {
                return Err("an assignment to a temporary".into());
            }
            let lt = match &l.ty {
                T::RefMut(t) => (**t).clone(),
                t => t.clone(),
            };
            let target = if matches!(l.ty, T::RefMut(_)) { format!("*{}", l.code) } else { l.code.clone() };
            let rt = if matches!(op, "<<=" | ">>=") { T::U32 } else { lt.clone() };
            let r = self.wanted(kids[1], &rt)?;
            if let Some(m) = wrapping(&lt, op.trim_end_matches('=')) {
                return Ok(E::new(format!("{target} = {target}.{m}({r})"), T::Unit));
            }
            return Ok(E::new(format!("{target} {op} {r}"), T::Unit));
        }
        let a = self.written(kids[0])?;
        let b = self.written(kids[1])?;
        let cmp = matches!(op, "<" | ">" | "<=" | ">=" | "==" | "!=");
        // strings compared: both as &str
        let stringy = |t: &T| matches!(t.base(), T::String | T::Str | T::StrLit);
        if stringy(&a.ty) || stringy(&b.ty) {
            if !cmp {
                return Err(format!("strings joined by {op}"));
            }
            let x = self.coerce(&a, &T::Str)?;
            let y = self.coerce(&b, &T::Str)?;
            return Ok(E::new(format!("{} {op} {}", paren(&x), paren(&y)), T::Bool));
        }
        // the type both sides are: C++'s usual conversions already made them one, but a
        // literal takes the other side's
        let common = if (a.ty == T::Char && b.ty.base().is_int()) || (b.ty == T::Char && a.ty.base().is_int()) {
            // a char against a byte or a number: the number's type (C++ promotes both)
            let n = if a.ty == T::Char { b.ty.base().clone() } else { a.ty.base().clone() };
            if n == T::IntLit { T::I32 } else { n }
        } else if a.ty.is_num() && b.ty.is_num() {
            match (&a.ty, &b.ty) {
                (T::IntLit | T::FloatLit, t) if !matches!(t, T::IntLit | T::FloatLit) => t.clone(),
                (t, _) => t.clone(),
            }
        } else if a.ty == b.ty {
            a.ty.clone()
        } else if let (T::Ref(x), y) | (y, T::Ref(x)) = (&a.ty, &b.ty)
            && **x == *y
        {
            y.clone()
        } else {
            return Err(format!("{} {op} {}", a.ty.rust(), b.ty.rust()));
        };
        let common = if common == T::IntLit && matches!(b.ty, T::FloatLit) { T::FloatLit } else { common };
        let x = if matches!(op, "<<" | ">>") { a.code.clone() } else { self.coerce(&a, &common)? };
        let y = if matches!(op, "<<" | ">>") { format!("({}) as u32", b.code) } else { self.coerce(&b, &common)? };
        let t = if cmp { T::Bool } else { common };
        // (C++'s unsigned arithmetic wraps; Rust's checks in a debug build)
        if let Some(m) = wrapping(&t, op) {
            return Ok(E::new(format!("{}.{m}({y})", paren(&x)), t));
        }
        Ok(E::new(format!("{} {op} {}", paren(&x), paren(&y)), t))
    }

    /// A call: a constructor, an overloaded operator, a method, a free function.
    fn call(&mut self, id: NodeId, kids: &[NodeId], want: Option<&T>) -> R<E> {
        let n = self.tree.n(id).clone();
        // an overloaded operator: the callee is a reference named operator..
        if !kids.is_empty() {
            let op_name = |me: &Self, c: NodeId| -> Option<String> {
                // (through the unexposed wrappers, which keep the operator's name)
                let mut b = c;
                while me.tree.n(b).kind == k::UNEXPOSED_EXPR && me.tree.real_kids(b).len() == 1 {
                    b = me.tree.real_kids(b)[0];
                }
                let bn = me.tree.n(b);
                if bn.kind != k::DECL_REF {
                    return None;
                }
                if bn.name.starts_with("operator") {
                    return Some(bn.name.clone());
                }
                bn.refd.as_ref().filter(|r| r.name.starts_with("operator")).map(|r| r.name.clone())
            };
            let callee_at = kids.iter().position(|&c| op_name(self, c).is_some());
            if let Some(ci) = callee_at
                && (n.name.starts_with("operator") || n.name.is_empty())
            {
                let name = op_name(self, kids[ci]).unwrap_or_default();
                let args: Vec<NodeId> = kids.iter().enumerate().filter(|(i, _)| *i != ci).map(|(_, &c)| c).collect();
                return self.operator(id, &name, &args);
            }
        }
        // one of the app's accessors: its thread-local, borrowed for the full expression
        if let Some((name, g)) = self.accessor_call(id) {
            self.use_global(&name, &g);
            return Ok(E::place(name, T::RefMut(Box::new(g.ty))));
        }
        let refd = n.refd.clone();
        // a constructor
        if refd.as_ref().is_some_and(|r| r.kind == k::CTOR) || (refd.is_none() && !n.name.is_empty() && kids.iter().all(|&c| self.tree.n(c).kind != k::MEMBER_REF_EXPR) && n.name == n.cty.rsplit("::").next().unwrap_or("").split('<').next().unwrap_or("")) {
            return self.construct(id, kids, want);
        }
        let Some(&callee) = kids.first() else { return Err(format!("the call {}", n.name)) };
        let callee = self.tree.bare(callee);
        let cn = self.tree.n(callee).clone();
        let args: Vec<NodeId> = kids[1..].to_vec();
        if cn.kind == k::MEMBER_REF_EXPR {
            return self.method_call(id, callee, &args);
        }
        // a free function (or a template), by what it names
        let target = cn.refd.clone().or(refd);
        match target {
            Some(r) if r.kind == k::OVERLOADED_REF => {
                // (in a template: the namespaces written before the name)
                let mut ns: Vec<String> = Vec::new();
                for &c in self.tree.kids(callee) {
                    let cn2 = self.tree.n(c);
                    if cn2.kind == k::NAMESPACE_REF {
                        ns.push(cn2.name.clone());
                    }
                }
                let mut r2 = r.clone();
                if !ns.is_empty() {
                    r2.qual = format!("{}::{}", ns.join("::"), r.name);
                }
                self.free_call(id, &r2, &args)
            }
            Some(r) if matches!(r.kind, k::FUNCTION | k::FUNCTION_TEMPLATE) => self.free_call(id, &r, &args),
            Some(r) if r.kind == k::METHOD && r.is_static => self.free_call(id, &r, &args),
            Some(r) => Err(format!("a call to `{}`", r.qual)),
            None => {
                // a dependent call in a template: by name
                let name = cn.name.clone();
                self.call_by_name(id, &name, &args)
            }
        }
    }

    /// `T(args)` / `T{args}` / `T x(args)`.
    pub fn construct(&mut self, id: NodeId, args: &[NodeId], want: Option<&T>) -> R<E> {
        let t = self.ty_of(id);
        let t = match (t, want) {
            (t, Some(w)) if !t.known() && w.known() => w.clone(),
            (t, _) => t,
        };
        let args: Vec<NodeId> = args.iter().copied().filter(|&a| self.tree.n(a).kind != k::TYPE_REF).collect();
        // a copy or a move of one of the same type (`std::vector<T>(std::move(v))`)
        if args.len() == 1 && t.known() && !matches!(t, T::Fn(..)) && self.tree.n(self.tree.bare(args[0])).kind != k::INIT_LIST {
            let save = self.fails.len();
            if let Ok(e) = self.ex(args[0], Some(&t))
                && e.ty.base() == &t
                && let Ok(c) = self.coerce(&e, &t)
            {
                return Ok(E::new(c, t.clone()));
            }
            self.fails.truncate(save);
        }
        match &t {
            T::String => match args.len() {
                0 => Ok(E::new("String::new()", T::String)),
                1 => Ok(E::new(self.wanted(args[0], &T::String)?, T::String)),
                _ => Err("std::string(...) with several arguments".into()),
            },
            T::Fn(ps, ret) if args.len() == 1 => {
                let inner = self.tree.bare(args[0]);
                if self.tree.n(inner).kind == k::LAMBDA {
                    return Ok(E::new(self.lambda(inner, ps, ret, true)?, t.clone()));
                }
                let e = self.ex(inner, want)?;
                Ok(E::new(e.code, t.clone()))
            }
            t if t.is_num() || *t == T::Bool => match args.len() {
                0 => Ok(E::new(t.default_value(), t.clone())),
                1 => Ok(E::new(self.wanted(args[0], t)?, t.clone())),
                _ => Err("a number made of several".into()),
            },
            T::Vec(_) | T::BTreeMap(..) | T::HashMap(..) | T::BTreeSet(_) if args.is_empty() => Ok(E::new(format!("{}::new()", t.rust().split('<').next().unwrap_or("Vec")), t.clone())),
            // `std::vector<T>{a, b}` / `std::vector<T> v = {a, b}`: its braced list
            T::Vec(_) if args.len() == 1 && self.tree.n(self.tree.bare(args[0])).kind == k::INIT_LIST => {
                let e = self.ex(args[0], Some(&t))?;
                Ok(E::new(e.code, t.clone()))
            }
            T::Named(p) => {
                // copying one of the same type
                if args.len() == 1 {
                    let a = self.ex(args[0], Some(&t))?;
                    if a.ty.base() == &t {
                        let c = self.coerce(&a, &t);
                        if let Ok(c) = c {
                            return Ok(E::new(c, t.clone()));
                        }
                        return Ok(E::new(format!("{}.clone()", paren(&a.code)), t.clone()));
                    }
                }
                if args.is_empty() {
                    if p.starts_with("crate::") || self.index.has_trait(p, "Default") {
                        return Ok(E::new(format!("{p}::default()"), t.clone()));
                    }
                    if let Some(sig) = self.index.method(p, "new").cloned()
                        && sig.params.is_empty()
                    {
                        return Ok(E::new(format!("{p}::new()"), t.clone()));
                    }
                    return Err(format!("{p} made empty (no Default in rdil)"));
                }
                let sig = self.index.method(p, "new").cloned().ok_or_else(|| format!("{p}::new"))?;
                let a = self.rust_args(&sig, p, &args)?;
                Ok(self.with_hoisted(a, |xs| format!("{p}::new({})", xs.join(", ")), t.clone()))
            }
            T::Shared(_) | T::Boxed(_) => Err("a pointer made".into()),
            t => Err(format!("a {} made", t.rust())),
        }
    }

    /// The arguments of a call to a Rust function of rdil's: the context where the
    /// signature takes one, callbacks shaped as it wants them.
    pub fn rust_args(&mut self, sig: &Sig, self_ty: &str, args: &[NodeId]) -> R<Hoist> {
        let kr = krate(self_ty);
        let params: Vec<T> = sig.params.iter().map(|(_, t)| of_rust(t, self_ty, &kr, self.index)).collect();
        let wants_cx = params.contains(&T::Cx);
        let cx = self.cx().map(str::to_string);
        // a context reached through a view borrows the view: the other arguments are
        // worked out first
        let hoist = wants_cx && cx.as_deref().is_some_and(|c| c != "cx");
        let mut out = Hoist::default();
        let mut ai = 0;
        for p in &params {
            match p {
                T::Cx => {
                    let c = cx.clone().ok_or(super::NO_CX)?;
                    out.args.push(c);
                }
                T::Fn(ps, ret) => {
                    let a = *args.get(ai).ok_or("fewer arguments than rdil's function takes")?;
                    ai += 1;
                    let inner = self.callback_of(a);
                    let code = match inner {
                        Some(l) => self.lambda(l, ps, ret, false)?,
                        None => return Err("a callback that is not a lambda".into()),
                    };
                    out.push(code, hoist);
                }
                t => {
                    let a = *args.get(ai).ok_or("fewer arguments than rdil's function takes")?;
                    ai += 1;
                    let e = self.ex(a, Some(t))?;
                    if hoist && !Self::trivial(&e.code) {
                        // owned first, borrowed in the call
                        let (owned, pass) = match t {
                            T::Str => (self.coerce(&e, &T::String)?, true),
                            T::Ref(x) => (self.coerce(&e, x)?, true),
                            _ => (self.coerce(&e, t)?, false),
                        };
                        let name = self.fresh("a");
                        out.lets.push(format!("let {name} = {owned};"));
                        out.args.push(if pass { format!("&{name}") } else { name });
                    } else {
                        out.args.push(self.coerce(&e, t)?);
                    }
                }
            }
        }
        if ai < args.len() {
            // C++'s defaulted arguments are not written out by libclang's walk; more than
            // rdil takes is a different function
            let extra: Vec<NodeId> = args[ai..].iter().copied().filter(|&a| !self.tree.n(self.tree.bare(a)).kids.is_empty() || self.tree.n(self.tree.bare(a)).kind != k::UNEXPOSED_EXPR).collect();
            if !extra.is_empty() {
                return Err(format!("more arguments than rdil's function takes ({} for {})", args.len(), ai));
            }
        }
        Ok(out)
    }

    pub fn trivial(code: &str) -> bool {
        code.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.') || code.starts_with('"') && code.ends_with('"') && !code[1..code.len() - 1].contains('"')
    }

    /// The lambda an argument is (through std::function's constructor).
    fn callback_of(&self, a: NodeId) -> Option<NodeId> {
        let mut found = None;
        self.tree.walk(a, &mut |c| {
            if found.is_none() && self.tree.n(c).kind == k::LAMBDA {
                found = Some(c);
            }
        });
        found
    }

    pub fn with_hoisted(&self, h: Hoist, f: impl FnOnce(&[String]) -> String, t: T) -> E {
        let call = f(&h.args);
        if h.lets.is_empty() {
            E::new(call, t)
        } else {
            E::new(format!("{{ {} {call} }}", h.lets.join(" ")), t)
        }
    }

    fn operator(&mut self, id: NodeId, name: &str, args: &[NodeId]) -> R<E> {
        let op = name.trim_start_matches("operator").trim();
        let t = self.ty_of(id);
        match (op, args.len()) {
            ("&", 1) => {
                let e = self.ex(args[0], None)?;
                match &e.ty {
                    T::View(c, m) => {
                        self.asked_me.insert(c.clone());
                        Ok(E::new(format!("{}.me()", e.code), T::Me(c.clone(), m.clone())))
                    }
                    t if e.place => Ok(E::new(format!("&{}", e.code), T::Ref(Box::new(t.clone())))),
                    _ => Err("the address of a temporary".into()),
                }
            }
            ("=", 2) => {
                // `v["key"] = x` on a type rdil writes through `set(key, x)` (rdil_json::Value)
                let lb = self.tree.bare(args[0]);
                let ln = self.tree.n(lb).clone();
                if ln.kind == k::CALL && ln.name == "operator[]" {
                    let lk: Vec<NodeId> = self.parts(lb);
                    let operands: Vec<NodeId> = lk.iter().copied().filter(|&c| {
                        let mut b = c;
                        while self.tree.n(b).kind == k::UNEXPOSED_EXPR && self.tree.real_kids(b).len() == 1 {
                            b = self.tree.real_kids(b)[0];
                        }
                        !(self.tree.n(b).kind == k::DECL_REF && self.tree.n(b).name.starts_with("operator"))
                    }).collect();
                    if operands.len() == 2 {
                        let o = self.ex(operands[0], None)?;
                        if let T::Named(p) = o.ty.base().clone()
                            && let Some(sig) = self.index.method(&p, "set").cloned()
                            && sig.params.len() == 2
                        {
                            let key = self.wanted(operands[1], &T::Str)?;
                            let vt = of_rust(&sig.params[1].1, &p, &krate(&p), self.index);
                            let v = self.wanted(args[1], &vt)?;
                            return Ok(E::new(format!("{{ {}.set({key}, {v}); }}", o.code), T::Unit));
                        }
                    }
                }
                let l = self.ex(args[0], None)?;
                if !l.place {
                    return Err("an assignment to a temporary".into());
                }
                let lt = match &l.ty {
                    T::RefMut(x) => (**x).clone(),
                    x => x.clone(),
                };
                let target = if matches!(l.ty, T::RefMut(_)) { format!("*{}", l.code) } else { l.code.clone() };
                let r = self.wanted(args[1], &lt)?;
                Ok(E::new(format!("{target} = {r}"), T::Unit))
            }
            ("+=", 2) => {
                let l = self.ex(args[0], None)?;
                if matches!(l.ty.base(), T::String) {
                    let r = self.ex(args[1], Some(&T::Str))?;
                    if r.ty == T::Char {
                        return Ok(E::new(format!("{}.push({})", l.code, r.code), T::Unit));
                    }
                    let r = self.coerce(&r, &T::Str)?;
                    return Ok(E::new(format!("{}.push_str({r})", l.code), T::Unit));
                }
                Err(format!("+= on {}", l.ty.rust()))
            }
            ("+", 2) if t == T::String => {
                // a chain of + is one format!
                let mut parts = Vec::new();
                self.flatten_plus(id, &mut parts);
                if parts.len() < 2 {
                    return Err("a + of an unusual shape".into());
                }
                let mut fmt = String::new();
                let mut vals = Vec::new();
                for p in parts {
                    let e = self.ex(p, Some(&T::Str))?;
                    match &e.ty {
                        T::StrLit => {
                            let inner = &e.code[1..e.code.len() - 1];
                            fmt.push_str(&inner.replace('{', "{{").replace('}', "}}"));
                        }
                        T::Char => {
                            fmt.push_str("{}");
                            vals.push(e.code);
                        }
                        _ => {
                            fmt.push_str("{}");
                            vals.push(self.coerce(&e, &T::Str)?);
                        }
                    }
                }
                let vals = if vals.is_empty() { String::new() } else { format!(", {}", vals.join(", ")) };
                Ok(E::new(format!("format!(\"{fmt}\"{vals})"), T::String))
            }
            ("==" | "!=" | "<" | ">" | "<=" | ">=", 2) => {
                let a = self.written(args[0])?;
                let b = self.written(args[1])?;
                let stringy = |t: &T| matches!(t.base(), T::String | T::Str | T::StrLit);
                if stringy(&a.ty) || stringy(&b.ty) {
                    let x = self.coerce(&a, &T::Str)?;
                    let y = self.coerce(&b, &T::Str)?;
                    return Ok(E::new(format!("{} {op} {}", paren(&x), paren(&y)), T::Bool));
                }
                if a.ty.base() == b.ty.base() {
                    return Ok(E::new(format!("{} {op} {}", paren(&a.code), paren(&b.code)), T::Bool));
                }
                Err(format!("{} {op} {}", a.ty.rust(), b.ty.rust()))
            }
            ("[]", 2) => {
                let o = self.ex(args[0], None)?;
                match o.ty.base().clone() {
                    T::Named(p) => {
                        // rdil_json::Value: Index<&str> / Index<usize>
                        let key = self.ex(args[1], None)?;
                        let key = if matches!(key.ty.base(), T::String | T::Str | T::StrLit) { self.coerce(&key, &T::Str)? } else { self.coerce(&key, &T::Usize)? };
                        if !self.index.has_trait(&p, "Index") {
                            return Err(format!("{p}[..] (no Index in rdil)"));
                        }
                        Ok(E::place(format!("{}[{key}]", paren(&o.code)), T::Named(p)))
                    }
                    T::Vec(e) => {
                        let i = self.wanted(args[1], &T::Usize)?;
                        Ok(E::place(format!("{}[{i}]", paren(&o.code)), (*e).clone()))
                    }
                    T::BTreeMap(key, v) | T::HashMap(key, v) => {
                        let kk = self.wanted(args[1], &key)?;
                        Ok(E::place(format!("(*{}.entry({kk}).or_default())", o.code), (*v).clone()))
                    }
                    T::String | T::Str => {
                        let i = self.wanted(args[1], &T::Usize)?;
                        Ok(E::new(format!("{}.as_bytes()[{i}]", paren(&o.code)), T::U8))
                    }
                    t => Err(format!("{}[..]", t.rust())),
                }
            }
            ("*", 1) => {
                let e = self.ex(args[0], None)?;
                match &e.ty {
                    T::Shared(t) => Ok(E::place(format!("(*{}.borrow_mut())", e.code), (**t).clone())),
                    T::Boxed(t) => Ok(E::place(format!("(*{})", e.code), (**t).clone())),
                    t => Err(format!("*{}", t.rust())),
                }
            }
            ("->", 1) => {
                let e = self.ex(args[0], None)?;
                match &e.ty {
                    T::Shared(_) => Ok(e),
                    T::Boxed(t) => Ok(E::place(e.code, (**t).clone())),
                    t => Err(format!("->{}", t.rust())),
                }
            }
            ("bool", 1) | ("!", 1) => Err(format!("operator{op}")),
            (o, n) => Err(format!("operator{o} with {n} operands")),
        }
    }

    /// A call's callee that is an operator (a reference named operator.., under the
    /// unexposed wrappers that keep its name).
    pub fn is_op_callee(&self, c: NodeId) -> bool {
        let mut b = c;
        while self.tree.n(b).kind == k::UNEXPOSED_EXPR && self.tree.real_kids(b).len() == 1 {
            b = self.tree.real_kids(b)[0];
        }
        let n = self.tree.n(b);
        n.kind == k::DECL_REF && (n.name.starts_with("operator") || n.refd.as_ref().is_some_and(|r| r.name.starts_with("operator")))
    }

    fn flatten_plus(&self, id: NodeId, out: &mut Vec<NodeId>) {
        let b = self.tree.bare(id);
        let n = self.tree.n(b);
        if n.kind == k::CALL && n.name == "operator+" {
            let kids = self.parts(b);
            let args: Vec<NodeId> = kids
                .iter()
                .copied()
                .filter(|&c| !self.is_op_callee(c))
                .collect();
            if args.len() == 2 {
                self.flatten_plus(args[0], out);
                self.flatten_plus(args[1], out);
                return;
            }
        }
        out.push(id);
    }

    /// `obj.name(args)`.
    fn method_call(&mut self, id: NodeId, callee: NodeId, args: &[NodeId]) -> R<E> {
        let cn = self.tree.n(callee).clone();
        let name = cn.name.clone();
        let okids = self.parts(callee);
        let obj = match okids.first() {
            Some(&o) => self.ex(o, None)?,
            None => match &self.this_struct {
                Some(p) => E::place("self", T::Named(p.clone())),
                None => return Err(format!("`{name}()` on an implicit this")),
            },
        };
        let ret = self.ty_of(id);
        match obj.ty.base().clone() {
            T::View(c, _) => self.view_call(&obj, &c, &name, args),
            T::Me(..) => Err(format!("`->{name}` on a screen kept for later, outside a callback's `with`")),
            T::String | T::Str | T::StrLit => self.string_call(&obj, &name, args),
            T::Vec(e) => self.vec_call(&obj, &e, &name, args),
            T::ModelRows(row) => {
                let o = obj.code.clone();
                match (name.as_str(), args.len()) {
                    ("assign", 1) => Ok(E::new(format!("{o}.assign({})", self.wanted(args[0], &T::Vec(row.clone()))?), T::Unit)),
                    ("clear", 0) => Ok(E::new(format!("{o}.clear()"), T::Unit)),
                    ("size" | "count", 0) => Ok(E::new(format!("{o}.count()"), T::I32)),
                    ("append" | "push_back", 1) => Ok(E::new(format!("{o}.append({})", self.wanted(args[0], &row)?), T::Unit)),
                    ("rows", 0) => Ok(E::new(format!("{o}.rows()"), T::Vec(row.clone()))),
                    (m, _) => Err(format!("dil::VecModel::{m}")),
                }
            }
            T::BTreeMap(kt, vt) | T::HashMap(kt, vt) => self.map_call(&obj, &kt, &vt, &name, args),
            T::Named(p) if p.starts_with("crate::") => {
                let f = cn.refd.as_ref().and_then(|r| self.model.fns.get(&r.usr).or_else(|| self.model.fns.get(&r.qual))).cloned().ok_or_else(|| format!("{p}::{name} (not translated)"))?;
                let mut xs = Vec::new();
                for (a, t) in args.iter().zip(&f.params) {
                    xs.push(self.wanted(*a, t)?);
                }
                if xs.len() != args.len() {
                    return Err(format!("{p}::{name}: arguments"));
                }
                let m = f.path.rsplit("::").next().unwrap_or(&name).to_string();
                Ok(E::new(format!("{}.{m}({})", paren(&obj.code), xs.join(", ")), f.ret.clone()))
            }
            T::Named(p) => {
                let rname = if self.index.method(&p, &name).is_some() { name.clone() } else { snake_plain(&name) };
                if let Some(sig) = self.index.method(&p, &rname).cloned() {
                    if sig.recv.is_empty() {
                        return Err(format!("{p}::{rname} is not a method"));
                    }
                    let h = self.rust_args(&sig, &p, args)?;
                    let rt = of_rust(&sig.ret, &p, &krate(&p), self.index);
                    let rt = if rt.known() { rt } else { ret.clone() };
                    let o = obj.code.clone();
                    let mut e = self.with_hoisted(h, |xs| format!("{}.{rname}({})", paren(&o), xs.join(", ")), rt);
                    if sig.recv == "self" && !obj.ty.is_copy() {
                        e.moved_from = if obj.place { Some(obj.code.clone()) } else { obj.moved_from.clone() };
                    }
                    return Ok(e);
                }
                // a public field C++ reads through a getter of the same name
                if args.is_empty()
                    && let Some(ft) = self.index.types.get(&p).and_then(|s| s.fields.get(&name)).cloned()
                {
                    let t = of_rust(&ft, &p, &krate(&p), self.index);
                    return Ok(E::place(format!("{}.{name}", paren(&obj.code)), t));
                }
                Err(format!("{p}::{name} (rdil has no such method)"))
            }
            T::Shared(_) => Err(format!("->{name} through a shared pointer")),
            t => Err(format!("{}.{name}()", t.rust())),
        }
    }

    /// A component's own method, through its native view (rdilc's names, D77).
    fn view_call(&mut self, obj: &E, comp: &str, name: &str, args: &[NodeId]) -> R<E> {
        let api = self.model.comps.get(comp).cloned().unwrap_or_default();
        let m = api.methods.get(name).cloned();
        let o = &obj.code;
        if let Some(p) = name.strip_prefix("set_") {
            let (_, ps) = m.ok_or_else(|| format!("{comp} has no {name}"))?;
            let t = match ps.first().cloned().unwrap_or(T::Unknown("?".into())) {
                T::Ref(x) | T::RefMut(x) => *x,
                t => t,
            };
            let t = if t == T::Str { T::String } else { t };
            let a = args.first().ok_or("a setter without its value")?;
            let v = self.wanted(*a, &t)?;
            // (a value read off the same view is worked out first)
            if v.contains(&format!("{o}.")) {
                let tmp = self.fresh("v");
                return Ok(E::new(format!("{{ let {tmp} = {v}; {o}.set_{}({tmp}) }}", setter_name(p)), T::Unit));
            }
            return Ok(E::new(format!("{o}.set_{}({v})", setter_name(p)), T::Unit));
        }
        if let Some(f) = name.strip_prefix("fn_") {
            let (ret, ps) = m.ok_or_else(|| format!("{comp} has no function {f}"))?;
            // the first parameter is DIL's frame context, which rdil's view holds itself
            let ps: Vec<T> = ps.into_iter().skip(1).collect();
            let call_args: Vec<NodeId> = args.iter().copied().skip(1).collect();
            if ps.len() != call_args.len() {
                return Err(format!("{comp}.{f}: arguments"));
            }
            let mut xs = Vec::new();
            for (a, t) in call_args.iter().zip(&ps) {
                let t = match t {
                    T::Ref(x) => (**x).clone(),
                    T::Str => T::String,
                    t => t.clone(),
                };
                xs.push(self.wanted(*a, &t)?);
            }
            let ret = match ret {
                T::Ref(x) => *x,
                t => t,
            };
            return Ok(E::new(format!("{o}.{}({})", snake(f), xs.join(", ")), ret));
        }
        if let Some(s) = name.strip_prefix("emit_") {
            let (_, ps) = m.ok_or_else(|| format!("{comp} has no signal {s}"))?;
            let mut xs = Vec::new();
            for (a, t) in args.iter().zip(&ps) {
                let t = match t {
                    T::Ref(x) => (**x).clone(),
                    T::Str => T::String,
                    t => t.clone(),
                };
                xs.push(self.wanted(*a, &t)?);
            }
            return Ok(E::new(format!("{o}.emit_{}({})", snake(s).trim_start_matches("r#"), xs.join(", ")), T::Unit));
        }
        // a getter
        let (ret, _) = m.ok_or_else(|| format!("{comp} has no `{name}`"))?;
        if !args.is_empty() {
            return Err(format!("{comp}.{name} with arguments"));
        }
        // (rdilc's view gives a string as &str and a heavy value -- a list, a struct -- by
        // reference)
        let ret = match ret {
            T::Ref(x) if *x == T::String => T::Str,
            T::Ref(x) if matches!(*x, T::Vec(_) | T::Named(_) | T::BTreeMap(..) | T::HashMap(..)) => T::Ref(x),
            T::Ref(x) => *x,
            t => t,
        };
        Ok(E::new(format!("{o}.{}()", snake(name)), ret))
    }

    fn string_call(&mut self, obj: &E, name: &str, args: &[NodeId]) -> R<E> {
        let o = paren(&obj.code);
        let n = args.len();
        Ok(match (name, n) {
            ("size" | "length", 0) => E::new(format!("{o}.len()"), T::Usize),
            ("empty", 0) => E::new(format!("{o}.is_empty()"), T::Bool),
            ("c_str" | "data", 0) => E::new(self.coerce(obj, &T::Str)?, T::Str),
            ("clear", 0) => E::new(format!("{o}.clear()"), T::Unit),
            ("substr", 1 | 2) => {
                let a = self.wanted(args[0], &T::Usize)?;
                let s = if obj.place || matches!(obj.ty, T::Str | T::StrLit) {
                    self.coerce(obj, &T::Str)?
                } else {
                    format!("&{{ {} }}", obj.code)
                };
                if n == 1 {
                    E::new(format!("{}.get({a}..).unwrap_or(\"\").to_string()", paren(&s)), T::String)
                } else {
                    let b = self.wanted(args[1], &T::Usize)?;
                    E::new(format!("{{ let dil_s: &str = {s}; let dil_a = ({a}).min(dil_s.len()); dil_s.get(dil_a..dil_a.saturating_add({b}).min(dil_s.len())).unwrap_or(\"\").to_string() }}"), T::String)
                }
            }
            ("push_back", 1) => {
                let c = self.ex(args[0], None)?;
                let c = if c.ty == T::Char { c.code } else { format!("char::from(({}) as u8)", c.code) };
                E::new(format!("{o}.push({c})"), T::Unit)
            }
            ("append", 1) => {
                let s = self.wanted(args[0], &T::Str)?;
                E::new(format!("{o}.push_str({s})"), T::Unit)
            }
            ("starts_with", 1) => {
                let s = self.wanted(args[0], &T::Str)?;
                E::new(format!("{o}.starts_with({s})"), T::Bool)
            }
            ("ends_with", 1) => {
                let s = self.wanted(args[0], &T::Str)?;
                E::new(format!("{o}.ends_with({s})"), T::Bool)
            }
            (m, _) => return Err(format!("std::string::{m}")),
        })
    }

    fn vec_call(&mut self, obj: &E, elem: &T, name: &str, args: &[NodeId]) -> R<E> {
        let o = paren(&obj.code);
        Ok(match (name, args.len()) {
            ("size", 0) => E::new(format!("{o}.len()"), T::Usize),
            ("empty", 0) => E::new(format!("{o}.is_empty()"), T::Bool),
            ("clear", 0) => E::new(format!("{o}.clear()"), T::Unit),
            ("reserve", 1) => E::new(format!("{o}.reserve({})", self.wanted(args[0], &T::Usize)?), T::Unit),
            ("push_back" | "emplace_back", 1) => E::new(format!("{o}.push({})", self.wanted(args[0], elem)?), T::Unit),
            ("pop_back", 0) => E::new(format!("{{ {o}.pop(); }}"), T::Unit),
            // (through a `const` reference: read only)
            ("back", 0) if matches!(obj.ty, T::Ref(_)) => E::place(format!("(*{o}.last().expect(\"back() of an empty vector\"))"), elem.clone()),
            ("front", 0) if matches!(obj.ty, T::Ref(_)) => E::place(format!("(*{o}.first().expect(\"front() of an empty vector\"))"), elem.clone()),
            ("back", 0) => E::place(format!("(*{o}.last_mut().expect(\"back() of an empty vector\"))"), elem.clone()),
            ("front", 0) => E::place(format!("(*{o}.first_mut().expect(\"front() of an empty vector\"))"), elem.clone()),
            (m, _) => return Err(format!("std::vector::{m}")),
        })
    }

    fn map_call(&mut self, obj: &E, kt: &T, _vt: &T, name: &str, args: &[NodeId]) -> R<E> {
        let o = paren(&obj.code);
        Ok(match (name, args.len()) {
            ("size", 0) => E::new(format!("{o}.len()"), T::Usize),
            ("empty", 0) => E::new(format!("{o}.is_empty()"), T::Bool),
            ("clear", 0) => E::new(format!("{o}.clear()"), T::Unit),
            ("count", 1) => E::new(format!("({o}.contains_key(&{}) as usize)", self.wanted(args[0], kt)?), T::Usize),
            ("erase", 1) => E::new(format!("{{ {o}.remove(&{}); }}", self.wanted(args[0], kt)?), T::Unit),
            (m, _) => return Err(format!("std::map::{m}")),
        })
    }

    /// A call to a function by what libclang resolved it to.
    fn free_call(&mut self, id: NodeId, r: &crate::ast::Ref, args: &[NodeId]) -> R<E> {
        let qual = r.qual.trim_start_matches("::").to_string();
        // a template over the screen
        if !r.template.is_empty() && self.model.templates.contains_key(r.template.trim_start_matches("::")) {
            return self.template_call(id, r.template.trim_start_matches("::"), args);
        }
        if let Some(f) = self.model.fns.get(&r.usr).or_else(|| self.model.fns.get(&qual)).cloned() {
            return self.app_call(&f, args);
        }
        // a member of a global component (`ui::Ble::set_power(v)`): rdil keeps globals in the
        // context (D31), so each takes it
        if let Some(rest) = qual.strip_prefix(&format!("{}::", self.types.ui_ns))
            && let Some((comp, member)) = rest.split_once("::")
            && let Some(c) = self.model.comps.get(comp).cloned()
        {
            return self.global_call(comp, &c, member, args);
        }
        if let Some(rest) = qual.strip_prefix("std::") {
            if rest.starts_with("operator") {
                return self.operator(id, rest, args);
            }
            return self.std_call(id, rest, args);
        }
        if qual.rsplit("::").next().is_some_and(|n| n.starts_with("operator")) {
            let name = qual.rsplit("::").next().unwrap_or("").to_string();
            return self.operator(id, &name, args);
        }
        if let Some(rest) = qual.strip_prefix("dil::") {
            return self.dil_call(id, rest, args);
        }
        if r.kind == k::OVERLOADED_REF {
            return self.call_by_name(id, &r.name, args);
        }
        if !qual.contains("::") {
            return self.c_call(id, &qual, args);
        }
        Err(format!("a call to `{qual}`"))
    }

    fn app_call(&mut self, f: &super::AppFn, args: &[NodeId]) -> R<E> {
        let mut xs = Vec::new();
        let mut params: &[T] = &f.params;
        if params.first() == Some(&T::Cx) {
            xs.push(self.cx().map(str::to_string).ok_or(super::NO_CX)?);
            params = &params[1..];
        }
        if params.len() != args.len() {
            return Err(format!("{}: {} arguments for {}", f.qual, args.len(), params.len()));
        }
        let mut lets = Vec::new();
        // (a view or the context handed over borrows it: the other arguments first)
        let borrows = f.params.iter().any(|t| matches!(t, T::View(..) | T::Cx));
        for (a, t) in args.iter().zip(params) {
            let code = self.wanted(*a, t)?;
            if borrows && !matches!(t, T::View(..)) && !Self::trivial(&code) {
                let n = self.fresh("a");
                // (owned, so it borrows nothing of the view)
                if *t == T::Str {
                    lets.push(format!("let {n} = ({code}).to_string();"));
                    xs.push(format!("&{n}"));
                } else {
                    lets.push(format!("let {n} = {code};"));
                    xs.push(n);
                }
            } else {
                xs.push(code);
            }
        }
        let call = format!("{}({})", f.path, xs.join(", "));
        if lets.is_empty() {
            Ok(E::new(call, f.ret.clone()))
        } else {
            Ok(E::new(format!("{{ {} {call} }}", lets.join(" ")), f.ret.clone()))
        }
    }

    /// A dependent call (in a template): an app function or template by its name.
    fn call_by_name(&mut self, id: NodeId, name: &str, args: &[NodeId]) -> R<E> {
        let t = self.model.templates.keys().find(|q| q.rsplit("::").next() == Some(name)).cloned();
        if let Some(t) = t {
            return self.template_call(id, &t, args);
        }
        let f = self.model.fns.values().find(|f| f.qual.rsplit("::").next() == Some(name) && f.of.is_none()).cloned();
        if let Some(f) = f {
            return self.app_call(&f, args);
        }
        Err(format!("a call to `{name}` (dependent)"))
    }

    /// `begin(self)` where begin is a template over the screen: its copy for this
    /// component (D77).
    fn template_call(&mut self, _id: NodeId, tmpl: &str, args: &[NodeId]) -> R<E> {
        let mut xs = Vec::new();
        let mut comp = None;
        let mut es = Vec::new();
        for &a in args {
            let e = self.ex(a, None)?;
            if let T::View(c, _) = &e.ty {
                comp = Some(c.clone());
            }
            es.push(e);
        }
        let comp = comp.or_else(|| self.screen.clone()).ok_or_else(|| format!("{tmpl}: no screen among its arguments"))?;
        let _ = self.model.insts.get(&(tmpl.to_string(), comp.clone())).cloned().ok_or_else(|| format!("{tmpl} for {comp} (not made)"))?;
        self.wants_inst.insert((tmpl.to_string(), comp.clone()));
        let (params, path) = self.model.fns.get(&format!("{tmpl}<{comp}>")).map(|f| (f.params.clone(), f.path.clone())).ok_or_else(|| format!("{tmpl} for {comp}: its signature"))?;
        if params.len() != es.len() {
            return Err(format!("{tmpl}: arguments"));
        }
        let mut lets = Vec::new();
        for (e, t) in es.iter().zip(&params) {
            let code = self.coerce(e, t)?;
            // (the view is handed over: the other arguments are worked out first, owned)
            if !matches!(t, T::View(..)) && !Self::trivial(&code) {
                let n = self.fresh("a");
                if *t == T::Str {
                    lets.push(format!("let {n} = ({code}).to_string();"));
                    xs.push(format!("&{n}"));
                } else {
                    lets.push(format!("let {n} = {code};"));
                    xs.push(n);
                }
            } else {
                xs.push(code);
            }
        }
        let call = format!("{path}({})", xs.join(", "));
        Ok(E::new(if lets.is_empty() { call } else { format!("{{ {} {call} }}", lets.join(" ")) }, T::Unit))
    }

    fn std_call(&mut self, id: NodeId, name: &str, args: &[NodeId]) -> R<E> {
        let t = self.ty_of(id);
        let one = |me: &mut Self| -> R<E> { me.written(*args.first().ok_or("an argument")?) };
        Ok(match (name, args.len()) {
            ("to_string", 1) => {
                let e = one(self)?;
                E::new(format!("{}.to_string()", paren(&e.code)), T::String)
            }
            ("move" | "forward", 1) => {
                let e = self.ex(args[0], None)?;
                E { place: false, ..e }
            }
            ("min" | "max", 2) => {
                let a = self.written(args[0])?;
                let b = self.written(args[1])?;
                let common = if matches!(a.ty, T::IntLit | T::FloatLit) { b.ty.clone() } else { a.ty.clone() };
                let x = self.coerce(&a, &common)?;
                let y = self.coerce(&b, &common)?;
                E::new(format!("{}.{name}({y})", paren(&x)), common)
            }
            ("abs" | "fabs", 1) => {
                let e = one(self)?;
                E::new(format!("{}.abs()", paren(&e.code)), e.ty)
            }
            ("floor" | "ceil" | "round" | "sqrt" | "trunc" | "sin" | "cos" | "tan" | "exp" | "log", 1) => {
                let e = self.wanted(args[0], &t)?;
                E::new(format!("{}.{name}()", paren(&e)), t)
            }
            ("pow", 2) => {
                let a = self.wanted(args[0], &T::F64)?;
                let b = self.wanted(args[1], &T::F64)?;
                E::new(format!("{}.powf({b})", paren(&a)), T::F64)
            }
            ("clamp", 3) => {
                let a = self.written(args[0])?;
                let lo_e = self.written(args[1])?;
                let lo = self.coerce(&lo_e, &a.ty)?;
                let hi_e = self.written(args[2])?;
                let hi = self.coerce(&hi_e, &a.ty)?;
                E::new(format!("{}.clamp({lo}, {hi})", paren(&a.code)), a.ty)
            }
            ("make_shared", 1) => {
                let T::Shared(inner) = &t else { return Err("make_shared".into()) };
                let v = self.wanted(args[0], inner)?;
                E::new(format!("std::rc::Rc::new(std::cell::RefCell::new({v}))"), t.clone())
            }
            ("make_unique", 0) => {
                let T::Boxed(inner) = &t else { return Err("make_unique".into()) };
                E::new(format!("Box::new({})", inner.default_value()), t.clone())
            }
            (n, _) if C_FNS.contains(&n) => return self.c_call(id, n, args),
            (n, c) => return Err(format!("std::{n} with {c} arguments")),
        })
    }

    /// The C library's functions DIL apps call: `snprintf` into a char buffer (a String
    /// here) is `format!`, the maths are methods, the number readers are `parse`.
    fn c_call(&mut self, id: NodeId, name: &str, args: &[NodeId]) -> R<E> {
        let fmt_at = match name {
            "snprintf" => 2,
            "sprintf" => 1,
            "printf" => 0,
            "fprintf" => 1,
            _ => usize::MAX,
        };
        if fmt_at != usize::MAX {
            let f = *args.get(fmt_at).ok_or("printf without its format")?;
            let fb = self.tree.bare(f);
            if self.kind(fb) != k::STRING_LIT {
                return Err(format!("{name} with a format that is not a literal"));
            }
            let toks = self.tree.n(fb).toks.clone();
            let mut bytes = Vec::new();
            for t in &toks {
                bytes.extend(super::names::cxx_lit_bytes(t).ok_or("the format's literal")?);
            }
            let fmt = String::from_utf8(bytes).map_err(|_| "a format that is not UTF-8")?;
            let (rfmt, kinds) = printf_format(&fmt)?;
            let rest = &args[fmt_at + 1..];
            if rest.len() != kinds.len() {
                return Err(format!("{name}: {} arguments for {} conversions", rest.len(), kinds.len()));
            }
            let mut xs = Vec::new();
            for (&a, kind) in rest.iter().zip(&kinds) {
                let e = self.written(a)?;
                xs.push(match kind {
                    'c' => format!("(({}) as u8 as char)", e.code),
                    '*' => format!("(({}) as usize)", e.code),
                    's' if matches!(e.ty, T::Str | T::StrLit | T::String) || matches!(e.ty.base(), T::String | T::Str) => e.code,
                    's' => return Err(format!("%s of a {}", e.ty.rust())),
                    'f' if e.ty.is_int() => format!("(({}) as f64)", e.code),
                    _ => e.code,
                });
            }
            let lit = super::names::rust_str_lit(&rfmt);
            let args_s = if xs.is_empty() { String::new() } else { format!(", {}", xs.join(", ")) };
            return Ok(match name {
                "printf" => E::new(format!("print!({lit}{args_s})"), T::Unit),
                "fprintf" => {
                    let to = self.tree.n(self.tree.bare(args[0])).name.clone();
                    match to.as_str() {
                        "stderr" => E::new(format!("eprint!({lit}{args_s})"), T::Unit),
                        "stdout" => E::new(format!("print!({lit}{args_s})"), T::Unit),
                        _ => return Err("fprintf to a FILE".into()),
                    }
                }
                _ => {
                    let buf = self.ex(args[0], None)?;
                    if !buf.place || !matches!(buf.ty.base(), T::String) {
                        return Err(format!("{name} into something not a char buffer"));
                    }
                    let target = if matches!(buf.ty, T::RefMut(_)) { format!("*{}", buf.code) } else { buf.code };
                    E::new(format!("{target} = format!({lit}{args_s})"), T::Unit)
                }
            });
        }
        let t = self.ty_of(id);
        Ok(match (name, args.len()) {
            ("fabs" | "abs" | "labs" | "llabs" | "fabsf", 1) => {
                let e = self.written(args[0])?;
                E::new(format!("{}.abs()", paren(&e.code)), e.ty)
            }
            ("isnan", 1) | ("isinf", 1) | ("isfinite", 1) => {
                let e = self.wanted(args[0], &T::F64)?;
                let m = match name {
                    "isnan" => "is_nan",
                    "isinf" => "is_infinite",
                    _ => "is_finite",
                };
                E::new(format!("{}.{m}()", paren(&e)), T::Bool)
            }
            ("floor" | "ceil" | "round" | "sqrt" | "trunc" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "exp" | "log" | "log10" | "log2" | "cbrt" | "sinh" | "cosh" | "tanh", 1) => {
                let want = if t.is_float() { t.clone() } else { T::F64 };
                let e = self.wanted(args[0], &want)?;
                let m = if name == "log" { "ln" } else { name };
                E::new(format!("{}.{m}()", paren(&e)), want)
            }
            ("pow" | "atan2" | "fmod" | "hypot" | "fmin" | "fmax", 2) => {
                let a = self.wanted(args[0], &T::F64)?;
                let b = self.wanted(args[1], &T::F64)?;
                let code = match name {
                    "pow" => format!("{}.powf({b})", paren(&a)),
                    "fmod" => format!("({} % {})", paren(&a), paren(&b)),
                    "fmin" => format!("{}.min({b})", paren(&a)),
                    "fmax" => format!("{}.max({b})", paren(&a)),
                    m => format!("{}.{m}({b})", paren(&a)),
                };
                E::new(code, T::F64)
            }
            ("strtod" | "atof", _) if args.len() <= 2 => {
                if args.len() == 2 && self.kind(self.tree.bare(args[1])) != k::NULLPTR {
                    return Err("strtod with an end pointer".into());
                }
                let s = self.wanted(args[0], &T::Str)?;
                E::new(format!("{}.trim().parse::<f64>().unwrap_or(0.0)", paren(&s)), T::F64)
            }
            ("atoi" | "atol" | "atoll", 1) => {
                let s = self.wanted(args[0], &T::Str)?;
                let ty = if name == "atoll" { T::I64 } else { T::I32 };
                E::new(format!("{}.trim().parse::<{}>().unwrap_or(0)", paren(&s), ty.rust()), ty)
            }
            ("strlen", 1) => {
                let s = self.wanted(args[0], &T::Str)?;
                E::new(format!("{}.len()", paren(&s)), T::Usize)
            }
            ("strcmp", 2) => {
                let a = self.wanted(args[0], &T::Str)?;
                let b = self.wanted(args[1], &T::Str)?;
                E::new(format!("({}.cmp({b}) as i32)", paren(&a)), T::I32)
            }
            ("time", 1) if self.kind(self.tree.bare(args[0])) == k::NULLPTR => E::new(
                "(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()) as i64)",
                T::I64,
            ),
            (n, c) => return Err(format!("a call to `{n}` ({c} arguments)")),
        })
    }

    /// `dil::net::get(url, cb)` -> `rdil_net::get(cx, &url, move |cx, r| ..)`: its rdil twin,
    /// by name (D77), with that twin's signature.
    fn dil_call(&mut self, id: NodeId, rest: &str, args: &[NodeId]) -> R<E> {
        // dil::log_info(tag, fmt, ...): printf-style, rdil's takes the text made
        if let Some(level) = rest.strip_prefix("log_")
            && matches!(level, "info" | "warning" | "error" | "debug")
            && args.len() >= 2
        {
            let tag = self.wanted(args[0], &T::Str)?;
            let fb = self.tree.bare(args[1]);
            if self.kind(fb) != k::STRING_LIT {
                return Err(format!("dil::log_{level} with a format that is not a literal"));
            }
            let mut bytes = Vec::new();
            for t in self.tree.n(fb).toks.clone() {
                bytes.extend(super::names::cxx_lit_bytes(&t).ok_or("the format's literal")?);
            }
            let fmt = String::from_utf8(bytes).map_err(|_| "a format that is not UTF-8")?;
            let (rfmt, kinds) = printf_format(&fmt)?;
            if args.len() - 2 != kinds.len() {
                return Err(format!("dil::log_{level}: {} arguments for {} conversions", args.len() - 2, kinds.len()));
            }
            let mut xs = Vec::new();
            for (&a, kind) in args[2..].iter().zip(&kinds) {
                let e = self.written(a)?;
                xs.push(match kind {
                    'c' => format!("(({}) as u8 as char)", e.code),
                    '*' => format!("(({}) as usize)", e.code),
                    'f' if e.ty.is_int() => format!("(({}) as f64)", e.code),
                    _ => e.code,
                });
            }
            let lit = super::names::rust_str_lit(&rfmt);
            let args_s = if xs.is_empty() { String::new() } else { format!(", {}", xs.join(", ")) };
            let f = if level == "debug" { "info" } else { level };
            return Ok(E::new(format!("rdil_core::log::{f}({tag}, &format!({lit}{args_s}))"), T::Unit));
        }
        // dil::date_year(d): a method of rdil's Date
        if let Some(m) = rest.strip_prefix("date_")
            && !args.is_empty()
            && let Some(sig) = self.index.method("rdil_text::date::Date", m).cloned()
            && !sig.recv.is_empty()
        {
            let d = self.written(args[0])?;
            if matches!(d.ty.base(), T::Named(p) if p == "rdil_text::date::Date") {
                let mut xs = Vec::new();
                for &a in &args[1..] {
                    xs.push(self.written(a)?.code);
                }
                let rt = of_rust(&sig.ret, "rdil_text::date::Date", "rdil_text", self.index);
                return Ok(E::new(format!("{}.{m}({})", paren(&d.code), xs.join(", ")), rt));
            }
        }
        let parts: Vec<&str> = rest.split("::").collect();
        let mut found = None;
        for cand in super::names::rdil_paths(&parts) {
            if let Some(s) = self.index.func(&cand) {
                found = Some((cand, s.clone()));
                break;
            }
            // a static of a type: dil::bt::Link::create
            if let Some((ty, m)) = cand.rsplit_once("::")
                && let Some(s) = self.index.method(ty, m)
                && s.recv.is_empty()
            {
                found = Some((cand, s.clone()));
                break;
            }
        }
        if found.is_none()
            && let Some(kr) = parts.first().and_then(|p| super::names::crate_of(p))
        {
            let name = parts.last().copied().unwrap_or("");
            let pre = format!("{kr}::");
            let hits: Vec<(String, Sig)> = self.index.fns.iter().filter(|(p, _)| p.starts_with(&pre) && p.rsplit("::").next() == Some(name) && self.index.is_public(p)).map(|(p, v)| (p.clone(), v[0].clone())).collect();
            if hits.len() == 1 {
                found = hits.into_iter().next();
            }
        }
        let (path, sig) = found.ok_or_else(|| format!("dil::{rest} (no rdil twin found)"))?;
        let kr = krate(&path);
        let self_ty = path.rsplit_once("::").map(|x| x.0.to_string()).unwrap_or_default();
        let h = self.rust_args(&sig, &self_ty, args)?;
        let mut rt = of_rust(&sig.ret, &self_ty, &kr, self.index);
        if !rt.known() {
            let c = self.ty_of(id);
            rt = if c.known() { c } else { rt };
        }
        Ok(self.with_hoisted(h, |xs| format!("{path}({})", xs.join(", ")), rt))
    }

    /// A lambda as a Rust closure taking `ps` (rdil's callback shape). Its captures are
    /// owned copies; a screen it captured is reached through `me.with(cx, ..)` (D77),
    /// which then holds the whole body.
    pub fn lambda(&mut self, id: NodeId, ps: &[T], ret: &T, boxed: bool) -> R<String> {
        let kids = self.tree.kids(id).to_vec();
        let mut cxx_params: Vec<NodeId> = Vec::new();
        let mut body = None;
        let mut captures: Vec<String> = Vec::new();
        for &c in &kids {
            let n = self.tree.n(c);
            match n.kind {
                k::PARM => cxx_params.push(c),
                k::COMPOUND => body = Some(c),
                k::VARIABLE_REF => {
                    if let Some(r) = &n.refd {
                        captures.push(r.usr.clone());
                    }
                }
                _ => {}
            }
        }
        let body = body.ok_or("a lambda without a body")?;
        // what the body reads of the enclosing scopes is captured too ([&] / [=])
        let mut outer: Vec<String> = captures.clone();
        self.tree.walk(body, &mut |c| {
            if let Some(r) = &self.tree.n(c).refd
                && matches!(r.kind, k::VAR | k::PARM)
                && self.var(&r.usr).is_some()
                && !outer.contains(&r.usr)
            {
                outer.push(r.usr.clone());
            }
        });
        let mut pre = Vec::new();
        let mut me_var: Option<(String, String, String)> = None;
        let mut inner_vars: Vec<(String, super::Var)> = Vec::new();
        for usr in &outer {
            let Some(v) = self.var(usr).cloned() else { continue };
            match &v.ty {
                T::Me(c, m) => {
                    if me_var.is_some() {
                        return Err("a lambda holding two screens".into());
                    }
                    me_var = Some((v.name.clone(), c.clone(), m.clone()));
                    inner_vars.push((usr.clone(), v.clone()));
                }
                T::View(..) => return Err("a lambda holding the screen itself (keep `&self` in a variable first)".into()),
                T::Str | T::Ref(_) if v.ty == T::Str || matches!(&v.ty, T::Ref(x) if **x == T::String) => {
                    pre.push(format!("let {} = {}.to_string();", v.name, v.name));
                    inner_vars.push((usr.clone(), super::Var { name: v.name.clone(), ty: T::String }));
                }
                T::Ref(x) => {
                    if !self.clones(x) {
                        return Err(format!("a lambda holding a {} (not Clone)", x.rust()));
                    }
                    pre.push(format!("let {} = {}.clone();", v.name, v.name));
                    inner_vars.push((usr.clone(), super::Var { name: v.name.clone(), ty: (**x).clone() }));
                }
                t if t.is_copy() => inner_vars.push((usr.clone(), v.clone())),
                t => {
                    if !self.clones(t) {
                        return Err(format!("a lambda holding a {} (not Clone)", t.rust()));
                    }
                    pre.push(format!("let {} = {}.clone();", v.name, v.name));
                    inner_vars.push((usr.clone(), v.clone()));
                }
            }
        }
        // the closure's parameters: the context where rdil hands one, then C++'s
        let mut rust_params = Vec::new();
        let mut later_clones = Vec::new();
        let mut ci = 0;
        let mut has_cx = false;
        self.push_scope();
        for (usr, v) in &inner_vars {
            self.declare(usr, &v.name, v.ty.clone());
        }
        for p in ps {
            if *p == T::Cx {
                rust_params.push("cx: &mut rdil_ui::Cx".to_string());
                has_cx = true;
                continue;
            }
            let Some(&cp) = cxx_params.get(ci) else {
                rust_params.push(format!("_: {}", p.rust()));
                continue;
            };
            ci += 1;
            let cn = self.tree.n(cp).clone();
            let name = super::names::ident(if cn.name.is_empty() { "_" } else { &cn.name });
            rust_params.push(format!("{name}: {}", p.rust()));
            let usr = self.param_usr(cp);
            // a screen reached later: the closure's own parameters are kept as owned values
            let ty = if me_var.is_some() {
                match p {
                    T::Ref(x) => {
                        if !self.clones(x) {
                            self.pop_scope();
                            return Err(format!("a callback's {} kept for the screen (not Clone)", x.rust()));
                        }
                        later_clones.push(format!("let {name} = {name}.clone();"));
                        (**x).clone()
                    }
                    T::Str => {
                        later_clones.push(format!("let {name} = {name}.to_string();"));
                        T::String
                    }
                    t => t.clone(),
                }
            } else {
                p.clone()
            };
            self.declare(&usr, &name, ty);
        }
        if ci < cxx_params.len() {
            self.pop_scope();
            return Err(format!("a callback with {} parameters where rdil gives {}", cxx_params.len(), ci));
        }
        let saved_indent = self.indent;
        let out;
        if let Some((mv, comp, module)) = &me_var {
            if !has_cx {
                self.pop_scope();
                return Err("a screen written from a callback rdil gives no context".into());
            }
            // inside: the screen is its view
            self.push_scope();
            let usr = outer.iter().find(|u| self.var(u).is_some_and(|v| v.name == *mv)).cloned().unwrap_or_default();
            self.declare(&usr, mv, T::View(comp.clone(), module.clone()));
            self.push_cx(&format!("{mv}.cx()"));
            self.indent = saved_indent + 2;
            let b = self.block_body(body, &T::Unit);
            self.pop_cx();
            self.pop_scope();
            let p = "    ".repeat(saved_indent + 1);
            let lc = if later_clones.is_empty() { String::new() } else { format!("{p}{}\n", later_clones.join(" ")) };
            out = format!("move |{}| {{\n{lc}{p}{mv}.with(cx, move |{mv}| {{\n{b}{p}}});\n{}}}", rust_params.join(", "), "    ".repeat(saved_indent));
        } else {
            if has_cx {
                self.push_cx("cx");
            } else {
                self.push_cx_none();
            }
            self.indent = saved_indent + 1;
            let b = self.block_body(body, ret);
            self.pop_cx();
            out = format!("move |{}| {{\n{b}{}}}", rust_params.join(", "), "    ".repeat(saved_indent));
        }
        self.indent = saved_indent;
        self.pop_scope();
        let closure = if boxed { format!("Box::new({out})") } else { out };
        if pre.is_empty() {
            Ok(closure)
        } else {
            let p = "    ".repeat(saved_indent + 1);
            Ok(format!("{{\n{p}{}\n{p}{closure}\n{}}}", pre.join(&format!("\n{p}")), "    ".repeat(saved_indent)))
        }
    }

    /// A callback rdil gives no context: whatever wants one inside fails.
    pub fn push_cx_none(&mut self) {
        self.cx.push(String::new());
        self.cx.pop();
        // (an empty entry would read as a context; the stack is left as the caller's
        // minus nothing: a lambda without cx sees the enclosing one, which it cannot
        // use, so the enclosing one is hidden)
        self.cx.push("\u{0}".into());
    }

    pub fn param_usr(&self, id: NodeId) -> String {
        let n = self.tree.n(id);
        if n.usr.is_empty() { format!("parm@{}:{}:{}:{}", n.pfile, n.pline, n.pcol, n.name) } else { n.usr.clone() }
    }
}

/// The view's setter for a .dil property `p` (rdilc: `set_<snake>`, D30).
pub fn setter_name(p: &str) -> String {
    super::names::snake(p).trim_start_matches("r#").to_string()
}

/// Arguments worked out ahead of a call (when the context borrows the view).
#[derive(Default)]
pub struct Hoist {
    pub lets: Vec<String>,
    pub args: Vec<String>,
}

impl Hoist {
    fn push(&mut self, code: String, hoist: bool) {
        if hoist {
            let name = format!("dil_cb{}", self.lets.len());
            self.lets.push(format!("let {name} = {code};"));
            self.args.push(name);
        } else {
            self.args.push(code);
        }
    }
}

/// The assignment operator among an unexposed expression's tokens (at depth 0).
fn assign_op(toks: &[String]) -> Option<String> {
    let mut depth = 0i32;
    for t in toks {
        match t.as_str() {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => depth -= 1,
            "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "|=" | "&=" | "^=" | "<<=" | ">>=" if depth == 0 => return Some(t.clone()),
            _ => {}
        }
    }
    None
}

impl Xl<'_> {
    /// `l op r` for an assignment operator.
    pub fn assign(&mut self, lhs: NodeId, rhs: NodeId, op: &str) -> R<E> {
        let l = self.ex(lhs, None)?;
        if !l.place {
            return Err("an assignment to a temporary".into());
        }
        let lt = match &l.ty {
            T::RefMut(t) => (**t).clone(),
            t => t.clone(),
        };
        let target = if matches!(l.ty, T::RefMut(_)) { format!("*{}", l.code) } else { l.code.clone() };
        if op == "+=" && lt == T::String {
            let r = self.wanted(rhs, &T::Str)?;
            return Ok(E::new(format!("{target}.push_str({r})"), T::Unit));
        }
        let r = match (&lt, self.tree.n(self.tree.bare(rhs)).kind) {
            (T::Fn(ps, ret), k::LAMBDA) => {
                let (ps, ret) = (ps.clone(), ret.clone());
                self.lambda(self.tree.bare(rhs), &ps, &ret, true)?
            }
            _ => self.wanted(rhs, &lt)?,
        };
        if let Some(m) = wrapping(&lt, op.trim_end_matches('=')) {
            return Ok(E::new(format!("{target} = {target}.{m}({r})"), T::Unit));
        }
        Ok(E::new(format!("{target} {op} {r}"), T::Unit))
    }
}

impl Xl<'_> {
    /// A global component's member called from app code: getters take `&Cx`, setters and
    /// functions `&mut Cx` (rdilc's globals, D31).
    fn global_call(&mut self, comp: &str, c: &super::Comp, member: &str, args: &[NodeId]) -> R<E> {
        let cx = self.cx().map(str::to_string).ok_or(super::NO_CX)?;
        let path = format!("crate::{}::{comp}", c.module);
        let (ret, ps) = c.methods.get(member).cloned().ok_or_else(|| format!("{comp} has no `{member}`"))?;
        let unref = |t: &T| match t {
            T::Ref(x) => (**x).clone(),
            T::Str => T::String,
            t => t.clone(),
        };
        if let Some(p) = member.strip_prefix("set_") {
            let a = *args.first().ok_or("a setter without its value")?;
            let t = unref(ps.first().unwrap_or(&T::Unknown("?".into())));
            let v = self.wanted(a, &t)?;
            return Ok(E::new(format!("{{ let dil_v = {v}; {path}::set_{}({cx}, dil_v) }}", setter_name(p)), T::Unit));
        }
        if let Some(f) = member.strip_prefix("fn_") {
            // (DIL's frame context first: rdil's global functions take the context instead)
            let ps: Vec<T> = ps.into_iter().skip(1).collect();
            let call_args: Vec<NodeId> = args.iter().copied().skip(1).collect();
            if ps.len() != call_args.len() {
                return Err(format!("{comp}.{f}: arguments"));
            }
            let mut xs = vec![cx.clone()];
            for (a, t) in call_args.iter().zip(&ps) {
                xs.push(self.wanted(*a, &unref(t))?);
            }
            return Ok(E::new(format!("{path}::fn_{}({})", snake(f).trim_start_matches("r#"), xs.join(", ")), unref(&ret)));
        }
        if !args.is_empty() {
            // a signal of the global's, emitted with its arguments (`ui::Pantry::itemChanged(id)`)
            if ps.len() != args.len() {
                return Err(format!("{comp}::{member}: {} arguments for {}", args.len(), ps.len()));
            }
            let mut xs = vec![cx.clone()];
            for (a, t) in args.iter().zip(&ps) {
                xs.push(self.wanted(*a, &unref(t))?);
            }
            return Ok(E::new(format!("{path}::{}({})", snake(member).trim_start_matches("r#"), xs.join(", ")), T::Unit));
        }
        let ret = match ret {
            T::Ref(x) if *x == T::String => T::Str,
            T::Ref(x) => *x,
            t => t,
        };
        Ok(E::new(format!("{path}::{}(&*{cx})", snake(member)), ret))
    }
}
