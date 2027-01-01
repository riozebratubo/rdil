//! What a .qry means, before a database is opened (dil_qry_sema.cpp).
//!
//! Enums and databases indexed and their names checked, groups' defaults and `use`
//! resolved in order (a group's defaults, then each `use`, then the block's own lines) with
//! cycles and depth caught, ids inferred and checked for collisions across every .qry the
//! app compiles, properties typed, `require` conditions and `{{ }}` holes type-checked,
//! every `{x}` bind pointed at a property, and each hole worked out for what it can write.
//!
//! dilc's pointers into the file (a block, a Database) are indices here: a block by its
//! place in `QryFile::queries`, a Database by [`QryDbRef`].

use super::ast::*;
use super::expr::{qry_condition_ok, qry_expr_text, qry_hole_alts, qry_reads_instance, qry_type_of, qtype_name};
use super::parser::{qkind_name, qreturns_is_rows, qreturns_text};
use super::qry_sqlite_is_android;
use crate::cxx_names::why_reserved;
use crate::emit::is_rust_keyword;
use crate::diag::{Diags, Loc};
use crate::infer_id::infer_id;
use crate::sema::did_you_mean::did_you_mean;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

const MAX_USE_DEPTH: i32 = 8;
const MAX_VARIANTS: usize = 64;

/// The inferred id of a block: its name, with a leading acronym lower-cased.
pub fn qry_infer_id(name: &str) -> String {
    infer_id(name)
}

/// Why `n` cannot be a name the generated C++ declares at namespace scope, or "" when it
/// can. `in_class`: it is also spelled inside every query's class (dilc review 2026-10-19).
fn cxx_name_problem(n: &str, in_class: bool) -> String {
    if let Some(why) = why_reserved(n) {
        return format!("it is {why}");
    }
    // (rdil: the Rust it writes declares the name too; DIL's words above stay as dilc's)
    if is_rust_keyword(n) {
        return "it is a Rust keyword".into();
    }
    if ["std", "dil", "DilQ_", "name_of", "from_name"].contains(&n) {
        return format!("the generated code uses `{n}` itself");
    }
    if in_class && ["Row", "Result", "Done", "id", "desc", "run", "run_raw", "run_async", "run_async_", "run_text", "land"].contains(&n) {
        return format!("every query's class declares a `{n}` of its own");
    }
    String::new()
}

/// SQL names compare without case.
fn lower_of(s: &str) -> String {
    s.to_ascii_lowercase()
}

fn type_word(t: &QTypeRef) -> String {
    if t.kind == QType::Enum { t.en.clone() } else { qtype_name(t.kind).to_string() }
}

/// What a query's expressions are checked against.
fn scope<'a>(q: &'a QryQuery, enums: &'a [QryEnum]) -> QScope<'a> {
    QScope { props: Some(&q.props), enums: Some(enums), has_table: q.table.set, table: &q.table.v, instance: if q.instance.set && q.kind.set { q.row_name() } else { "" } }
}

// ---- checks that need only a scope and somewhere to say things ----

/// A condition: the rule the expressions' own `and`/`or`/`? :` apply, in its wording.
fn expect_condition(e: &QExpr, sc: &QScope, d: &mut Diags, what: &str) {
    let t = qry_type_of(e, sc, Some(d));
    if t.k == QTyK::Unknown {
        return;
    }
    qry_condition_ok(e, &t, Some(d), what);
}

fn check_bind(p: &QPiece, sc: &QScope, d: &mut Diags) {
    // `{post.userId}`: a member of the row the query was given.
    if let Some(dot) = p.text.find('.') {
        let row = &p.text[..dot];
        if sc.instance.is_empty() {
            d.error(
                p.loc,
                format!(
                    "{{{}}} binds a member of a row, and this query takes none; rows come from `instance: {row}` on a generated statement (`kind:` with an `entity:`) -- a hand-written `query:` binds properties",
                    p.text
                ),
            );
        } else if row != sc.instance {
            d.error(p.loc, format!("{{{}}}: the row is called {} here", p.text, sc.instance));
        } else if !p.as_.is_empty() && p.as_ != "text" {
            // The emitter binds a member by its C++ type and honours only `:text` (dilc
            // review 2026-10-18).
            d.error(p.loc, format!("{{{}:{}}}: a row's member binds as its own type (`:text` alone forces text); drop the suffix", p.text, p.as_));
        }
        return;
    }
    let props = sc.props.unwrap_or(&[]);
    let Some(prop) = props.iter().rev().find(|x| x.name == p.text) else {
        let names: Vec<String> = props.iter().map(|x| x.name.clone()).collect();
        d.error(p.loc, format!("{{{}}} binds a property, and there is none called {}{}", p.text, p.text, did_you_mean(&p.text, &names)));
        return;
    };
    if p.as_.is_empty() {
        return;
    }
    let k = prop.ty.kind;
    if p.as_ == "int" && !matches!(k, QType::Int | QType::Bool | QType::Enum) {
        let tail = if k == QType::String { ", which binds as text" } else { ", which does not bind as an int" };
        d.error(p.loc, format!("{{{}:int}}: {} is {}{tail}", p.text, p.text, qry_a(qtype_name(k))));
    } else if p.as_ == "text" && !matches!(k, QType::String | QType::Enum | QType::Int | QType::Real) {
        d.error(p.loc, format!("{{{}:text}}: {} is {}, which does not bind as text", p.text, p.text, qry_a(qtype_name(k))));
    }
}

/// The places a hole writes text from: the branches of `? :`, the operands of `+`, and a
/// literal on its own -- never a condition.
fn check_writes(e: &QExpr, sc: &QScope, d: &mut Diags) {
    match e.kind {
        QExprKind::Str => {
            if !e.frag_error.is_empty() {
                d.error(e.frag_error_loc, e.frag_error.clone());
            } else {
                for p in e.frag.iter().filter(|p| p.kind == QPieceKind::Bind) {
                    check_bind(p, sc, d);
                }
            }
        }
        QExprKind::Ternary => {
            check_writes(e.b2.as_deref().expect("an arm"), sc, d);
            check_writes(e.c.as_deref().expect("an arm"), sc, d);
        }
        QExprKind::Binary if e.text == "+" => {
            check_writes(e.a.as_deref().expect("an operand"), sc, d);
            check_writes(e.b2.as_deref().expect("an operand"), sc, d);
        }
        _ => {}
    }
}

/// The properties a condition says are set when it is `yes` (true) or not.
fn set_when(c: &QExpr, sc: &QScope, yes: bool, out: &mut BTreeSet<String>) {
    let optional_prop = |x: &QExpr| {
        if x.kind != QExprKind::Name {
            return false;
        }
        sc.props.and_then(|ps| ps.iter().find(|p| p.name == x.text)).is_some_and(|p| p.omit)
    };
    if c.kind == QExprKind::Name && optional_prop(c) {
        if yes {
            out.insert(c.text.clone());
        }
        return;
    }
    if c.kind == QExprKind::Unary && c.text == "!" {
        if let Some(a) = &c.a {
            set_when(a, sc, !yes, out);
        }
        return;
    }
    if c.kind == QExprKind::Binary
        && (c.text == "!=" || c.text == "==")
        && let (Some(a), Some(b)) = (&c.a, &c.b2)
    {
        let other = if a.kind == QExprKind::Null {
            Some(b)
        } else if b.kind == QExprKind::Null {
            Some(a)
        } else {
            None
        };
        if let Some(o) = other
            && optional_prop(o)
            && yes == (c.text == "!=")
        {
            out.insert(o.text.clone());
        }
        return;
    }
    if c.kind == QExprKind::Binary
        && let (Some(a), Some(b)) = (&c.a, &c.b2)
        && ((c.text == "&&" && yes) || (c.text == "||" && !yes))
    {
        set_when(a, sc, yes, out);
        set_when(b, sc, yes, out);
    }
}

/// An optional property whose value a hole writes, where nothing says it is set (dilc
/// review 2026-10-19, user's decision). Allowed under a `? :` that asks.
fn check_unset(e: &QExpr, sc: &QScope, set: &BTreeSet<String>, d: &mut Diags) {
    match e.kind {
        QExprKind::Name => {
            for p in sc.props.unwrap_or(&[]) {
                if p.name == e.text && p.omit && !set.contains(&p.name) {
                    let en = if p.ty.kind == QType::Enum { sc.enums.and_then(|es| es.iter().rev().find(|x| x.name == p.ty.en)) } else { None };
                    let other = match en {
                        Some(en) if !en.values.is_empty() => format!("{}.{}", en.name, en.values[0].name),
                        _ if p.ty.kind == QType::String => "'...'".into(),
                        _ => "0".into(),
                    };
                    let unset = match p.ty.kind {
                        QType::Enum => "the enum's value numbered 0",
                        QType::String => "an empty text",
                        _ => "0",
                    };
                    d.error(
                        e.loc,
                        format!("`{}` may be unset (`: null`), and a {{{{ }}}} writes its value -- unset, that is {unset}. Say what an unset one writes: `{} != null ? {} : {other}`", p.name, p.name, p.name),
                    );
                }
            }
        }
        QExprKind::Ternary => {
            let (mut yes, mut no) = (set.clone(), set.clone());
            let c = e.a.as_deref().expect("a condition");
            set_when(c, sc, true, &mut yes);
            set_when(c, sc, false, &mut no);
            check_unset(e.b2.as_deref().expect("an arm"), sc, &yes, d);
            check_unset(e.c.as_deref().expect("an arm"), sc, &no, d);
        }
        QExprKind::Binary => {
            if matches!(e.text.as_str(), "&&" | "||" | "==" | "!=" | "<" | "<=" | ">" | ">=") {
                return; // a condition: its own `null` rules apply
            }
            check_unset(e.a.as_deref().expect("an operand"), sc, set, d);
            check_unset(e.b2.as_deref().expect("an operand"), sc, set, d);
        }
        QExprKind::Unary if e.text == "-" => check_unset(e.a.as_deref().expect("an operand"), sc, set, d),
        _ => {}
    }
}

/// A query's template: every bind pointed at a property, every hole typed and worked out
/// for what it can write, the variant cap. Also for a template written after the sema (a
/// generated statement's): qry_check_template().
fn check_template(q: &mut QryQuery, enums: &[QryEnum], d: &mut Diags) {
    let errors_before = d.items().len();
    let mut holes = 0;
    let mut variants: usize = 1;
    let mut per_hole: Vec<(Loc, usize)> = Vec::new();
    let mut why_free = String::new();
    let mut free_hole = false;
    {
        let sc = scope(q, enums);
        for p in &q.tmpl {
            if p.kind == QPieceKind::Bind {
                check_bind(p, &sc, d);
            } else if p.kind == QPieceKind::Hole {
                holes += 1;
                let x = p.expr.as_deref().expect("a hole's expression");
                if qry_reads_instance(x, &sc) {
                    d.error(p.loc, "a {{ }} cannot read a member of the instance: each row would write different text, and a batch runs one statement");
                    continue;
                }
                let t = qry_type_of(x, &sc, Some(d));
                if t.k == QTyK::Unknown {
                    continue;
                }
                if matches!(t.k, QTyK::Null | QTyK::IntList | QTyK::RealList | QTyK::StringList) {
                    d.error(p.loc, format!("a {{{{ }}}} writes text into the statement, and `{}` is not text", qry_expr_text(x)));
                    continue;
                }
                if t.k == QTyK::Bool {
                    d.error(p.loc, format!("a {{{{ }}}} writes text into the statement, and `{}` is a bool: write a `? :` that says which text", qry_expr_text(x)));
                    continue;
                }
                check_writes(x, &sc, d);
                check_unset(x, &sc, &BTreeSet::new(), d);
            }
        }
        if d.items().len() == errors_before {
            // What the holes can come to.
            for p in q.tmpl.iter().filter(|p| p.kind == QPieceKind::Hole) {
                let mut alts = Vec::new();
                let mut why = String::new();
                if !qry_hole_alts(p.expr.as_deref().expect("a hole's expression"), &sc, &mut alts, &mut why) {
                    if !free_hole {
                        why_free = format!("the {{{{ }}}} on line {}: {why}", p.loc.line);
                    }
                    free_hole = true;
                    continue;
                }
                per_hole.push((p.loc, alts.len()));
                variants = (variants * alts.len().max(1)).min(1 << 20);
            }
        }
    }
    q.checked.hole_count = holes;
    if d.items().len() != errors_before {
        return;
    }
    q.checked.free_hole = free_hole;
    q.checked.why_free = why_free.clone();
    if q.unchecked {
        return;
    }
    if free_hole {
        d.warn(q.loc, format!("{} is not checked against the schema: {why_free}; write `unchecked` in the block to say that is meant", q.name));
        return;
    }
    if variants > MAX_VARIANTS {
        let which: Vec<String> = per_hole.iter().filter(|h| h.1 > 1).map(|h| format!("line {} ({})", h.0.line, h.1)).collect();
        d.error(
            q.loc,
            format!(
                "{} can be written {variants} ways, and the build checks each; the most it will is {MAX_VARIANTS}. The holes that make it grow: {}. Say `unchecked` to skip the check",
                q.name,
                which.join(", ")
            ),
        );
    }
}

/// The part of the sema that reads a query's template, for a template that exists only
/// once the checker has written it (a generated statement's).
pub fn qry_check_template(q: &mut QryQuery, enums: &[QryEnum], d: &mut Diags) {
    check_template(q, enums, d);
}

fn reserved_run_name(s: &str) -> bool {
    ["db", "r", "clk", "a", "run", "st", "e", "q", "cols", "batch", "back", "i", "Q", "table", "and", "or", "not", "true", "false", "null", "this"].contains(&s)
}

fn overlay_prop(into: &mut Vec<QryProp>, p: &QryProp) {
    match into.iter_mut().find(|e| e.name == p.name) {
        Some(e) => *e = p.clone(),
        None => into.push(p.clone()),
    }
}

struct Sema<'a> {
    f: &'a mut QryFile,
    out: &'a mut Diags,
    /// where diagnostics go now: a block's own list while it is checked
    scratch: Option<Diags>,
    opt: &'a QrySemaOptions,
    ns: HashMap<String, (String, Loc)>,
    by_name: BTreeMap<String, Vec<usize>>,
    /// a block some `use` names
    used_any: HashSet<usize>,
    /// Per block: the properties it declares again with another type than the block it
    /// `use`s -> that block's name.
    overlaid: HashMap<usize, BTreeMap<String, String>>,
    enums: Rc<Vec<QryEnum>>,
}

impl Sema<'_> {
    fn dp(&mut self) -> &mut Diags {
        match &mut self.scratch {
            Some(s) => s,
            None => self.out,
        }
    }

    fn run(&mut self) -> bool {
        for db in &mut self.f.databases {
            db.file = self.opt.file.clone();
            db.dir = self.opt.dir.clone();
        }
        self.index_enums();
        self.enums = Rc::new(self.f.enums.clone());
        self.index_databases();
        self.index_blocks();
        for qi in 0..self.f.queries.len() {
            self.resolve(qi, 0);
        }
        // A fragment's lines are checked in each block that uses it: each block's
        // diagnostics go to a scratch list and on once (dilc review 2026-10-19).
        let mut said = HashSet::new();
        for qi in 0..self.f.queries.len() {
            self.scratch = Some(Diags::new(""));
            self.check_query(qi);
            let s = self.scratch.take().expect("set above");
            for e in s.items() {
                if said.insert(format!("E{}:{}:{}", e.loc.line, e.loc.col, e.msg)) {
                    self.out.error(e.loc, e.msg.clone());
                }
            }
            for w in s.warnings() {
                if said.insert(format!("W{}:{}:{}", w.loc.line, w.loc.col, w.msg)) {
                    self.out.warn(w.loc, w.msg.clone());
                }
            }
        }
        // ...and one nobody uses is checked nowhere: said.
        for (qi, q) in self.f.queries.iter().enumerate() {
            if !q.has_query && !self.used_any.contains(&qi) {
                self.out.warn(
                    q.loc,
                    format!("{} has no `query:` or `kind:`, so it is a fragment for other blocks to `use` -- and no block uses it (its lines are checked only where it is used)", q.name),
                );
            }
        }
        self.check_ids();
        !self.out.failed()
    }

    // ---- the names ----

    fn claim(&mut self, name: &str, kind: &str, loc: Loc) {
        if let Some((k, l)) = self.ns.get(name).cloned() {
            self.dp().error(loc, format!("\"{name}\" is already {k} (line {}); enums, groups, blocks and databases share one namespace, `qry`", l.line));
            return;
        }
        self.ns.insert(name.into(), (kind.into(), loc));
    }

    fn index_enums(&mut self) {
        let in_context: HashSet<String> = self.opt.context.iter().flat_map(|c| c.enums.iter().map(|e| e.name.clone())).collect();
        for ei in 0..self.f.enums.len() {
            let e = self.f.enums[ei].clone();
            if !qry_is_identifier(&e.name) {
                self.dp().error(e.loc, format!("\"{}\" is a C++ enum's name, so it has to be an identifier", e.name));
                continue;
            }
            let why = cxx_name_problem(&e.name, true);
            if !why.is_empty() {
                self.dp().error(e.loc, format!("\"{}\" cannot name an enum: {why}; rename it", e.name));
                continue;
            }
            for v in &e.values {
                if let Some(what) = why_reserved(&v.name) {
                    self.dp().error(v.loc, format!("\"{}\" cannot be a value of enum {}: it is {what}, and the value is an enumerator of the C++ enum; rename it", v.name, e.name));
                } else if is_rust_keyword(&v.name) {
                    self.dp().error(v.loc, format!("\"{}\" cannot be a value of enum {}: it is a Rust keyword, and the value is a variant of the Rust enum; rename it", v.name, e.name));
                }
            }
            self.claim(&e.name, "an enum", e.loc);
            if in_context.contains(&e.name) {
                self.dp().error(e.loc, format!("enum {} is declared in another .qry of this app too; both would define qry::{}", e.name, e.name));
            }
            if e.values.is_empty() {
                self.dp().error(e.loc, format!("enum {} has no values", e.name));
            }
            let mut seen = HashSet::new();
            for v in &e.values {
                if !seen.insert(v.name.clone()) {
                    self.dp().error(v.loc, format!("enum {} already has a value called {}", e.name, v.name));
                }
            }
            // Two names on one number: duplicate case labels in name_of() (dilc review pass
            // 2, 2026-10-18).
            let mut numbers: HashMap<i64, String> = HashMap::new();
            for v in &e.values {
                match numbers.get(&v.value) {
                    Some(at) => {
                        let m = format!("enum {}: the value {} is already used by '{at}'; the generated name_of() switches on the values, so each needs its own", e.name, v.value);
                        self.dp().error(v.loc, m);
                    }
                    None => {
                        numbers.insert(v.value, v.name.clone());
                    }
                }
            }
        }
    }

    fn index_databases(&mut self) {
        let mut ids: HashMap<String, (String, Loc)> = HashMap::new();
        for (i, c) in self.opt.context.iter().enumerate() {
            for db in &c.databases {
                if db.has_id {
                    ids.insert(db.id.clone(), (self.opt.context_names.get(i).cloned().unwrap_or_else(|| "?".into()), db.loc));
                }
            }
        }
        for di in 0..self.f.databases.len() {
            let db = self.f.databases[di].clone();
            if !db.has_id {
                self.dp().error(db.loc, "a Database needs an id (`id: library`): queries name it, and its migrate() and check_schema() are called by it");
            } else if !qry_is_identifier(&db.id) {
                self.dp().error(db.id_loc, format!("\"{}\" is a C++ namespace's name, so a Database's id has to be an identifier", db.id));
            } else if !cxx_name_problem(&db.id, false).is_empty() {
                self.dp().error(db.id_loc, format!("\"{}\" cannot be a Database's id, which names a C++ namespace: {}", db.id, cxx_name_problem(&db.id, false)));
            } else {
                match ids.get(&db.id) {
                    Some((file, l)) => {
                        let m = format!("the Database id \"{}\" is already used, in {file} line {}", db.id, l.line);
                        self.dp().error(db.id_loc, m);
                    }
                    None => {
                        ids.insert(db.id.clone(), (self.opt.file.clone(), db.id_loc));
                    }
                }
                self.claim(&db.id, "a Database", db.id_loc);
            }
            if db.versions_table.set && !qry_is_identifier(&db.versions_table.v) {
                self.dp().error(
                    db.versions_table.loc,
                    format!("\"{}\" is a table's name, and the versions table is spliced into SQL, so it has to be an identifier", db.versions_table.v),
                );
            }
            if db.versions_column.set && !qry_is_identifier(&db.versions_column.v) {
                self.dp().error(db.versions_column.loc, format!("\"{}\" is a column's name, spliced into SQL, so it has to be an identifier", db.versions_column.v));
            }
            // Migrations, in the order they run.
            let mut versions: HashMap<i64, Loc> = HashMap::new();
            for m in &db.migrations {
                match versions.get(&m.version) {
                    Some(seen) => {
                        let msg = format!("migration {} is already declared on line {}", m.version, seen.line);
                        self.dp().error(m.loc, msg);
                    }
                    None => {
                        versions.insert(m.version, m.loc);
                    }
                }
                let mut ensured = HashSet::new();
                for e in &m.ensures {
                    if !qry_is_identifier(&e.table) || !qry_is_identifier(&e.column) {
                        self.dp().error(e.loc, "`ensure column` names an identifier table and column: both are spliced into ALTER TABLE");
                    }
                    if !ensured.insert(format!("{}.{}", lower_of(&e.table), lower_of(&e.column))) {
                        self.dp().error(e.loc, format!("migration {} already ensures {}.{}", m.version, e.table, e.column));
                    }
                    if e.decl.bytes().all(|c| c.is_ascii_whitespace() || c == 0x0b) {
                        self.dp().error(e.loc, format!("`ensure column {}.{}` needs its declaration, such as \"TEXT\" or \"REAL DEFAULT 0\"", e.table, e.column));
                    }
                }
            }
            if db.has_baseline {
                let b = &db.baseline;
                if db.migrations.is_empty() {
                    self.dp().error(b.loc, "a Baseline stands for the migrations up to its version, and this Database has none: make its sql migration 1");
                } else if !versions.contains_key(&b.version) {
                    self.dp().error(
                        b.loc,
                        format!("the Baseline's version {} is not one of the migrations': it makes the schema the chain has after one of them, and the file is stamped so", b.version),
                    );
                }
                let mut allowed = HashSet::new();
                for a in &b.allows {
                    let key = format!("{}:{}.{}", a.kind as i32, lower_of(&a.table), lower_of(&a.name));
                    if !allowed.insert(key) {
                        self.dp().error(a.loc, "this `allow` line is already in the Baseline");
                    }
                }
            }
            self.f.databases[di].migrations.sort_by_key(|m| m.version);

            let mut tables = HashSet::new();
            for t in &db.tables {
                if !tables.insert(t.name.clone()) {
                    self.dp().error(t.loc, format!("table {} is already described in this Database", t.name));
                }
                if t.columns.is_empty() {
                    self.dp().error(t.loc, format!("table {} describes no column", t.name));
                }
                let mut cols = BTreeSet::new();
                for c in &t.columns {
                    if !cols.insert(c.name.clone()) {
                        self.dp().error(c.loc, format!("table {} already has a column called {}", t.name, c.name));
                    }
                }
                for u in &t.uniques {
                    let mut seen = HashSet::new();
                    for c in &u.columns {
                        if !cols.contains(c) {
                            let all: Vec<String> = cols.iter().cloned().collect();
                            let m = format!("`unique (...)` names {c}, which table {} does not describe{}", t.name, did_you_mean(c, &all));
                            self.dp().error(u.loc, m);
                        }
                        if !seen.insert(c.clone()) {
                            self.dp().error(u.loc, format!("`unique (...)` names {c} twice"));
                        }
                    }
                }
            }
            let mut fns = HashSet::new();
            for func in &db.functions {
                if !fns.insert(func.name.clone()) {
                    self.dp().error(func.loc, format!("function {} is already declared in this Database", func.name));
                }
            }
            let mut colls = HashSet::new();
            for c in &db.collations {
                if !colls.insert(c.name.clone()) {
                    self.dp().error(c.loc, format!("collation {} is already declared in this Database", c.name));
                }
            }
        }
    }

    fn index_blocks(&mut self) {
        for gi in 0..self.f.groups.len() {
            let (name, loc) = (self.f.groups[gi].name.clone(), self.f.groups[gi].loc);
            if !qry_is_identifier(&name) {
                self.dp().error(loc, format!("\"{name}\" is a C++ namespace's name, so a group has to be an identifier"));
            } else if !cxx_name_problem(&name, false).is_empty() {
                self.dp().error(loc, format!("\"{name}\" cannot name a group, which is a C++ namespace: {}", cxx_name_problem(&name, false)));
            }
            self.claim(&name, "a group", loc);
        }
        let mut seen: HashMap<String, Loc> = HashMap::new(); // "Group.Name" -> where
        for qi in 0..self.f.queries.len() {
            let (name, group, loc) = {
                let q = &self.f.queries[qi];
                (q.name.clone(), q.group.clone(), q.loc)
            };
            if !qry_is_identifier(&name) {
                self.dp().error(loc, format!("\"{name}\" is a C++ class name, so it has to be an identifier"));
            } else if !cxx_name_problem(&name, true).is_empty() {
                self.dp().error(loc, format!("\"{name}\" cannot name a block, which is a C++ class: {}; rename the block", cxx_name_problem(&name, true)));
            }
            let key = if group.is_empty() { name.clone() } else { format!("{group}.{name}") };
            match seen.get(&key) {
                Some(at) => {
                    let m = format!("a block called {key} is already declared on line {}", at.line);
                    self.dp().error(loc, m);
                }
                None => {
                    seen.insert(key.clone(), loc);
                }
            }
            if group.is_empty() {
                self.claim(&name, "a block", loc);
            } else {
                let n = self.f.enums.iter().filter(|e| e.name == name).count();
                for _ in 0..n {
                    self.dp().error(loc, format!("{name} is also the name of an enum, and inside its own group it would hide the enum from its own properties"));
                }
            }
            self.by_name.entry(name.clone()).or_default().push(qi);
            if !group.is_empty() {
                self.by_name.entry(key).or_default().push(qi);
            }
        }
    }

    fn find_group(&self, name: &str) -> Option<&QryGroup> {
        self.f.groups.iter().find(|g| g.name == name)
    }

    // ---- `use` ----

    fn resolve(&mut self, qi: usize, depth: i32) {
        {
            let q = &self.f.queries[qi];
            if q.resolved {
                return;
            }
            if q.resolving {
                // The frame that is resolving q finishes it (dilc review 2026-10-19).
                let (loc, m) = (q.loc, format!("{} uses itself, round a chain of `use`", q.name));
                self.dp().error(loc, m);
                return;
            }
            if depth > MAX_USE_DEPTH * 4 {
                let (loc, m) = (q.loc, format!("a chain of `use` goes too deep to follow at {}", q.name));
                self.dp().error(loc, m);
                self.f.queries[qi].resolved = true;
                return;
            }
        }
        self.f.queries[qi].resolving = true;

        let mut database: QOpt<String> = QOpt::default();
        let mut table: QOpt<String> = QOpt::default();
        let mut sql: QOpt<String> = QOpt::default();
        let mut entity: QOpt<String> = QOpt::default();
        let mut returns: QOpt<i32> = QOpt::default();
        let (mut values_key, mut values_type, mut values_optional) = (QColType::String, QColType::Int, false);
        let mut maps: Vec<QryMap> = Vec::new();
        let mut entity_from_use = false;
        let mut boxed = false;
        let mut tmpl = QTemplate::new();
        let mut has_query = false;
        let mut unchecked = false;
        let mut unchecked_loc = Loc::default();
        let mut props: Vec<QryProp> = Vec::new();
        let mut reqs: Vec<QryRequire> = Vec::new();
        let mut kind: QOpt<i32> = QOpt::default();
        let (mut wheres, mut sets): (Vec<QryClause>, Vec<QryClause>) = (Vec::new(), Vec::new());
        let mut where_all = false;
        let mut where_all_loc = Loc::default();
        let mut order: QOpt<String> = QOpt::default();
        let mut order_tmpl = QTemplate::new();
        let (mut limit, mut offset): (QOpt<QryLimit>, QOpt<QryLimit>) = (QOpt::default(), QOpt::default());
        let mut instance: QOpt<String> = QOpt::default();
        let mut instance_many = false;
        let mut instance_as: QOpt<String> = QOpt::default();
        let mut returning: QOpt<String> = QOpt::default();
        let mut returning_cols: Vec<String> = Vec::new();
        let mut conflict: QOpt<String> = QOpt::default();
        let mut conflict_cols: Vec<String> = Vec::new();
        let (mut into_model, mut model_key): (QOpt<String>, QOpt<String>) = (QOpt::default(), QOpt::default());

        // A group's defaults, remembered as defaults (dilc review 2026-10-19, user's
        // decision).
        let (mut database_gd, mut table_gd, mut entity_gd) = (false, false, false);
        let qgroup = self.f.queries[qi].group.clone();
        if let Some(g) = self.find_group(&qgroup) {
            database = g.database.clone();
            table = g.table.clone();
            entity = g.entity.clone();
            boxed = g.entity_boxed;
            database_gd = database.set;
            table_gd = table.set;
            entity_gd = entity.set;
        }
        let (mut kind_from, mut query_from) = (String::new(), String::new());
        let (mut kind_from_loc, mut query_from_loc) = (Loc::default(), Loc::default());
        // Lines already taken, by where they were written: a diamond brings Base's twice
        // (dilc review 2026-10-19).
        let mut taken: HashSet<String> = HashSet::new();
        let line_key = |what: &str, l: Loc| format!("{what}{}:{}", l.line, l.col);
        let mut used: HashMap<usize, Loc> = HashMap::new(); // a block `use`d once already

        let uses = self.f.queries[qi].uses.clone();
        let qname = self.f.queries[qi].name.clone();
        for u in &uses {
            let Some(cands) = self.by_name.get(&u.name).cloned() else {
                if self.find_group(&u.name).is_some() {
                    self.dp().error(u.loc, format!("{} is a group; `use` a block of it, as {}.Block", u.name, u.name));
                } else {
                    let names: Vec<String> = self.by_name.keys().cloned().collect();
                    let m = format!("there is no block called {} in this file{}", u.name, did_you_mean(&u.name, &names));
                    self.dp().error(u.loc, m);
                }
                continue;
            };
            if cands.len() > 1 {
                let names: Vec<String> = cands
                    .iter()
                    .map(|&c| {
                        let x = &self.f.queries[c];
                        if x.group.is_empty() { x.name.clone() } else { format!("{}.{}", x.group, x.name) }
                    })
                    .collect();
                let m = format!("{} names more than one block ({}); say which, as Group.{}", u.name, names.join(", "), u.name);
                self.dp().error(u.loc, m);
                continue;
            }
            let si = cands[0];
            if si == qi {
                self.dp().error(u.loc, format!("{qname} cannot use itself"));
                continue;
            }
            // Twice is a mistake (dilc review pass 2, 2026-10-18).
            if let Some(prev) = used.get(&si) {
                let m = format!("{qname} already uses {} (line {}); a second `use` would double its where and require lines", u.name, prev.line);
                self.dp().error(u.loc, m);
                continue;
            }
            used.insert(si, u.loc);
            self.used_any.insert(si);
            self.resolve(si, depth + 1);
            let src_chain = self.f.queries[si].chain;
            if src_chain + 1 > self.f.queries[qi].chain {
                self.f.queries[qi].chain = src_chain + 1;
            }
            let src = self.f.queries[si].clone();
            for p in &src.props {
                let mut copy = p.clone();
                if copy.from.is_empty() {
                    copy.from = src.name.clone();
                }
                // Two used blocks with one property of two types (dilc review 2026-10-19).
                let clashes: Vec<String> = props
                    .iter()
                    .filter(|have| have.name == copy.name && have.from != copy.from && (have.ty.kind != copy.ty.kind || have.ty.en != copy.ty.en))
                    .map(|have| {
                        format!(
                            "{qname} uses {} and {}, which both declare a property {}: {} in {}, {} in {}; declare it in {qname} to say which",
                            have.from,
                            copy.from,
                            copy.name,
                            type_word(&have.ty),
                            have.from,
                            type_word(&copy.ty),
                            copy.from
                        )
                    })
                    .collect();
                for m in clashes {
                    self.dp().error(u.loc, m);
                }
                overlay_prop(&mut props, &copy);
            }
            for r in &src.requires {
                if !taken.insert(line_key("r", r.loc)) {
                    continue;
                }
                let mut copy = r.clone();
                if copy.from.is_empty() {
                    copy.from = src.name.clone();
                }
                reqs.push(copy);
            }
            for m in &src.maps {
                if !taken.insert(line_key("m", m.loc)) {
                    continue;
                }
                let mut copy = m.clone();
                if copy.from.is_empty() {
                    copy.from = src.name.clone();
                }
                maps.push(copy);
            }
            // A default of src's own group: carried only to a block of that group.
            let same_group = src.group == qgroup;
            if src.database.set && (!src.database_group_default || same_group) {
                database = src.database.clone();
                database_gd = src.database_group_default;
            }
            if src.table.set && (!src.table_group_default || same_group) {
                table = src.table.clone();
                table_gd = src.table_group_default;
            }
            if src.entity.set && (!src.entity_group_default || same_group) {
                entity = src.entity.clone();
                boxed = src.entity_boxed;
                entity_gd = src.entity_group_default;
                entity_from_use = !src.entity_group_default;
            }
            if src.has_query {
                sql = src.sql_text.clone();
                tmpl = src.tmpl.clone();
                has_query = true;
                if src.sql_text.set {
                    query_from = if src.query_from.is_empty() { src.name.clone() } else { src.query_from.clone() };
                    query_from_loc = u.loc;
                }
            }
            if src.returns.set {
                returns = src.returns.clone();
                values_key = src.values_key;
                values_type = src.values_type;
                values_optional = src.values_optional;
            }
            if src.unchecked && !unchecked {
                unchecked = true;
                unchecked_loc = src.unchecked_loc;
            }
            if src.kind.set {
                kind = src.kind.clone();
                kind_from = if src.kind_from.is_empty() { src.name.clone() } else { src.kind_from.clone() };
                kind_from_loc = u.loc;
            }
            for w in &src.wheres {
                if !taken.insert(line_key("w", w.loc)) {
                    continue;
                }
                let mut copy = w.clone();
                if copy.from.is_empty() {
                    copy.from = src.name.clone();
                }
                wheres.push(copy);
            }
            for s in &src.sets {
                if !taken.insert(line_key("s", s.loc)) {
                    continue;
                }
                let mut copy = s.clone();
                if copy.from.is_empty() {
                    copy.from = src.name.clone();
                }
                sets.push(copy);
            }
            if src.where_all {
                where_all = true;
                where_all_loc = src.where_all_loc;
            }
            if src.order.set {
                order = src.order.clone();
                order_tmpl = src.order_tmpl.clone();
            }
            if src.limit.set {
                limit = src.limit.clone();
            }
            if src.offset.set {
                offset = src.offset.clone();
            }
            if src.instance.set {
                instance = src.instance.clone();
                instance_many = src.instance_many;
                instance_as = src.instance_as.clone();
            }
            if src.returning.set {
                returning = src.returning.clone();
                returning_cols = src.returning_cols.clone();
            }
            if src.conflict.set {
                conflict = src.conflict.clone();
                conflict_cols = src.conflict_cols.clone();
            }
            if src.into_model.set {
                into_model = src.into_model.clone();
                model_key = src.model_key.clone(); // the key belongs to the model it was said with
            }
        }

        // The block's own, over everything reused.
        let own_props = self.f.queries[qi].props.clone();
        let mut own = HashSet::new();
        for p in &own_props {
            if !own.insert(p.name.clone()) {
                let m = format!("the property {} is already declared in {qname}", p.name);
                self.dp().error(p.loc, m);
            }
            for have in &props {
                if have.name == p.name && !have.from.is_empty() && (have.ty.kind != p.ty.kind || have.ty.en != p.ty.en) {
                    self.overlaid.entry(qi).or_default().insert(p.name.clone(), have.from.clone());
                }
            }
            overlay_prop(&mut props, p);
        }
        let chain;
        {
            let q = &mut self.f.queries[qi];
            reqs.append(&mut q.requires);
            q.props = props;
            q.requires = reqs;
            maps.append(&mut q.maps);
            q.maps = maps;
            if !q.entity.set && entity.set {
                q.entity.put(entity.v, entity.loc);
                q.entity_boxed = boxed;
                q.entity_group_default = entity_gd && !entity_from_use;
            }
            if !q.database.set && database.set {
                q.database_group_default = database_gd;
            }
            if !q.table.set && table.set {
                q.table_group_default = table_gd;
            }
            q.database.inherit(&database);
            q.table.inherit(&table);
            if !q.has_query && has_query {
                q.sql_text = sql;
                q.tmpl = tmpl;
                q.has_query = true;
                if q.sql_text.set {
                    q.query_from = query_from;
                    q.query_from_loc = query_from_loc;
                }
            }
            if !q.returns.set && returns.set {
                q.values_key = values_key;
                q.values_type = values_type;
                q.values_optional = values_optional;
            }
            q.returns.inherit(&returns);
            if !q.unchecked && unchecked {
                q.unchecked = true;
                q.unchecked_loc = unchecked_loc;
            }
            // The generated statement: what was reused, then the block's own lines.
            if !q.kind.set && kind.set {
                q.kind_from = kind_from;
                q.kind_from_loc = kind_from_loc;
            }
            q.kind.inherit(&kind);
            if q.kind.set {
                q.has_query = true;
            }
            wheres.append(&mut q.wheres);
            q.wheres = wheres;
            sets.append(&mut q.sets);
            q.sets = sets;
            if where_all && !q.where_all {
                q.where_all = true;
                q.where_all_loc = where_all_loc;
            }
            if !q.order.set && order.set {
                q.order = order;
                q.order_tmpl = order_tmpl;
            }
            q.limit.inherit(&limit);
            q.offset.inherit(&offset);
            if !q.instance.set && instance.set {
                q.instance = instance;
                q.instance_many = instance_many;
                q.instance_as = instance_as;
            }
            if !q.returning.set && returning.set {
                q.returning = returning;
                q.returning_cols = returning_cols;
            }
            if !q.conflict.set && conflict.set {
                q.conflict = conflict;
                q.conflict_cols = conflict_cols;
            }
            if !q.into_model.set && into_model.set {
                q.into_model = into_model;
                q.model_key = model_key;
            }
            chain = q.chain;
        }
        if chain > MAX_USE_DEPTH {
            let m = format!("a chain of `use` may be {MAX_USE_DEPTH} deep at most, and {qname}'s is {chain}");
            let loc = self.f.queries[qi].loc;
            self.dp().error(loc, m);
        }
        let q = &mut self.f.queries[qi];
        q.resolving = false;
        q.resolved = true;
    }

    // ---- a resolved block ----

    fn check_prop(&mut self, p: &QryProp) {
        if p.ty.kind != QType::Enum {
            return;
        }
        let enums = self.enums.clone();
        let Some(e) = enums.iter().find(|e| e.name == p.ty.en) else {
            let names: Vec<String> = enums.iter().map(|e| e.name.clone()).collect();
            let m = format!("\"{}\" is not a property type: int, real, bool, string, list<...>, or an enum declared in this file{}", p.ty.en, did_you_mean(&p.ty.en, &names));
            self.dp().error(p.loc, m);
            return;
        };
        if p.has_default && !e.values.iter().any(|v| v.name == p.def.text) {
            let names: Vec<String> = e.values.iter().map(|v| v.name.clone()).collect();
            let m = format!("{} has no value called {}{}", e.name, p.def.text, did_you_mean(&p.def.text, &names));
            self.dp().error(p.loc, m);
        }
    }

    fn resolve_database(&mut self, q: &mut QryQuery) {
        let mut visible: Vec<(QryDbRef, String, bool)> = Vec::new();
        for (i, db) in self.f.databases.iter().enumerate() {
            visible.push((QryDbRef::Own(i), db.id.clone(), db.has_id));
        }
        for (fi, c) in self.opt.context.iter().enumerate() {
            for (i, db) in c.databases.iter().enumerate() {
                visible.push((QryDbRef::Context(fi, i), db.id.clone(), db.has_id));
            }
        }
        if q.database.set {
            if let Some(v) = visible.iter().find(|v| v.2 && v.1 == q.database.v) {
                q.db = Some(v.0);
                return;
            }
            let names: Vec<String> = visible.iter().map(|v| v.1.clone()).collect();
            let m = format!("there is no Database called {}{}", q.database.v, did_you_mean(&q.database.v, &names));
            self.dp().error(q.database.loc, m);
            return;
        }
        if visible.len() == 1 {
            q.db = Some(visible[0].0);
            return;
        }
        if visible.is_empty() {
            let m = format!("{} runs against no Database: none is declared in this file or in the .qry files it is compiled with (`--with`)", q.name);
            self.dp().error(q.loc, m);
            return;
        }
        let names: Vec<String> = visible.iter().map(|v| v.1.clone()).collect();
        let m = format!("{} does not say which Database it runs against, and there are {} ({}): say `database: <id>`, here or on its group", q.name, visible.len(), names.join(", "));
        self.dp().error(q.loc, m);
    }

    // ---- a generated statement ----

    /// What `kind:` and its lines may say together. Table-dependent checks are the
    /// checker's.
    fn check_generated(&mut self, q: &mut QryQuery) {
        let d = match &mut self.scratch {
            Some(s) => s,
            None => &mut *self.out,
        };
        let stray = |d: &mut Diags, loc: Loc, what: &str| {
            d.error(loc, format!("`{what}` belongs to a generated statement -- one that says `kind:` -- and {} writes its own SQL with `query:`", q.name));
        };
        if !q.kind.set {
            if let Some(w) = q.wheres.first() {
                stray(d, w.loc, "where");
            }
            if let Some(s) = q.sets.first() {
                stray(d, s.loc, "set");
            }
            if q.where_all {
                stray(d, q.where_all_loc, "where all");
            }
            if q.order.set {
                stray(d, q.order.loc, "order:");
            }
            if q.limit.set {
                stray(d, q.limit.loc, "limit:");
            }
            if q.offset.set {
                stray(d, q.offset.loc, "offset:");
            }
            if q.instance.set {
                stray(d, q.instance.loc, if q.instance_many { "instances:" } else { "instance:" });
            }
            if q.conflict.set {
                stray(d, q.conflict.loc, "conflict:");
            }
            if q.returning.set {
                stray(d, q.returning.loc, "returning");
            }
            return;
        }
        let kind = QKind::from_i32(q.kind.v);
        let what = format!("a generated {}", qkind_name(kind));
        let no = |d: &mut Diags, loc: Loc, word: &str, why: &str| {
            d.error(loc, format!("{what} takes no `{word}`: {why}"));
        };
        if q.sql_text.set {
            // Either one may have come with a `use`: say which, at the `use`.
            let mut came = String::new();
            let mut at = q.kind.loc;
            if !q.kind_from.is_empty() {
                came += &format!("; `kind:` came with `use {}` (line {})", q.kind_from, q.kind_from_loc.line);
                at = q.kind_from_loc;
            }
            if !q.query_from.is_empty() {
                came += &format!("; `query:` came with `use {}` (line {})", q.query_from, q.query_from_loc.line);
                if q.kind_from.is_empty() {
                    at = q.query_from_loc;
                }
            }
            d.error(at, format!("{} says both `kind:` and `query:`: `kind:` has dilc write the statement, `query:` is one you wrote{came}", q.name));
        }
        if !q.table.set {
            d.error(q.kind.loc, format!("{what} needs a `table:`, here or on its group"));
        }
        let frag = !q.wheres.is_empty() || !q.sets.is_empty() || q.where_all || q.order.set || q.limit.set || q.offset.set;
        match kind {
            QKind::Select => {
                if let Some(s) = q.sets.first() {
                    no(d, s.loc, "set", "that is an update's");
                }
                if q.where_all {
                    no(d, q.where_all_loc, "where all", "a select with no `where` reads every row already");
                }
                // A select may take one row.
                if q.instance.set && q.instance_many {
                    no(d, q.instance.loc, "instances:", "it reads rows like one row it is given: `instance:`");
                }
                if q.returning.set {
                    no(d, q.returning.loc, "returning", "a select returns its own columns");
                }
                if q.conflict.set {
                    no(d, q.conflict.loc, "conflict:", "that is an upsert's");
                }
            }
            QKind::Insert | QKind::Upsert => {
                if let Some(w) = q.wheres.first() {
                    no(d, w.loc, "where", "it is written from the table's columns");
                }
                if let Some(s) = q.sets.first() {
                    no(d, s.loc, "set", "it is written from the table's columns");
                }
                if q.where_all {
                    no(d, q.where_all_loc, "where all", "it is written from the table's columns");
                }
                if q.order.set {
                    no(d, q.order.loc, "order:", "there are no rows to order");
                }
                if q.limit.set {
                    no(d, q.limit.loc, "limit:", "there are no rows to limit");
                }
                if q.offset.set {
                    no(d, q.offset.loc, "offset:", "there are no rows to skip");
                }
                if kind == QKind::Insert && q.conflict.set {
                    no(d, q.conflict.loc, "conflict:", "that is an upsert's: say `kind: upsert`");
                }
            }
            QKind::Update | QKind::Delete => {
                if q.conflict.set {
                    no(d, q.conflict.loc, "conflict:", "that is an upsert's");
                }
                if q.offset.set {
                    no(d, q.offset.loc, "offset:", "that is a select's");
                }
                if kind == QKind::Delete
                    && let Some(s) = q.sets.first()
                {
                    no(d, s.loc, "set", "that is an update's");
                }
                if q.order.set && !q.limit.set {
                    no(d, q.order.loc, "order:", "without a `limit:` it changes nothing about which rows");
                }
                if frag {
                    if kind == QKind::Update && q.sets.is_empty() {
                        d.error(q.kind.loc, format!("{what} written with `where` or `limit:` needs its `set` lines, which say what to change"));
                    }
                    // With an instance and no `where`, the key finds the row.
                    if q.wheres.is_empty() && !q.where_all && !q.instance.set {
                        let verb = if kind == QKind::Update { "changes" } else { "deletes" };
                        d.error(q.kind.loc, format!("{what} with no `where` {verb} every row; say `where all` if that is meant"));
                    }
                    if q.where_all && !q.wheres.is_empty() {
                        d.error(q.where_all_loc, "`where all` says there is no condition, and this block also has `where` lines");
                    }
                }
            }
        }
        // Rows go into a model, which fills from selects only (dilc review 2026-10-18).
        if kind != QKind::Select && q.into_model.set {
            no(d, q.into_model.loc, "into model", if q.returning.set { "a model fills from a select; `returning` rows go to Rust" } else { "it returns no rows" });
        }
        // What it returns.
        if kind == QKind::Select {
            if !q.returns.set {
                q.returns.put(QReturns::List as i32, q.kind.loc);
            } else {
                let r = QReturns::from_i32(q.returns.v);
                if !(qreturns_is_rows(r) || r == QReturns::Exists) {
                    d.error(q.returns.loc, format!("a generated select returns rows: `returns: list`, `one` or `exists`, not `{}`", qreturns_text(q)));
                }
            }
        } else if q.returning.set {
            // `returning`: the columns come back as rows, a list unless it says one.
            if !q.returns.set {
                q.returns.put(QReturns::List as i32, q.returning.loc);
            } else if !qreturns_is_rows(QReturns::from_i32(q.returns.v)) {
                d.error(q.returns.loc, format!("{what} with `returning` returns rows: `returns: list` or `one`"));
            }
            if q.instance.set && q.instance_many {
                d.error(q.returning.loc, "`returning` hands back the row a statement wrote, one at a time: with `instances:` there is a batch; use `instance:`");
            }
            if qry_sqlite_is_android() {
                d.error(q.returning.loc, "`returning` needs SQLite 3.35, and an app built `SQLITE system` may meet Android 9's 3.22");
            }
        } else if q.returns.set {
            let r = QReturns::from_i32(q.returns.v);
            if r != QReturns::None && r != QReturns::Changes {
                d.error(q.returns.loc, format!("{what} returns no rows, so not `{}`: `returns:` is `changes` (or leave it out)", qreturns_text(q)));
            }
        }
        // The instance.
        if q.instance.set {
            let kw = if q.instance_many { "instances:" } else { "instance:" };
            if reserved_run_name(&q.instance.v) {
                d.error(q.instance.loc, format!("`{}` cannot name the row: the generated run() uses it itself", q.instance.v));
            }
            for p in &q.props {
                if p.name == q.instance.v || p.name == q.row_name() {
                    d.error(q.instance.loc, format!("`{}` is a property of {} too; the row and the property need two names", p.name, q.name));
                }
                // run()'s parameter would hide the member that holds the property, `name_`
                // (dilc review 2026-10-19).
                let under = format!("{}_", p.name);
                if under == q.instance.v || under == q.row_name() {
                    d.error(q.instance.loc, format!("`{under}` cannot name the row: the generated class holds the property {} in a member of that name", p.name));
                }
            }
            if q.instance_as.set && reserved_run_name(&q.instance_as.v) {
                d.error(q.instance_as.loc, format!("`{}` cannot name the row: the generated run() uses it itself", q.instance_as.v));
            }
            if !q.entity.set {
                d.error(q.instance.loc, format!("`{kw}` takes an object of the app's own class, and this query names none: add `entity: native \"app::Post\"`"));
            }
        } else if q.entity.set && !q.entity_group_default && kind != QKind::Select && !q.returning.set {
            d.error(
                q.entity.loc,
                format!("`entity:` says what an `instance:` is, or what rows go into, and {what} with no `instance:` returns no rows; give it an `instance:` or take the `entity:` out"),
            );
        }
        // limit and offset that name a property.
        for (l, kw) in [(&q.limit, "limit"), (&q.offset, "offset")] {
            if !l.set || !l.v.is_prop {
                continue;
            }
            match q.props.iter().rev().find(|x| x.name == l.v.prop) {
                None => {
                    let names: Vec<String> = q.props.iter().map(|x| x.name.clone()).collect();
                    d.error(l.loc, format!("`{kw}: {}` names a property, and there is none called {}{}", l.v.prop, l.v.prop, did_you_mean(&l.v.prop, &names)));
                }
                Some(p) if p.ty.kind != QType::Int => {
                    d.error(l.loc, format!("`{kw}: {}`: {} is {} property, and {} is an int", l.v.prop, l.v.prop, qry_a(qtype_name(p.ty.kind)), qry_a(kw)));
                }
                Some(_) => {}
            }
        }
        let enums = self.enums.clone();
        let sc = scope(q, &enums);
        for w in &q.wheres {
            if let Some(when) = &w.when {
                expect_condition(when, &sc, d, "a `when`");
            }
        }
    }

    fn check_query(&mut self, qi: usize) {
        let mut q = std::mem::take(&mut self.f.queries[qi]);
        let enums = self.enums.clone();
        for p in q.props.clone() {
            self.check_prop(&p);
        }
        for r in q.requires.clone() {
            let before = self.dp().items().len();
            {
                let sc = scope(&q, &enums);
                let d = match &mut self.scratch {
                    Some(s) => s,
                    None => &mut *self.out,
                };
                expect_condition(r.cond.as_deref().expect("a condition"), &sc, d, "a `require`");
            }
            // A reused `require` that no longer types: the block declared one of its
            // properties again with another type. Say so.
            if self.dp().items().len() != before
                && !r.from.is_empty()
                && let Some(ov) = self.overlaid.get(&qi).cloned()
            {
                for (name, from) in ov {
                    let m = format!("(this `require` came with `use {}`; {} declares the property {name} again, with another type than {from}'s)", r.from, q.name);
                    self.dp().error(r.loc, m);
                }
            }
        }
        // A block with no query is a fragment: it has no class, no id and no database.
        if q.has_query {
            self.resolve_database(&mut q);
            if q.table.set && q.table.v.is_empty() {
                self.dp().error(q.table.loc, "`table:` names a table");
            }
            self.check_generated(&mut q);
            if !q.kind.set {
                if q.tmpl.is_empty() {
                    if q.sql_text.set && q.sql_text.v.is_empty() {
                        self.dp().error(q.sql_text.loc, "the query is empty");
                    }
                } else {
                    let d = match &mut self.scratch {
                        Some(s) => s,
                        None => &mut *self.out,
                    };
                    check_template(&mut q, &enums, d);
                }
            }
        }
        self.f.queries[qi] = q;
    }

    // ---- ids ----

    fn check_ids(&mut self) {
        let mut ids: HashMap<String, (String, Loc)> = HashMap::new();
        for (i, c) in self.opt.context.iter().enumerate() {
            for q in c.queries.iter().filter(|q| q.has_query) {
                let id = if q.id.set { q.id.v.clone() } else { qry_infer_id(&q.name) };
                let label = if q.group.is_empty() { q.name.clone() } else { format!("{}.{}", q.group, q.name) };
                ids.insert(id, (format!("{}: {label}", self.opt.context_names.get(i).map_or("?", |s| s.as_str())), q.loc));
            }
        }
        for qi in 0..self.f.queries.len() {
            let q = &mut self.f.queries[qi];
            if !q.has_query {
                continue;
            }
            let label = if q.group.is_empty() { q.name.clone() } else { format!("{}.{}", q.group, q.name) };
            q.final_id = if q.id.set { q.id.v.clone() } else { qry_infer_id(&q.name) };
            let at = if q.id.set { q.id.loc } else { q.loc };
            if q.final_id.is_empty() || q.final_id.contains([' ', '\t', '\n', '"', '\\']) {
                self.out.error(at, "an id is a name, without spaces or quotes");
                continue;
            }
            if let Some((what, l)) = ids.get(&q.final_id) {
                let tail = if q.id.set { "" } else { "; it was inferred from the block's name, and an explicit `id:` on either one settles it" };
                let m = format!("the id \"{}\" of {label} is also the id of {what} (line {}){tail}", q.final_id, l.line);
                self.out.error(at, m);
                continue;
            }
            ids.insert(q.final_id.clone(), (format!("{}: {label}", self.opt.file), q.loc));
        }
    }
}

/// `use`, defaults, ids, types, binds, holes: everything that can be said without opening a
/// database. The context files' Databases are stamped with their file and directory, as
/// dilc does through its shared pointers.
pub fn qry_analyze(f: &mut QryFile, d: &mut Diags, opt: &mut QrySemaOptions) -> bool {
    for i in 0..opt.context.len() {
        let name = opt.context_names.get(i).cloned().unwrap_or_default();
        let dir = opt.context_dirs.get(i).cloned().unwrap_or_default();
        for db in &mut Rc::make_mut(&mut opt.context[i]).databases {
            db.file = name.clone();
            db.dir = dir.clone();
        }
    }
    let mut s = Sema {
        f,
        out: d,
        scratch: None,
        opt,
        ns: HashMap::new(),
        by_name: BTreeMap::new(),
        used_any: HashSet::new(),
        overlaid: HashMap::new(),
        enums: Rc::new(Vec::new()),
    };
    s.run()
}
