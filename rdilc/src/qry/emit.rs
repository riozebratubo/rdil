//! A resolved .qry, as Rust (dilc's dil_qry_emit.cpp, the generated-code half).
//!
//! One module of text per .qry: the file's enums (each a `SqlEnum`), a module per Database
//! (its migrations and tables as static data, migrate(), check_schema(), the connection a
//! .dil's Query runs on), and a struct per query block, in a module of its group's name:
//! typed setters, `run(db)`, `run_async(cx, db, done)`, the string-keyed `run_text`, its
//! descriptor, and a `<Name>Result` that derefs to the runtime's `Outcome`. A native type
//! (`entity: native "app::Post"`) is the app's Rust type at `crate::app::Post`; its members
//! are read and written as fields (D74), and a `map natural` pairing goes through
//! `rdil_sql::qry::map::Entity` (rdil_sql::entity!).

use super::ast::*;
use super::expr::{qry_expr_text, qry_real_text, qry_type_of};
use super::map::set_order;
use std::fmt::Write as _;

/// What the emitter needs besides the file.
#[derive(Clone, Debug, Default)]
pub struct QryEmitOptions {
    /// "app.qry", for comments
    pub source_name: String,
    /// the files the sema read beside this one (a Database a query names may be in one)
    pub context: Vec<std::rc::Rc<QryFile>>,
    /// the module each context file compiled to (siblings of this one)
    pub context_modules: Vec<String>,
    /// where the app's types a .qry names live ("crate": `app::Post` is crate::app::Post)
    pub native_root: String,
}

fn lit(s: &str) -> String {
    format!("{s:?}")
}

const Q: &str = "rdil_sql::qry";

fn field_enum(t: QType) -> &'static str {
    match t {
        QType::Int => "FieldType::Int",
        QType::Real => "FieldType::Real",
        QType::Bool => "FieldType::Bool",
        QType::String => "FieldType::String",
        QType::IntList => "FieldType::IntList",
        QType::RealList => "FieldType::RealList",
        QType::StringList => "FieldType::StringList",
        QType::Enum => "FieldType::Enum",
    }
}

fn col_enum(t: QColType) -> &'static str {
    match t {
        QColType::Int => "ColType::Int",
        QColType::Real => "ColType::Real",
        QColType::String => "ColType::String",
        QColType::Bool => "ColType::Bool",
        QColType::Bytes => "ColType::Bytes",
    }
}

fn col_rust(t: QColType) -> &'static str {
    match t {
        QColType::Int => "i64",
        QColType::Real => "f64",
        QColType::Bool => "bool",
        QColType::String => "String",
        QColType::Bytes => "Vec<u8>",
    }
}

/// A property's value type.
fn value_type(t: &QTypeRef) -> String {
    match t.kind {
        QType::Int => "i64".into(),
        QType::Real => "f64".into(),
        QType::Bool => "bool".into(),
        QType::String => "String".into(),
        QType::IntList => "Vec<i64>".into(),
        QType::RealList => "Vec<f64>".into(),
        QType::StringList => "Vec<String>".into(),
        QType::Enum => t.en.clone(),
    }
}

fn int_lit(text: &str) -> String {
    if text == "-9223372036854775808" { "i64::MIN".into() } else { format!("{text}i64") }
}

fn real_lit(text: &str) -> String {
    let t = text.to_string();
    if t.contains(['.', 'e', 'E', 'i', 'n']) { format!("{t}f64") } else { format!("{t}.0f64") }
}

/// A property's default, as its value type.
fn literal_rust(t: &QTypeRef, l: &QLiteral) -> String {
    match t.kind {
        QType::Int => int_lit(&l.text),
        QType::Real => real_lit(&l.text),
        QType::Bool => l.text.clone(),
        QType::String => format!("String::from({})", lit(&l.text)),
        QType::Enum => format!("{}::{}", t.en, l.text),
        _ => {
            let el = QTypeRef { kind: super::expr::qtype_elem(t.kind), en: String::new() };
            format!("vec![{}]", l.items.iter().map(|i| literal_rust(&el, i)).collect::<Vec<_>>().join(", "))
        }
    }
}

/// An `on null` literal, typed by the .qry: what NullLit takes.
fn null_lit(kind: QType, en: &str, l: &QLiteral) -> String {
    match kind {
        QType::Int => int_lit(&l.text),
        QType::Real => real_lit(&l.text),
        QType::Bool => l.text.clone(),
        QType::String => lit(&l.text),
        QType::Enum => format!("{en}::{}", l.text),
        _ => "()".into(),
    }
}

fn required(p: &QryProp) -> bool {
    !p.has_default && !p.omit
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

thread_local! {
    static NATIVE_ROOT: std::cell::RefCell<String> = std::cell::RefCell::new("crate".into());
}

/// An app's type named in the .qry ("app::Post") as Rust: under the native root.
fn native_path(t: &str) -> String {
    let t = t.trim().trim_start_matches("::");
    if t.starts_with("crate::") { t.to_string() } else { NATIVE_ROOT.with(|r| format!("{}::{t}", r.borrow())) }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Payload {
    None,
    Scalar,
    List,
    One,
    Exists,
    Values,
    Pairs,
}

fn payload(q: &QryQuery) -> Payload {
    if q.mapping.rows {
        return if q.mapping.shape == QReturns::One { Payload::One } else { Payload::List };
    }
    if !q.returns.set {
        return Payload::None;
    }
    match QReturns::from_i32(q.returns.v) {
        QReturns::ScalarInt | QReturns::ScalarReal | QReturns::ScalarString | QReturns::ScalarBool => Payload::Scalar,
        QReturns::Values => Payload::Values,
        QReturns::Pairs => Payload::Pairs,
        QReturns::Exists => Payload::Exists,
        _ => Payload::None,
    }
}

fn scalar_type(r: QReturns) -> &'static str {
    match r {
        QReturns::ScalarInt => "i64",
        QReturns::ScalarReal => "f64",
        QReturns::ScalarString => "String",
        QReturns::ScalarBool => "bool",
        _ => "()",
    }
}

fn scalar_kind(r: QReturns) -> &'static str {
    match r {
        QReturns::ScalarInt => "ScalarKind::Int",
        QReturns::ScalarReal => "ScalarKind::Real",
        QReturns::ScalarString => "ScalarKind::Text",
        QReturns::ScalarBool => "ScalarKind::Bool",
        _ => "ScalarKind::None",
    }
}

fn value_rust(q: &QryQuery) -> String {
    let t = col_rust(q.values_type);
    if q.values_optional { format!("Option<{t}>") } else { t.to_string() }
}

fn has_instance(q: &QryQuery) -> bool {
    q.kind.set && q.instance.set
}

fn boxed(q: &QryQuery) -> bool {
    q.entity.set && q.entity_boxed
}

fn has_model(q: &QryQuery) -> bool {
    q.into_model.set
}

fn writes(q: &QryQuery) -> bool {
    matches!(QKind::from_i32(q.kind.v), QKind::Insert | QKind::Upsert)
}

fn inst_elem_type(q: &QryQuery) -> String {
    let t = native_path(&q.entity.v);
    if boxed(q) { format!("Box<{t}>") } else { t }
}

/// What run() takes for its instance: "" for none.
fn inst_param(q: &QryQuery) -> String {
    if !has_instance(q) {
        return String::new();
    }
    let m = if writes(q) { "&mut " } else { "&" };
    if q.instance_many { format!("dil_rows: {m}Vec<{}>", inst_elem_type(q)) } else { format!("{}: {m}{}", q.instance.v, native_path(&q.entity.v)) }
}

fn inst_name(q: &QryQuery) -> String {
    if q.instance_many { "dil_rows".into() } else { q.instance.v.clone() }
}

fn inst_value_type(q: &QryQuery) -> String {
    if q.instance_many { format!("Vec<{}>", inst_elem_type(q)) } else { native_path(&q.entity.v) }
}

/// What execute/Run/Batch are told of the statement cache.
fn cache_args(q: &QryQuery) -> String {
    format!("{}, std::ptr::addr_of!(K{}_DESC) as usize", q.checked.ran, q.name)
}

/// rdil_sql's escaping of a string as a Rust String expression.
fn rust_string(s: &str) -> String {
    format!("String::from({})", lit(s))
}

struct Emitter<'a> {
    f: &'a QryFile,
    opt: &'a QryEmitOptions,
}

impl<'a> Emitter<'a> {
    fn db_of(&self, q: &QryQuery) -> Option<&'a QryDatabase> {
        match q.db? {
            QryDbRef::Own(i) => self.f.databases.get(i),
            QryDbRef::Context(f, i) => self.opt.context.get(f).and_then(|c| c.databases.get(i)),
        }
    }

    /// The path to the module of the query's Database, from a query written in `group`.
    fn db_path(&self, q: &QryQuery, group: &str) -> String {
        let sup = if group.is_empty() { "" } else { "super::" };
        let id = self.db_of(q).map_or(String::new(), |d| d.id.clone());
        match q.db {
            Some(QryDbRef::Context(f, _)) => format!("{sup}super::{}::{id}", self.opt.context_modules.get(f).cloned().unwrap_or_default()),
            _ => format!("{sup}{id}"),
        }
    }

    fn per_thread(&self, q: &QryQuery) -> bool {
        self.db_of(q).is_some_and(|d| d.connection.set && d.connection.v == "per_thread")
    }

    fn queries(&self) -> Vec<&'a QryQuery> {
        self.f.queries.iter().filter(|q| q.has_query && q.db.is_some()).collect()
    }

    fn scope_of(&self, q: &'a QryQuery) -> QScope<'a> {
        QScope { props: Some(&q.props), enums: Some(&self.f.enums), has_table: q.table.set, table: &q.table.v, instance: if has_instance(q) { q.row_name() } else { "" } }
    }

    // ---- expressions (dil_qry_expr.cpp's qry_cxx_value / qry_cxx_cond) ----

    fn value(&self, e: &QExpr, sc: &QScope) -> String {
        let a = |x: &Option<QExprPtr>| x.as_deref().map_or("0".to_string(), |x| self.value(x, sc));
        match e.kind {
            QExprKind::Int => format!("({})", if e.i == i64::MIN { "i64::MIN".to_string() } else { format!("{}i64", e.i) }),
            QExprKind::Real => format!("({}f64)", qry_real_text(e.r)),
            QExprKind::Bool => e.b.to_string(),
            QExprKind::Null => "()".into(),
            QExprKind::Str => rust_string(&super::expr::unescape_plain(&e.text)),
            QExprKind::Name => {
                if sc.props.is_some_and(|ps| ps.iter().any(|p| p.name == e.text)) {
                    format!("{Q}::val(&self.{}_)", e.text)
                } else if e.text == "table" {
                    rust_string(sc.table)
                } else {
                    e.text.clone()
                }
            }
            QExprKind::Member => {
                if !sc.instance.is_empty() && e.text == sc.instance {
                    format!("{}.{}.clone()", e.text, e.member)
                } else if sc.enums.is_some_and(|es| es.iter().any(|en| en.name == e.text)) {
                    format!("{}::{}", e.text, e.member)
                } else {
                    let p = sc.props.and_then(|ps| ps.iter().find(|p| p.name == e.text));
                    match p.map(|p| p.ty.kind) {
                        Some(QType::String) => format!("{Q}::len_str(&self.{}_)", e.text),
                        _ => format!("{Q}::len_list(&self.{}_)", e.text),
                    }
                }
            }
            QExprKind::Unary => {
                if e.text == "!" {
                    return format!("(!{})", e.a.as_deref().map_or("true".to_string(), |x| self.cond(x, sc)));
                }
                let inner = a(&e.a);
                if e.a.as_deref().is_some_and(|x| qry_type_of(x, sc, None).k == QTyK::Int) { format!("{Q}::ineg({inner})") } else { format!("(-{inner})") }
            }
            QExprKind::Binary => {
                let op = e.text.as_str();
                let (l, r) = (e.a.as_deref(), e.b2.as_deref());
                if op == "&&" || op == "||" {
                    return format!("({} {op} {})", l.map_or("true".into(), |x| self.cond(x, sc)), r.map_or("true".into(), |x| self.cond(x, sc)));
                }
                if op == "==" || op == "!=" {
                    let (an, bn) = (l.is_some_and(|x| x.kind == QExprKind::Null), r.is_some_and(|x| x.kind == QExprKind::Null));
                    if an || bn {
                        let other = if an { r } else { l };
                        let has = match other {
                            Some(o) if o.kind == QExprKind::Name && sc.props.is_some_and(|ps| ps.iter().any(|p| p.name == o.text)) => format!("self.{}_.is_some()", o.text),
                            Some(o) if o.kind == QExprKind::Member && !sc.instance.is_empty() && o.text == sc.instance => format!("{Q}::map::IsSet::is_set(&{}.{})", o.text, o.member),
                            _ => "true".into(),
                        };
                        return if op == "==" { format!("(!{has})") } else { format!("({has})") };
                    }
                }
                let lt = l.map(|x| qry_type_of(x, sc, None).k);
                let rt = r.map(|x| qry_type_of(x, sc, None).k);
                let ints = lt == Some(QTyK::Int) && rt == Some(QTyK::Int);
                let (la, ra) = (a(&e.a), a(&e.b2));
                match op {
                    "/" if ints => format!("{Q}::idiv({la}, {ra})"),
                    "%" if ints => format!("{Q}::imod({la}, {ra})"),
                    "/" => format!("{Q}::rdiv(({la}) as f64, ({ra}) as f64)"),
                    "+" if ints => format!("{Q}::iadd({la}, {ra})"),
                    "-" if ints => format!("{Q}::isub({la}, {ra})"),
                    "*" if ints => format!("{Q}::imul({la}, {ra})"),
                    "+" if qry_type_of(e, sc, None).k == QTyK::String => format!("format!(\"{{}}{{}}\", {la}, {ra})"),
                    "+" | "-" | "*" if lt == Some(QTyK::Real) || rt == Some(QTyK::Real) => format!("(({la}) as f64 {op} ({ra}) as f64)"),
                    "<" | "<=" | ">" | ">=" | "==" | "!=" if (lt == Some(QTyK::Real)) != (rt == Some(QTyK::Real)) && matches!(lt, Some(QTyK::Int | QTyK::Real)) && matches!(rt, Some(QTyK::Int | QTyK::Real)) => format!("(({la}) as f64 {op} ({ra}) as f64)"),
                    _ => format!("({la} {op} {ra})"),
                }
            }
            QExprKind::Ternary => {
                let t = qry_type_of(e, sc, None);
                let (mut y, mut n) = (a(&e.b2), a(&e.c));
                if t.k == QTyK::Real {
                    y = format!("(({y}) as f64)");
                    n = format!("(({n}) as f64)");
                }
                format!("(if {} {{ {y} }} else {{ {n} }})", e.a.as_deref().map_or("true".into(), |x| self.cond(x, sc)))
            }
        }
    }

    /// A condition: an optional property on its own is true when it is set.
    fn cond(&self, e: &QExpr, sc: &QScope) -> String {
        if e.kind == QExprKind::Name
            && let Some(p) = sc.props.and_then(|ps| ps.iter().find(|p| p.name == e.text))
            && p.omit
            && p.ty.kind != QType::Bool
        {
            return format!("self.{}_.is_some()", e.text);
        }
        self.value(e, sc)
    }

    // ---- binds and holes ----

    fn bind_stmt(&self, q: &QryQuery, piece: &QPiece) -> String {
        if let Some((inst, member)) = piece.text.split_once('.') {
            let read = format!("&{inst}.{member}");
            return if piece.as_ == "text" { format!("a.bind_value_text({read});") } else { format!("a.bind_value({read});") };
        }
        let Some(p) = q.props.iter().find(|p| p.name == piece.text) else { return "a.bind_null();".into() };
        let m = format!("self.{}_", p.name);
        match p.ty.kind {
            QType::Int => {
                if piece.as_ == "text" { format!("a.bind_int_as_text({m});") } else { format!("a.bind_int({m});") }
            }
            QType::Real => {
                if piece.as_ == "text" { format!("a.bind_real_as_text({m});") } else { format!("a.bind_real({m});") }
            }
            QType::Bool => format!("a.bind_bool({m});"),
            QType::String => format!("a.bind_text({m}.as_deref());"),
            QType::IntList => format!("a.bind_ints({m}.as_deref());"),
            QType::RealList => format!("a.bind_reals({m}.as_deref());"),
            QType::StringList => format!("a.bind_texts({m}.as_deref());"),
            QType::Enum => {
                let as_text = match piece.as_.as_str() {
                    "int" => false,
                    "text" => true,
                    _ => q.checked.bind_as.get(&piece.id).copied().unwrap_or(0) == 1,
                };
                format!("a.bind({m}.map_or({Q}::Bind::Null, |v| {Q}::map::enum_bind(v, {as_text})));")
            }
        }
    }

    fn write_pieces(&self, o: &mut String, q: &QryQuery, t: &QTemplate, pad: &str) {
        for p in t {
            match p.kind {
                QPieceKind::Text => {
                    let _ = writeln!(o, "{pad}a.text({});", lit(&p.text));
                }
                QPieceKind::Bind => {
                    let _ = writeln!(o, "{pad}{}", self.bind_stmt(q, p));
                }
                QPieceKind::Hole => {}
            }
        }
    }

    fn writes_nothing(e: &QExpr) -> bool {
        match e.kind {
            QExprKind::Str => e.frag.is_empty(),
            QExprKind::Ternary => e.b2.as_deref().is_some_and(Self::writes_nothing) && e.c.as_deref().is_some_and(Self::writes_nothing),
            _ => false,
        }
    }

    fn internal_error(o: &mut String, e: &QExpr) {
        let text = one_line(&qry_expr_text(e)).replace(['"', '\\'], "'");
        let _ = writeln!(o, "compile_error!(\"rdilc internal error: a {{{{ {text} }}}} it has no way to write\");");
    }

    fn write_number(&self, o: &mut String, e: &QExpr, sc: &QScope, pad: &str) -> bool {
        match qry_type_of(e, sc, None).k {
            QTyK::Int => {
                let _ = writeln!(o, "{pad}a.text(&({}).to_string());", self.value(e, sc));
                true
            }
            QTyK::Real => {
                let _ = writeln!(o, "{pad}a.text(&{Q}::real_text(({}) as f64));", self.value(e, sc));
                true
            }
            _ => false,
        }
    }

    fn write_expr(&self, o: &mut String, q: &QryQuery, e: &QExpr, sc: &QScope, pad: &str) {
        match e.kind {
            QExprKind::Str => self.write_pieces(o, q, &e.frag, pad),
            QExprKind::Int => {
                let _ = writeln!(o, "{pad}a.text({});", lit(&e.i.to_string()));
            }
            QExprKind::Real => {
                let _ = writeln!(o, "{pad}a.text({});", lit(&qry_real_text(e.r)));
            }
            QExprKind::Ternary => {
                let (Some(c), Some(y), Some(n)) = (e.a.as_deref(), e.b2.as_deref(), e.c.as_deref()) else { return Self::internal_error(o, e) };
                let (ye, ne) = (Self::writes_nothing(y), Self::writes_nothing(n));
                let inner = format!("{pad}    ");
                if ye && ne {
                    return;
                }
                if ye {
                    let _ = writeln!(o, "{pad}if !{} {{", self.cond(c, sc));
                    self.write_expr(o, q, n, sc, &inner);
                    let _ = writeln!(o, "{pad}}}");
                    return;
                }
                let _ = writeln!(o, "{pad}if {} {{", self.cond(c, sc));
                self.write_expr(o, q, y, sc, &inner);
                if ne {
                    let _ = writeln!(o, "{pad}}}");
                } else {
                    let _ = writeln!(o, "{pad}}} else {{");
                    self.write_expr(o, q, n, sc, &inner);
                    let _ = writeln!(o, "{pad}}}");
                }
            }
            QExprKind::Binary => {
                if e.text == "+" && qry_type_of(e, sc, None).k == QTyK::String {
                    if let (Some(l), Some(r)) = (e.a.as_deref(), e.b2.as_deref()) {
                        self.write_expr(o, q, l, sc, pad);
                        self.write_expr(o, q, r, sc, pad);
                    }
                } else if !self.write_number(o, e, sc, pad) {
                    Self::internal_error(o, e);
                }
            }
            QExprKind::Unary => {
                if !self.write_number(o, e, sc, pad) {
                    Self::internal_error(o, e);
                }
            }
            QExprKind::Member => {
                if sc.enums.is_some_and(|es| es.iter().any(|en| en.name == e.text)) {
                    let _ = writeln!(o, "{pad}a.text({});", lit(&e.member));
                } else if !self.write_number(o, e, sc, pad) {
                    Self::internal_error(o, e);
                }
            }
            QExprKind::Name => {
                if let Some(p) = q.props.iter().find(|p| p.name == e.text) {
                    let m = format!("self.{}_", p.name);
                    let line = match p.ty.kind {
                        QType::Enum => format!("a.text({Q}::SqlEnum::name_of({Q}::val(&{m})));"),
                        QType::String => format!("a.text(&{Q}::val(&{m}));"),
                        QType::Int => format!("a.text(&{Q}::val(&{m}).to_string());"),
                        QType::Real => format!("a.text(&{Q}::real_text({Q}::val(&{m})));"),
                        QType::Bool => format!("a.text(if {Q}::val(&{m}) {{ \"1\" }} else {{ \"0\" }});"),
                        _ => return Self::internal_error(o, e),
                    };
                    let _ = writeln!(o, "{pad}{line}");
                } else if e.text == "table" && sc.has_table {
                    let _ = writeln!(o, "{pad}a.text({});", lit(sc.table));
                } else {
                    Self::internal_error(o, e);
                }
            }
            _ => Self::internal_error(o, e),
        }
    }

    fn pieces(&self, o: &mut String, q: &QryQuery, sc: &QScope, pad: &str) {
        for p in &q.tmpl {
            match p.kind {
                QPieceKind::Text => {
                    let _ = writeln!(o, "{pad}a.text({});", lit(&p.text));
                }
                QPieceKind::Bind => {
                    let _ = writeln!(o, "{pad}{}", self.bind_stmt(q, p));
                }
                QPieceKind::Hole => {
                    if let Some(e) = &p.expr {
                        let _ = writeln!(o, "{pad}// {{{{ {} }}}}", one_line(&qry_expr_text(e)));
                        let _ = writeln!(o, "{pad}{{");
                        self.write_expr(o, q, e, sc, &format!("{pad}    "));
                        let _ = writeln!(o, "{pad}}}");
                    }
                }
            }
        }
    }

    // ---- the file ----

    fn run(&self) -> String {
        let mut o = String::new();
        let _ = writeln!(o, "// Generated by rdilc from {} -- do not edit.\n//\n// One struct per query block, with the descriptor it was compiled to. The .qry itself\n// does not reach the device: what does is the SQL below, cut into text, binds and holes\n// that rdilc already checked.\n", self.opt.source_name);
        // (included into a module the glue declares with its allow list: no inner attributes)
        let _ = writeln!(o, "use rdil_sql::qry::{{self as dil_q, Assembly, Bind, Clock, ColSpec, ColType, ColumnDesc, Columns, DatabaseDesc, EnsureColumnDesc, Failure, FieldDesc, FieldType, FunctionDesc, GenKind, MigrationDesc, NameRule, Outcome, QueryDesc, Run, Scalar, ScalarKind, TableDesc, TextResult, Cell, SqlEnum}};\nuse rdil_sql::qry::map::{{self as dil_map, FromCell, ToBind, Entity, NullLit, IsSet, SetInt}};\nuse rdil_sql::Database;\n");
        for nb in &self.f.natives {
            let _ = writeln!(o, "// {}:{} -- native block\n{}", self.opt.source_name, nb.line, nb.text);
        }
        for e in &self.f.enums {
            self.enum_decl(&mut o, e);
        }
        for db in self.f.databases.iter().filter(|d| d.has_id) {
            self.database(&mut o, db);
        }
        for q in self.queries().into_iter().filter(|q| q.group.is_empty()) {
            self.query(&mut o, q, "");
        }
        let mut groups: Vec<&str> = Vec::new();
        for q in self.queries() {
            if !q.group.is_empty() && !groups.contains(&q.group.as_str()) {
                groups.push(&q.group);
            }
        }
        for g in &groups {
            let _ = writeln!(o, "\npub mod {g} {{\n    use super::*;");
            for q in self.queries().into_iter().filter(|q| q.group == *g) {
                self.query(&mut o, q, g);
            }
            let _ = writeln!(o, "}} // mod {g}");
        }
        let all = self.queries();
        let _ = writeln!(o, "\n/// The file's blocks, registered once (rdilc's build glue calls it at start-up).\npub fn dil_register_queries() {{");
        if !all.is_empty() {
            let list: Vec<String> = all.iter().map(|q| format!("{}{}::desc()", if q.group.is_empty() { String::new() } else { format!("{}::", q.group) }, q.name)).collect();
            let _ = writeln!(o, "    dil_q::register_queries(&[{}]);", list.join(", "));
        }
        let _ = writeln!(o, "}}");
        o
    }

    fn enum_decl(&self, o: &mut String, e: &QryEnum) {
        let _ = writeln!(o, "\n#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]\n#[repr(i64)]\npub enum {} {{", e.name);
        for v in &e.values {
            let _ = writeln!(o, "    {} = {},", v.name, if v.value == i64::MIN { "i64::MIN".to_string() } else { v.value.to_string() });
        }
        let first = e.values.first().map_or("", |v| v.name.as_str());
        let _ = writeln!(o, "}}\n\nimpl Default for {0} {{\n    fn default() -> Self {{\n        {0}::{first}\n    }}\n}}\n", e.name);
        let _ = writeln!(o, "impl SqlEnum for {} {{\n    fn to_int(self) -> i64 {{\n        self as i64\n    }}\n    fn from_int(v: i64) -> Self {{\n        match v {{", e.name);
        for v in &e.values {
            let _ = writeln!(o, "            {} => {}::{},", if v.value == i64::MIN { "i64::MIN".to_string() } else { v.value.to_string() }, e.name, v.name);
        }
        let _ = writeln!(o, "            _ => {}::default(),\n        }}\n    }}\n    fn name_of(self) -> &'static str {{\n        match self {{", e.name);
        for v in &e.values {
            let _ = writeln!(o, "            {}::{} => {},", e.name, v.name, lit(&v.name));
        }
        let _ = writeln!(o, "        }}\n    }}\n    fn from_name(s: &str) -> Option<Self> {{\n        match s {{");
        for v in &e.values {
            let _ = writeln!(o, "            {} => Some({}::{}),", lit(&v.name), e.name, v.name);
        }
        let _ = writeln!(o, "            _ => None,\n        }}\n    }}\n}}");
        let _ = writeln!(o, "\nimpl ToBind for {} {{\n    fn to_bind(&self, as_text: bool) -> Bind {{\n        dil_map::enum_bind(*self, as_text)\n    }}\n    fn to_bind_text_enum(&self) -> Bind {{\n        dil_map::enum_bind(*self, true)\n    }}\n    fn is_default(&self) -> bool {{\n        *self == Self::default()\n    }}\n}}\n\nimpl FromCell for {0} {{\n    fn from_cell(c: &Cell) -> Self {{\n        dil_map::read_enum(c)\n    }}\n    fn from_null() -> Self {{\n        Self::default()\n    }}\n}}", e.name);
    }

    fn database(&self, o: &mut String, db: &QryDatabase) {
        let _ = writeln!(o, "\n/// The Database {:?}: what its Migration blocks and `table` descriptions came to.\npub mod {} {{\n    use super::*;", db.id, db.id);
        for m in db.migrations.iter().filter(|m| !m.ensures.is_empty()) {
            let _ = writeln!(o, "    static K_ENSURE{}: &[EnsureColumnDesc] = &[", m.version);
            for e in &m.ensures {
                let _ = writeln!(o, "        EnsureColumnDesc {{ table: {}, column: {}, decl: {} }},", lit(&e.table), lit(&e.column), lit(&e.decl));
            }
            let _ = writeln!(o, "    ];");
        }
        let _ = writeln!(o, "    static K_MIGRATIONS: &[MigrationDesc] = &[");
        for m in &db.migrations {
            let ensures = if m.ensures.is_empty() { "&[]".to_string() } else { format!("K_ENSURE{}", m.version) };
            let _ = writeln!(o, "        MigrationDesc {{ version: {}, sql: {}, ensures: {ensures} }},", m.version, lit(&m.sql));
        }
        let _ = writeln!(o, "    ];");
        if db.has_baseline {
            let _ = writeln!(o, "    static K_BASELINE: MigrationDesc = MigrationDesc {{ version: {}, sql: {}, ensures: &[] }};", db.baseline.version, lit(&db.baseline.sql));
        }
        for (t, tb) in db.tables.iter().enumerate() {
            let cols: Vec<String> = tb.columns.iter().map(|c| format!("ColumnDesc {{ name: {}, ty: {} }}", lit(&c.name), col_enum(c.ty))).collect();
            let _ = writeln!(o, "    static K_TABLE{t}: &[ColumnDesc] = &[{}];", cols.join(", "));
        }
        let tables: Vec<String> = db.tables.iter().enumerate().map(|(t, tb)| format!("TableDesc {{ name: {}, columns: K_TABLE{t} }}", lit(&tb.name))).collect();
        let funcs: Vec<String> = db.functions.iter().map(|f| format!("FunctionDesc {{ name: {}, nargs: {} }}", lit(&f.name), f.nargs)).collect();
        let colls: Vec<String> = db.collations.iter().map(|c| lit(&c.name)).collect();
        let opt = |o: &QOpt<String>| if o.set { format!("Some({})", lit(&o.v)) } else { "None".into() };
        let _ = writeln!(o, "    static K_DESC: DatabaseDesc = DatabaseDesc {{\n        id: {},\n        migrations: K_MIGRATIONS,\n        versions_table: {},\n        versions_column: {},\n        tables: &[{}],\n        functions: &[{}],\n        collations: &[{}],\n        baseline: {},\n    }};", lit(&db.id), opt(&db.versions_table), opt(&db.versions_column), tables.join(", "), funcs.join(", "), colls.join(", "), if db.has_baseline { "Some(&K_BASELINE)" } else { "None" });
        let _ = writeln!(o, "\n    pub fn desc() -> &'static DatabaseDesc {{\n        &K_DESC\n    }}\n\n    pub fn migrate(db: &mut Database) -> Outcome {{\n        dil_q::migrate(db, &K_DESC)\n    }}\n\n    pub fn check_schema(db: &mut Database) -> dil_q::CheckResult {{\n        dil_q::check_schema(db, &K_DESC)\n    }}");
        if db.connection.set && db.connection.v == "per_thread" {
            let _ = writeln!(o, "\n    /// `connection: per_thread`: the layer's connections, one for each thread that runs a query.\n    pub fn home() -> &'static dil_q::Home {{\n        static H: std::sync::OnceLock<dil_q::Home> = std::sync::OnceLock::new();\n        H.get_or_init(dil_q::Home::new)\n    }}\n\n    pub fn open(path: &str, options: rdil_sql::Options) -> Outcome {{\n        home().open(path, options)\n    }}\n\n    pub fn close() {{\n        home().close()\n    }}\n\n    /// On this thread's connection.\n    pub fn migrate_here() -> Outcome {{\n        match home().with_connection(|c| migrate(c)) {{\n            Ok(o) => o,\n            Err(why) => {{\n                let mut o = Outcome::default();\n                dil_q::fail_outcome(&mut o, Failure::NotOpen, why);\n                o\n            }}\n        }}\n    }}\n\n    /// This thread's connection, opened on first use (DIL's connection()): Err when the
    /// Database is not open.
    pub fn with_connection<R>(f: impl FnOnce(&mut Database) -> R) -> Result<R, String> {{\n        home().with_connection(f)\n    }}\n\n    pub fn check_schema_here() -> dil_q::CheckResult {{\n        match home().with_connection(|c| check_schema(c)) {{\n            Ok(r) => r,\n            Err(why) => {{\n                let mut r = dil_q::CheckResult::default();\n                dil_q::fail_outcome(&mut r, Failure::NotOpen, why);\n                r\n            }}\n        }}\n    }}");
        } else {
            let _ = writeln!(o, "\n    static HANDED: std::sync::Mutex<Option<dil_q::Target>> = std::sync::Mutex::new(None);\n\n    /// The app's own connection, for a .dil's `Query`: use(db) once after opening it, unuse()\n    /// before closing it (a Query run while none is handed fails NotOpen). The Query runs on\n    /// the worker, which opens its own connection to the same file.\n    pub fn use_db(db: &Database) {{\n        *HANDED.lock().unwrap_or_else(|p| p.into_inner()) = Some(dil_q::Target::of(db));\n    }}\n\n    pub fn unuse() {{\n        *HANDED.lock().unwrap_or_else(|p| p.into_inner()) = None;\n    }}\n\n    pub fn handed() -> Option<dil_q::Target> {{\n        HANDED.lock().unwrap_or_else(|p| p.into_inner()).clone()\n    }}");
        }
        let _ = writeln!(o, "}} // mod {}", db.id);
    }

    fn row_type(&self, q: &QryQuery) -> String {
        if q.mapping.generated { format!("{}Row", q.name) } else { native_path(&q.mapping.entity) }
    }

    fn query(&self, o: &mut String, q: &'a QryQuery, group: &str) {
        let sc = self.scope_of(q);
        let label = if group.is_empty() { q.name.clone() } else { format!("{group}.{}", q.name) };
        let name = &q.name;
        let _ = writeln!(o, "\n//{}\n// {label}  ({}:{})\n//{}", "-".repeat(75), self.opt.source_name, q.loc.line, "-".repeat(75));
        // the descriptor
        let fields: Vec<String> = q.props.iter().map(|p| format!("FieldDesc {{ name: {}, ty: {}, required: {}, omit: {}, enum_name: {} }}", lit(&p.name), field_enum(p.ty.kind), required(p), p.omit, lit(if p.ty.kind == QType::Enum { &p.ty.en } else { "" }))).collect();
        let home = if self.per_thread(q) { format!("Some({}::home)", self.db_path(q, group)) } else { "None".into() };
        let _ = writeln!(o, "static K{name}_DESC: QueryDesc = QueryDesc {{\n    id: {},\n    name: {},\n    group: {},\n    database: {},\n    file: {},\n    line: {},\n    fields: &[{}],\n    checked: {},\n    run: {name}::run_text,\n    home: {home},\n}};", lit(&q.final_id), lit(name), lit(&q.group), lit(&self.db_of(q).map_or(String::new(), |d| d.id.clone())), lit(&self.opt.source_name), q.loc.line, fields.join(", "), q.checked.ran);
        self.by_name_tables(o, q);
        // the row type
        if q.mapping.rows && q.mapping.generated {
            let _ = writeln!(o, "\n/// Written by rdilc from the columns the statement returns.\n#[derive(Clone, Debug, Default, PartialEq)]\npub struct {name}Row {{");
            for g in &q.mapping.members {
                let t = col_rust(g.ty);
                let _ = writeln!(o, "    pub {}: {},", g.name, if g.optional { format!("Option<{t}>") } else { t.to_string() });
            }
            let _ = writeln!(o, "}}");
        }
        // the result
        let row = self.row_type(q);
        let boxed_row = if boxed(q) { format!("Box<{row}>") } else { row.clone() };
        let payload_field = match payload(q) {
            Payload::Scalar => Some(format!("    /// the first column of the first row; None for NULL or no row\n    pub scalar: Option<{}>,", scalar_type(QReturns::from_i32(q.returns.v)))),
            Payload::List => Some(format!("    pub rows: Vec<{boxed_row}>,")),
            Payload::One => Some(format!("    /// None when the statement returned none\n    pub row: Option<{boxed_row}>,")),
            Payload::Exists => Some("    /// the statement returned a row\n    pub exists: bool,".into()),
            Payload::Values => Some(format!("    /// the first column of each row\n    pub values: Vec<{}>,", value_rust(q))),
            Payload::Pairs => Some(format!("    /// column 1 -> column 2; a key twice keeps the last row's\n    pub values: std::collections::BTreeMap<{}, {}>,", col_rust(q.values_key), value_rust(q))),
            Payload::None => None,
        };
        let _ = writeln!(o, "\n/// What {label} comes back with: the facts (it derefs to the Outcome) and its payload.\n#[derive(Debug, Default)]\npub struct {name}Result {{\n    pub outcome: Outcome,");
        if let Some(f) = &payload_field {
            let _ = writeln!(o, "{f}");
        }
        let _ = writeln!(o, "}}\n\nimpl std::ops::Deref for {name}Result {{\n    type Target = Outcome;\n    fn deref(&self) -> &Outcome {{\n        &self.outcome\n    }}\n}}\n\nimpl std::ops::DerefMut for {name}Result {{\n    fn deref_mut(&mut self) -> &mut Outcome {{\n        &mut self.outcome\n    }}\n}}");
        // the struct
        let _ = writeln!(o, "\n/// {label}, as {} declares it.\n#[derive(Clone, Debug)]\npub struct {name} {{", self.opt.source_name);
        for p in &q.props {
            let _ = writeln!(o, "    {}_: Option<{}>,", p.name, value_type(&p.ty));
        }
        let _ = writeln!(o, "}}\n\nimpl Default for {name} {{\n    fn default() -> Self {{\n        Self::new()\n    }}\n}}\n\nimpl {name} {{\n    pub fn new() -> {name} {{\n        {name} {{");
        for p in &q.props {
            let _ = writeln!(o, "            {}_: {},", p.name, if p.has_default { format!("Some({})", literal_rust(&p.ty, &p.def)) } else { "None".into() });
        }
        let _ = writeln!(o, "        }}\n    }}\n\n    pub fn id() -> &'static str {{\n        {}\n    }}\n\n    pub fn desc() -> &'static QueryDesc {{\n        &K{name}_DESC\n    }}", lit(&q.final_id));
        for p in &q.props {
            let t = value_type(&p.ty);
            let arg = match p.ty.kind {
                QType::String => "v: impl Into<String>".to_string(),
                _ => format!("v: {t}"),
            };
            let conv = if p.ty.kind == QType::String { "v.into()" } else { "v" };
            let _ = writeln!(o, "\n    pub fn set_{0}(&mut self, {arg}) -> &mut {name} {{\n        self.{0}_ = Some({conv});\n        self\n    }}", p.name);
            if p.omit {
                let _ = writeln!(o, "\n    pub fn unset_{0}(&mut self) -> &mut {name} {{\n        self.{0}_ = None;\n        self\n    }}", p.name);
            }
        }
        self.run_forms(o, q, group);
        let core = if has_model(q) { "run_raw" } else { "run" };
        let ip = inst_param(q);
        let _ = writeln!(o, "\n    /// Runs on `db`, on the calling thread. Every way it can fail is in the Outcome.\n    pub fn {core}(&self, db: &mut Database{}) -> {name}Result {{\n        let mut r = {name}Result::default();\n        let clk = Clock::new();", if ip.is_empty() { String::new() } else { format!(", {ip}") });
        self.run_body(o, q, &sc);
        let _ = writeln!(o, "    }}");
        if has_model(q) {
            self.land(o, q);
        }
        self.run_text(o, q, group);
        let _ = writeln!(o, "}}");
    }

    fn run_forms(&self, o: &mut String, q: &QryQuery, group: &str) {
        let name = &q.name;
        let inst = has_instance(q);
        let iname = inst_name(q);
        let ip = inst_param(q);
        let core = if has_model(q) { "run_raw" } else { "run" };
        if has_model(q) {
            let _ = writeln!(o, "\n    /// Runs and lands the rows in the model (on the frame thread: `cx`).\n    pub fn run(&self, cx: &mut rdil_ui::Cx, db: &mut Database{}) -> {name}Result {{\n        let mut r = self.run_raw(db{});\n        Self::land(cx, &mut r);\n        r\n    }}", if ip.is_empty() { String::new() } else { format!(", {ip}") }, if inst { format!(", {iname}") } else { String::new() });
        }
        if self.per_thread(q) {
            let home = format!("{}::home()", self.db_path(q, group));
            let mut params: Vec<String> = Vec::new();
            if has_model(q) {
                params.push("cx: &mut rdil_ui::Cx".into());
            }
            if !ip.is_empty() {
                params.push(ip.clone());
            }
            let call_inst = if inst { format!(", {iname}") } else { String::new() };
            let _ = writeln!(o, "\n    /// On this thread's connection (`connection: per_thread`): the Database's open() has to\n    /// have been called.\n    pub fn run_here(&self{}) -> {name}Result {{\n        match {home}.with_connection(|c| self.{core}(c{call_inst})) {{\n            Ok(mut r) => {{\n                {}\n                r\n            }}\n            Err(why) => {{\n                let mut r = {name}Result::default();\n                dil_q::fail_outcome(&mut r, Failure::NotOpen, why);\n                r\n            }}\n        }}\n    }}", params.iter().map(|p| format!(", {p}")).collect::<String>(), if has_model(q) { "Self::land(cx, &mut r);" } else { "" });
            let _ = writeln!(o, "\n    pub fn run_async_here(&self, cx: &mut rdil_ui::Cx{}, done: impl FnOnce(&mut rdil_ui::Cx, &mut {name}Result) + 'static) -> dil_q::Handle {{\n        self.run_async_on(cx, dil_q::Target::of_home({home}){}, done)\n    }}", if inst { format!(", {iname}: {}", inst_value_type(q)) } else { String::new() }, if inst { format!(", {iname}") } else { String::new() });
        }
        let byval = if inst { format!(", {iname}: {}", inst_value_type(q)) } else { String::new() };
        let pass = if inst { format!(", {iname}") } else { String::new() };
        let _ = writeln!(o, "\n    /// Runs on a worker and hands the answer to `done` on the frame thread. The worker has a\n    /// connection of its own to the file `db` is open on; an in-memory database cannot be run\n    /// this way.{}\n    pub fn run_async(&self, cx: &mut rdil_ui::Cx, db: &Database{byval}, done: impl FnOnce(&mut rdil_ui::Cx, &mut {name}Result) + 'static) -> dil_q::Handle {{\n        self.run_async_on(cx, dil_q::Target::of(db){pass}, done)\n    }}", if inst { " The rows are moved in: the new key is in the Result's last_rowid." } else { "" });
        let (work_inst, call) = if inst { (format!("let mut {iname} = {iname}; "), format!(", &mut {iname}")) } else { (String::new(), String::new()) };
        let call = if inst && !writes(q) { call.replace("&mut ", "&") } else { call };
        let _ = writeln!(o, "\n    /// The work of both; not for callers.\n    pub fn run_async_on(&self, cx: &mut rdil_ui::Cx, target: dil_q::Target{byval}, done: impl FnOnce(&mut rdil_ui::Cx, &mut {name}Result) + 'static) -> dil_q::Handle {{\n        let res: std::sync::Arc<std::sync::Mutex<{name}Result>> = Default::default();\n        let (r1, r2, r3) = (res.clone(), res.clone(), res);\n        let q = self.clone();\n        let job = dil_q::Job {{\n            work: Box::new(move |c: &mut Database| {{ {work_inst}*r1.lock().unwrap_or_else(|p| p.into_inner()) = q.{core}(c{call}); }}),\n            fail: Box::new(move |f, m| dil_q::fail_outcome(&mut r2.lock().unwrap_or_else(|p| p.into_inner()), f, m)),\n            deliver: Box::new(move |cx: &mut rdil_ui::Cx| {{\n                let mut r = std::mem::take(&mut *r3.lock().unwrap_or_else(|p| p.into_inner()));\n                {}\n                done(cx, &mut r);\n            }}),\n        }};\n        dil_q::submit(cx, &target, job)\n    }}", if has_model(q) { "Self::land(cx, &mut r);" } else { "" });
    }

    fn run_body(&self, o: &mut String, q: &QryQuery, sc: &QScope) {
        let label = &q.final_id;
        let name = &q.name;
        if has_instance(q) && !q.instance_many && q.instance_as.set && q.instance_as.v != q.instance.v {
            let _ = writeln!(o, "        let {} = &*{};", q.instance_as.v, q.instance.v);
        }
        for p in q.props.iter().filter(|p| required(p)) {
            let _ = writeln!(o, "        if self.{}_.is_none() {{\n            dil_q::set_failure(&mut r, &clk, Failure::MissingField, {});\n            return r;\n        }}", p.name, lit(&format!("{label}: {} was never set", p.name)));
        }
        if !has_instance(q) {
            for rq in &q.requires {
                if let Some(c) = &rq.cond {
                    let _ = writeln!(o, "        if !{} {{\n            dil_q::set_failure(&mut r, &clk, Failure::Require, {});\n            return r;\n        }}", self.cond(c, sc), lit(&rq.message));
                }
            }
        }
        if q.plan.column_mode {
            return self.column_body(o, q, sc);
        }
        let cache = cache_args(q);
        if has_instance(q) && q.instance_many {
            let row = q.row_name();
            self.null_rows_check(o, q);
            if !q.requires.is_empty() {
                let _ = writeln!(o, "        for (i, dil_row) in dil_rows.iter().enumerate() {{\n            let {row} = &*{};", if boxed(q) { "*dil_row" } else { "dil_row" });
                for rq in &q.requires {
                    if let Some(c) = &rq.cond {
                        let _ = writeln!(o, "            if !{} {{\n                dil_q::set_failure(&mut r, &clk, Failure::Require, format!(\"{{}} (row {{i}})\", {}));\n                return r;\n            }}", self.cond(c, sc), lit(&rq.message));
                    }
                }
                let _ = writeln!(o, "        }}");
            }
            let _ = writeln!(o, "        let mut batch = dil_q::Batch::new(db, &mut r, &clk);\n        for dil_row in dil_rows.iter() {{\n            if !batch.ok() {{\n                break;\n            }}\n            let {row} = &*{};\n            let mut a = Assembly::new();", if boxed(q) { "*dil_row" } else { "dil_row" });
            self.pieces(o, q, sc, "            ");
            let _ = writeln!(o, "            if !batch.step(db, &mut r, &a, {cache}) {{\n                break;\n            }}\n        }}\n        batch.finish(db, &mut r);\n        r");
            return;
        }
        if has_instance(q) {
            for rq in &q.requires {
                if let Some(c) = &rq.cond {
                    let _ = writeln!(o, "        if !{} {{\n            dil_q::set_failure(&mut r, &clk, Failure::Require, {});\n            return r;\n        }}", self.cond(c, sc), lit(&rq.message));
                }
            }
        }
        let _ = writeln!(o, "\n        let mut a = Assembly::new();");
        self.pieces(o, q, sc, "        ");
        if !q.update_first.is_empty() {
            let _ = writeln!(o, "        a.set_update_first({}.to_string(), {});", lit(&q.update_first), q.update_first_binds);
        }
        let p = payload(q);
        if q.mapping.rows || p == Payload::Exists {
            self.rows_body(o, q, &cache);
        } else if p == Payload::Values || p == Payload::Pairs {
            self.values_body(o, q, &cache);
        } else if p == Payload::Scalar {
            let k = QReturns::from_i32(q.returns.v);
            let take = match k {
                QReturns::ScalarInt => "sc.i",
                QReturns::ScalarReal => "sc.r",
                QReturns::ScalarString => "std::mem::take(&mut sc.s)",
                QReturns::ScalarBool => "sc.i != 0",
                _ => "()",
            };
            let _ = writeln!(o, "\n        let mut sc = Scalar::default();\n        dil_q::execute(db, &a, &mut r.outcome, &clk, {}, Some(&mut sc), {cache});\n        if r.success && sc.has {{\n            r.scalar = Some({take});\n        }}", scalar_kind(k));
        } else {
            let _ = writeln!(o, "\n        dil_q::execute(db, &a, &mut r.outcome, &clk, ScalarKind::None, None, {cache});");
        }
        let _ = writeln!(o, "        r");
        let _ = name;
    }

    fn null_rows_check(&self, _o: &mut String, _q: &QryQuery) {
        // a Box is never null: DIL's check of a null unique_ptr has nothing to find here
    }

    fn rows_body(&self, o: &mut String, q: &QryQuery, cache: &str) {
        let m = &q.mapping;
        let p = payload(q);
        if !q.update_first.is_empty() {
            let _ = writeln!(o, "\n        dil_q::execute(db, &a, &mut r.outcome, &clk, ScalarKind::None, None, {cache});");
            if p == Payload::Exists {
                let _ = writeln!(o, "        r.exists = false;");
            }
            return;
        }
        let _ = writeln!(o, "\n        let mut run = Run::new(db, &a, &mut r.outcome, &clk, {cache});\n        if !run.ok() {{\n            return r;\n        }}");
        if p == Payload::Exists {
            let _ = writeln!(o, "        r.exists = run.step();\n        run.finish(db, &mut r.outcome);");
            return;
        }
        let mut body = String::new();
        if m.fixed {
            let _ = writeln!(o, "        if !run.expect_columns(db, &mut r.outcome, {}) {{\n            return r;\n        }}", q.checked.columns.len());
            for i in set_order(m) {
                let rule = &m.rules[m.hit_rules[i] as usize];
                let _ = writeln!(body, "            // column {}, {}", m.hit_at[i] + 1, Self::rule_comment(rule));
                let _ = writeln!(body, "            {}", self.rule_stmt(q, rule, &format!("Cell::new(st, {})", m.hit_at[i]), false));
            }
        } else {
            let rules = self.by_name_rules(q);
            if rules.is_empty() {
                let _ = writeln!(o, "        let plan = run.plan(&[]);");
            } else {
                let _ = writeln!(o, "        let plan = run.plan(K{}_RULES);", q.name);
            }
            let _ = writeln!(body, "            for p in &plan {{\n                {}_assign(e, p.slot, &Cell::new(st, p.column as i32));\n            }}", q.name);
        }
        let row = self.row_type(q);
        let make = if boxed(q) { format!("            let mut ep: Box<{row}> = Box::default();\n            let e = &mut *ep;\n") } else { format!("            let mut ev = {row}::default();\n            let e = &mut ev;\n") };
        let made = if boxed(q) { "ep" } else { "ev" };
        if p == Payload::List {
            let _ = writeln!(o, "        while run.step() {{\n            let st = run.statement();\n{make}{body}            r.rows.push({made});\n        }}");
        } else {
            let _ = writeln!(o, "        if run.step() {{\n            let st = run.statement();\n{make}{body}            r.row = Some({made});\n        }}");
        }
        let _ = writeln!(o, "        run.finish(db, &mut r.outcome);");
        if p == Payload::List {
            let _ = writeln!(o, "        if !r.success {{\n            r.rows.clear();\n        }}\n        r.row_count = r.rows.len() as i64;");
        } else {
            let _ = writeln!(o, "        if !r.success {{\n            r.row = None;\n        }}\n        r.row_count = r.row.is_some() as i64;");
        }
    }

    fn values_body(&self, o: &mut String, q: &QryQuery, cache: &str) {
        let pairs = payload(q) == Payload::Pairs;
        if !q.update_first.is_empty() {
            let _ = writeln!(o, "\n        dil_q::execute(db, &a, &mut r.outcome, &clk, ScalarKind::None, None, {cache});");
            return;
        }
        let _ = writeln!(o, "\n        let mut run = Run::new(db, &a, &mut r.outcome, &clk, {cache});\n        if !run.ok() {{\n            return r;\n        }}");
        if q.checked.ran && q.checked.has_columns {
            let _ = writeln!(o, "        if !run.expect_columns(db, &mut r.outcome, {}) {{\n            return r;\n        }}", q.checked.columns.len());
        } else {
            let _ = writeln!(o, "        if !run.expect_at_least(db, &mut r.outcome, {}) {{\n            return r;\n        }}", if pairs { 2 } else { 1 });
        }
        let _ = writeln!(o, "        let mut n = 0i64;\n        while run.step() {{\n            let st = run.statement();\n            n += 1;");
        if pairs {
            let _ = writeln!(o, "            r.values.insert(<{} as FromCell>::read(&Cell::new(st, 0)), <{} as FromCell>::read(&Cell::new(st, 1)));", col_rust(q.values_key), value_rust(q));
        } else {
            let _ = writeln!(o, "            r.values.push(<{} as FromCell>::read(&Cell::new(st, 0)));", value_rust(q));
        }
        let _ = writeln!(o, "        }}\n        run.finish(db, &mut r.outcome);\n        if !r.success {{\n            r.values.clear();\n        }}\n        r.row_count = if r.success {{ n }} else {{ 0 }};");
    }

    fn rule_comment(r: &MapRule) -> String {
        let mut s = format!("{}{} -> {}", if r.natural { "map natural: " } else { "map " }, r.column, r.member);
        if r.has_on_null {
            s += " on null ...";
        }
        if !r.via.is_empty() {
            s += &format!(" via {}", r.via);
        }
        s
    }

    /// The statement that puts the column `cell` into the member of `e`.
    fn rule_stmt(&self, q: &QryQuery, r: &MapRule, cell: &str, guess: bool) -> String {
        let maybe = r.natural && !q.mapping.generated;
        let _ = guess;
        let on_null = r.has_on_null.then(|| null_lit(r.on_null.kind, &r.on_null_enum, &r.on_null));
        if !r.via.is_empty() {
            let codec = native_path(&r.via);
            let read = match &on_null {
                Some(l) => format!("dil_map::read_as_or(&{cell}, {l})"),
                None => format!("dil_map::read_as(&{cell})"),
            };
            return format!("e.{} = {codec}::from_db({read});", r.member);
        }
        if maybe {
            return format!("e.put({}, &{cell});", lit(&r.member));
        }
        match &on_null {
            Some(l) => format!("dil_map::read_or(&mut e.{}, &{cell}, {l});", r.member),
            None => format!("e.{} = FromCell::read(&{cell});", r.member),
        }
    }

    fn by_name_rules<'q>(&self, q: &'q QryQuery) -> Vec<&'q MapRule> {
        let m = &q.mapping;
        m.rules.iter().enumerate().filter(|(i, _)| !m.generated || m.hit_rules.contains(&(*i as i32))).map(|(_, r)| r).collect()
    }

    fn by_name_tables(&self, o: &mut String, q: &QryQuery) {
        let m = &q.mapping;
        if !m.rows || m.fixed {
            return;
        }
        let rules = self.by_name_rules(q);
        let row = self.row_type(q);
        let _ = writeln!(o, "\n/// Mapped by name: the columns are not all known when this is built.\nfn {}_assign(e: &mut {row}, slot: i16, c: &Cell) {{\n    match slot {{", q.name);
        for r in &rules {
            let idx = m.rules.iter().position(|x| std::ptr::eq(x, *r)).unwrap_or(0);
            let hit = m.hit_rules.contains(&(idx as i32));
            let _ = writeln!(o, "        {} => {{\n            // {}\n            {}\n        }}", r.slot, Self::rule_comment(r), self.rule_stmt(q, r, "*c", !hit).replace("&*c", "c"));
        }
        let _ = writeln!(o, "        _ => {{}}\n    }}\n}}");
        if !rules.is_empty() {
            let list: Vec<String> = rules.iter().map(|r| format!("NameRule {{ column: {}, slot: {}, member: {}, order: {}, natural: {} }}", lit(&r.column), r.slot, r.member_id, r.order, r.natural)).collect();
            let _ = writeln!(o, "static K{}_RULES: &[NameRule] = &[{}];", q.name, list.join(", "));
        }
    }

    // ---- a column statement ----

    fn column_lines(&self, o: &mut String, q: &QryQuery, row: &str, pad: &str) {
        let inst = has_instance(q);
        let _ = writeln!(o, "{pad}let mut cols = Columns::new();");
        for (i, g) in q.plan.cols.iter().enumerate() {
            let spec = format!("K_SPEC[{i}]");
            let _ = writeln!(o, "{pad}// {}{} <- {}{}{}{}{}", g.column, if g.key { " (names the row)" } else { "" }, if inst { format!("{}.", q.instance.v) } else { String::new() }, g.member, if g.natural { "  (map natural)" } else { "" }, if g.has_on_null { "  on null ..." } else { "" }, if g.via.is_empty() { String::new() } else { format!("  via {}", g.via) });
            let null_lit = g.has_on_null.then(|| null_lit(g.on_null.kind, &g.on_null_enum, &g.on_null));
            if inst {
                if g.natural {
                    let _ = writeln!(o, "{pad}if let Some(b) = Entity::get(&*{row}, {}, {spec}.text_enum) {{\n{pad}    let d = Entity::get_is_default(&*{row}, {});\n{pad}    cols.put_bind(&{spec}, b, d, false);\n{pad}}}", lit(&g.member), lit(&g.member));
                    continue;
                }
                let value = if g.via.is_empty() { format!("{row}.{}", g.member) } else { format!("{}::to_db(&{row}.{})", native_path(&g.via), g.member) };
                let nul = match &null_lit {
                    Some(l) if g.via.is_empty() => format!("Some(&|v: &_| NullLit::matches(v, {l}))"),
                    _ => "None".into(),
                };
                let _ = writeln!(o, "{pad}cols.put(&{spec}, &{value}, {nul});");
            } else {
                let p = q.props.iter().find(|p| p.name == g.member);
                let value = if p.is_some_and(|p| !p.omit) { format!("{Q}::val(&self.{}_)", g.member) } else { format!("self.{}_.clone()", g.member) };
                let nul = match &null_lit {
                    Some(l) => format!("Some(&|v: &_| NullLit::matches(v, {l}))"),
                    None => "None".into(),
                };
                let _ = writeln!(o, "{pad}cols.put(&{spec}, &{value}, {nul});");
            }
        }
    }

    fn column_body(&self, o: &mut String, q: &QryQuery, sc: &QScope) {
        let kind = QKind::from_i32(q.kind.v);
        let inst = has_instance(q);
        let many = inst && q.instance_many;
        let cache = cache_args(q);
        let row = if many { q.row_name().to_string() } else { q.instance.v.clone() };
        let specs: Vec<String> = q.plan.cols.iter().map(|g| format!("ColSpec {{ name: {}, key: {}, omit: {}, text_enum: {}, writeback: {}, pk: {} }}", lit(&g.column), g.key, g.omit, g.text_enum, g.writeback, g.table_key)).collect();
        let _ = writeln!(o, "\n        static K_SPEC: &[ColSpec] = &[{}];", specs.join(", "));
        let gk = match kind {
            QKind::Insert => "GenKind::Insert",
            QKind::Upsert => "GenKind::Upsert",
            QKind::Update => "GenKind::Update",
            _ => "GenKind::Delete",
        };
        let conflict: Vec<String> = if kind == QKind::Upsert { q.plan.conflict.iter().map(|c| lit(c)).collect() } else { Vec::new() };
        let sql322 = super::qry_sqlite_is_android();
        let build = format!("cols.build(&mut a, {gk}, {}, &[{}], {sql322})", lit(&q.plan.table), conflict.join(", "));
        let nothing = lit(&format!("{}: nothing to write: no column pairs with a {} that this {} could use", q.final_id, if inst { "member of the instance" } else { "property" }, super::parser::qkind_name(kind)));
        let back = q.plan.cols.iter().rev().find(|g| g.writeback);
        let put_back = |target: &str, value: &str| -> String {
            match back {
                Some(b) if b.natural => format!("Entity::put_int(&mut *{target}, {}, {value});", lit(&b.member)),
                Some(b) => format!("SetInt::set_int(&mut {target}.{}, {value});", b.member),
                None => String::new(),
            }
        };
        if !many {
            if inst {
                for rq in &q.requires {
                    if let Some(c) = &rq.cond {
                        let _ = writeln!(o, "        if !{} {{\n            dil_q::set_failure(&mut r, &clk, Failure::Require, {});\n            return r;\n        }}", self.cond(c, sc), lit(&rq.message));
                    }
                }
            }
            self.column_lines(o, q, &row, "        ");
            let _ = writeln!(o, "        let mut a = Assembly::new();\n        if !{build} {{\n            dil_q::set_failure(&mut r, &clk, Failure::Sql, {nothing});\n            return r;\n        }}");
            if q.returning.set && q.mapping.rows {
                let ret: Vec<String> = q.returning_cols.iter().map(|c| if c == "*" { "*".to_string() } else { rdil_sqlite_quote(c) }).collect();
                let _ = writeln!(o, "        a.text({});", lit(&format!(" RETURNING {}", ret.join(", "))));
                self.rows_body(o, q, &cache);
                if back.is_some() && inst {
                    let _ = writeln!(o, "        if r.success && cols.key_left_out() && r.last_rowid != 0 {{\n            {}\n        }}", put_back(&row, "r.last_rowid"));
                }
                let _ = writeln!(o, "        r");
                return;
            }
            let _ = writeln!(o, "        dil_q::execute(db, &a, &mut r.outcome, &clk, ScalarKind::None, None, {cache});");
            if back.is_some() && inst {
                let _ = writeln!(o, "        if r.success && cols.key_left_out() && r.last_rowid != 0 {{\n            {}\n        }}", put_back(&row, "r.last_rowid"));
            }
            let _ = writeln!(o, "        r");
            return;
        }
        let deref = if boxed(q) { "&mut *" } else { "&mut " };
        if !q.requires.is_empty() {
            let _ = writeln!(o, "        for (i, dil_row) in dil_rows.iter().enumerate() {{\n            let {row} = &*{};", if boxed(q) { "*dil_row" } else { "dil_row" });
            for rq in &q.requires {
                if let Some(c) = &rq.cond {
                    let _ = writeln!(o, "            if !{} {{\n                dil_q::set_failure(&mut r, &clk, Failure::Require, format!(\"{{}} (row {{i}})\", {}));\n                return r;\n            }}", self.cond(c, sc), lit(&rq.message));
                }
            }
            let _ = writeln!(o, "        }}");
        }
        let _ = writeln!(o, "        let mut batch = dil_q::Batch::new(db, &mut r.outcome, &clk);");
        if back.is_some() {
            let _ = writeln!(o, "        let mut back: Vec<(usize, i64)> = Vec::new();");
        }
        let _ = writeln!(o, "        for i in 0..dil_rows.len() {{\n            if !batch.ok() {{\n                break;\n            }}\n            let {row} = {};", if boxed(q) { "dil_rows[i].as_ref()" } else { "&dil_rows[i]" });
        self.column_lines(o, q, &row, "            ");
        let _ = writeln!(o, "            let mut a = Assembly::new();\n            if !{build} {{\n                batch.fail(&mut r.outcome, Failure::Sql, {nothing}.to_string());\n                break;\n            }}\n            if !batch.step(db, &mut r.outcome, &a, {cache}) {{\n                break;\n            }}");
        if back.is_some() {
            let _ = writeln!(o, "            if cols.key_left_out() && batch.step_rowid() != 0 {{\n                back.push((i, batch.step_rowid()));\n            }}");
        }
        let _ = writeln!(o, "        }}\n        batch.finish(db, &mut r.outcome);");
        if back.is_some() {
            let _ = writeln!(o, "        if r.success {{\n            for (i, v) in back {{\n                let dil_target = {deref}dil_rows[i];\n                {}\n            }}\n        }}", put_back("dil_target", "v").replace("&mut *dil_target", "dil_target"));
        }
        let _ = writeln!(o, "        r");
    }

    fn land(&self, o: &mut String, q: &QryQuery) {
        let model = q.into_model.v.trim().trim_end_matches("()").to_string();
        let model = native_path(&model);
        let _ = writeln!(o, "\n    /// {}:{} -- into model {:?}. On the frame thread: it is rows a view is built from.\n    pub fn land(cx: &mut rdil_ui::Cx, r: &mut {}Result) {{\n        if !r.success {{\n            return;\n        }}\n        r.row_count = r.rows.len() as i64;\n        let rows = std::mem::take(&mut r.rows);\n        let mut m_ = {model}(cx);", self.opt.source_name, q.into_model.loc.line, q.into_model.v, q.name);
        if q.model_key.set {
            let _ = writeln!(o, "        rdil_ui::merge::merge_model(&mut *m_, rows, |row_| row_.{}.clone());", q.model_key.v);
        } else {
            let _ = writeln!(o, "        {{\n            use rdil_ui::merge::ReqModel as _;\n            m_.assign(rows);\n        }}");
        }
        let _ = writeln!(o, "    }}");
    }

    fn run_text(&self, o: &mut String, q: &QryQuery, group: &str) {
        let label = &q.final_id;
        let name = &q.name;
        let _ = writeln!(o, "\n    /// The string-keyed way in (the registry's run()).\n    pub fn run_text(db: &mut Database, params: &dil_q::Fields) -> TextResult {{\n        let mut out = TextResult::default();\n        let clk = Clock::new();");
        if has_instance(q) {
            let _ = writeln!(o, "        let _ = (db, params);\n        dil_q::set_failure(&mut out, &clk, Failure::Instance, {});\n        out\n    }}", lit(&format!("{label} writes {}an object of {}, which a string-keyed run() cannot pass: call {name}::run(db, ...) itself", if q.instance_many { "a list of " } else { "" }, q.entity.v)));
            return;
        }
        let _ = writeln!(o, "        let mut q = {name}::new();\n        for (k, v) in params {{");
        for p in &q.props {
            let kind = match p.ty.kind {
                QType::Int => "an int".to_string(),
                QType::Real => "a real".into(),
                QType::Bool => "true or false".into(),
                QType::IntList => "a list of ints".into(),
                QType::RealList => "a list of reals".into(),
                QType::Enum => format!("a value of {}", p.ty.en),
                _ => String::new(),
            };
            let bad = format!("{{ dil_q::set_failure(&mut out, &clk, Failure::BadField, format!(\"{}: {} is \\\"{{v}}\\\", not {kind}\")); return out; }}", label.replace('"', "\\\""), p.name);
            let _ = writeln!(o, "            if k == {} {{", lit(&p.name));
            match p.ty.kind {
                QType::String => {
                    let _ = writeln!(o, "                q.set_{}(v.clone());", p.name);
                }
                QType::StringList => {
                    let _ = writeln!(o, "                q.set_{}(dil_q::parse_text_list(v));", p.name);
                }
                QType::Enum => {
                    let _ = writeln!(o, "                match {}::from_name(v) {{\n                    Some(x) => {{\n                        q.set_{}(x);\n                    }}\n                    None => {bad}\n                }}", p.ty.en, p.name);
                }
                _ => {
                    let parse = match p.ty.kind {
                        QType::Int => "dil_q::parse_int",
                        QType::Real => "dil_q::parse_real",
                        QType::Bool => "dil_q::parse_bool",
                        QType::IntList => "dil_q::parse_int_list",
                        _ => "dil_q::parse_real_list",
                    };
                    let _ = writeln!(o, "                match {parse}(v) {{\n                    Some(x) => {{\n                        q.set_{}(x);\n                    }}\n                    None => {bad}\n                }}", p.name);
                }
            }
            let _ = writeln!(o, "                continue;\n            }}");
        }
        let _ = writeln!(o, "            dil_q::set_failure(&mut out, &clk, Failure::UnknownField, format!(\"{} has no property called {{k}}\"));\n            return out;\n        }}", label.replace('"', "\\\""));
        if has_model(q) {
            let _ = writeln!(o, "        let r = q.run_raw(db);");
        } else {
            let _ = writeln!(o, "        let r = q.run(db);");
        }
        let _ = writeln!(o, "        out.outcome = r.outcome.clone();");
        if payload(q) == Payload::Exists {
            let _ = writeln!(o, "        out.exists = r.exists;");
        }
        if payload(q) == Payload::Scalar {
            let text = match QReturns::from_i32(q.returns.v) {
                QReturns::ScalarInt => "s.to_string()",
                QReturns::ScalarReal => "dil_q::real_text(*s)",
                QReturns::ScalarString => "s.clone()",
                QReturns::ScalarBool => "(if *s { \"true\" } else { \"false\" }).to_string()",
                _ => "String::new()",
            };
            let _ = writeln!(o, "        if let Some(s) = &r.scalar {{\n            out.has_text = true;\n            out.text = {text};\n        }}");
        }
        let _ = writeln!(o, "        out\n    }}");
        let _ = group;
    }
}

fn rdil_sqlite_quote(c: &str) -> String {
    format!("\"{}\"", c.replace('"', "\"\""))
}

/// The file as Rust.
pub fn qry_emit_rust(f: &QryFile, opt: &QryEmitOptions) -> String {
    NATIVE_ROOT.with(|r| *r.borrow_mut() = if opt.native_root.is_empty() { "crate".into() } else { opt.native_root.clone() });
    Emitter { f, opt }.run()
}

/// `result.<member>` of a Query, as the .dil reads it: Rust off the Result `r`.
pub fn qry_result_rust(rd: &QryResultRead, r: &str) -> String {
    match rd.kind {
        QryResultReadKind::Value => format!("{r}.scalar.clone().unwrap_or_default()"),
        QryResultReadKind::Found => format!("{r}.{}.is_some()", if rd.member.is_empty() { "scalar" } else { rd.member.as_str() }),
        QryResultReadKind::Exists => format!("{r}.exists"),
        QryResultReadKind::Member => {
            let row = if rd.boxed { format!("{r}.row.as_deref()") } else { format!("{r}.row.as_ref()") };
            if rd.optional { format!("{row}.and_then(|x| x.{}.clone()).unwrap_or_default()", rd.member) } else { format!("{row}.map(|x| x.{}.clone()).unwrap_or_default()", rd.member) }
        }
    }
}
