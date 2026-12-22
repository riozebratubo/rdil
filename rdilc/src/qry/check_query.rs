//! The query half of dil_qry_check.cpp: a generated statement written from the schema
//! (a fragment statement's template, or a column statement's plan and every form of it), a
//! hand-written upsert rewritten for SQLite 3.22 under --sqlite android, every query
//! prepared in every combination of its holes' texts, enum binds typed by the column they
//! meet, the result columns read, and the rows mapped.

use super::ast::*;
use super::check::*;
use super::expr::{qry_hole_alts, qtype_is_list, qtype_name};
use super::map::{qry_camel, qry_resolve_mapping};
use super::parser::qkind_name;
use super::qry_sqlite_is_android;
use super::sema::qry_check_template;
use super::sql_text::*;
use crate::diag::Loc;
use crate::sema::did_you_mean::did_you_mean;
use rdil_sqlite::sql_gen;
use rdil_sqlite::{Db, SQLITE_NULL, SQLITE_ROW};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// A statement as text, with its binds in the order of ?1, ?2, ..., and where each Text
/// piece starts in it (an SQL error's place, mapped back to the .qry).
#[derive(Default)]
pub struct Rendered {
    pub sql: String,
    pub binds: Vec<QPiece>,
    pub texts: Vec<(usize, QPiece)>,
}

/// Text and Bind pieces only; a Hole is the caller's to fill.
fn render_piece(p: &QPiece, r: &mut Rendered) {
    if p.kind == QPieceKind::Text {
        r.texts.push((r.sql.len(), p.clone()));
        r.sql += &p.text;
    } else if p.kind == QPieceKind::Bind {
        r.binds.push(p.clone());
        r.sql += &format!("?{}", r.binds.len());
    }
}

fn render_pieces(pieces: &[QPiece], r: &mut Rendered) {
    for p in pieces {
        render_piece(p, r);
    }
}

fn prop_of<'q>(q: &'q QryQuery, name: &str) -> Option<&'q QryProp> {
    q.props.iter().rev().find(|p| p.name == name)
}

/// Whether a bind is an enum property's with no suffix: its column has to be found.
fn needs_column(q: &QryQuery, p: &QPiece) -> bool {
    p.kind == QPieceKind::Bind && p.as_.is_empty() && prop_of(q, &p.text).is_some_and(|x| x.ty.kind == QType::Enum)
}

/// Every bind an enum property has without a suffix, in a hole's texts.
fn collect_enum_binds(q: &QryQuery, e: &QExpr, out: &mut Vec<QPiece>) {
    match e.kind {
        QExprKind::Str => out.extend(e.frag.iter().filter(|p| needs_column(q, p)).cloned()),
        QExprKind::Ternary => {
            collect_enum_binds(q, e.b2.as_deref().expect("an arm"), out);
            collect_enum_binds(q, e.c.as_deref().expect("an arm"), out);
        }
        QExprKind::Binary if e.text == "+" => {
            collect_enum_binds(q, e.a.as_deref().expect("an operand"), out);
            collect_enum_binds(q, e.b2.as_deref().expect("an operand"), out);
        }
        _ => {}
    }
}

/// A column a statement can name.
#[derive(Clone, Debug, Default)]
pub struct GCol {
    pub name: String,
    pub aff: Aff,
    pub key: bool,
    /// the database fills it
    pub has_default: bool,
    /// generated: read, never written
    pub readonly: bool,
    pub notnull: bool,
}

#[derive(Clone, Debug, Default)]
pub struct TableInfo {
    pub exists: bool,
    pub name: String,
    /// in the table's order, a virtual table's hidden ones left out
    pub cols: Vec<GCol>,
    /// the key's columns, in the key's order
    pub pk: Vec<String>,
    pub without_rowid: bool,
    /// one integer key, which the database fills
    pub rowid_alias: bool,
}

fn find_col<'t>(ti: &'t TableInfo, name: &str) -> Option<&'t GCol> {
    ti.cols.iter().find(|c| upper_of(&c.name) == upper_of(name))
}

fn col_names(ti: &TableInfo) -> Vec<String> {
    ti.cols.iter().map(|c| c.name.clone()).collect()
}

/// Whether `target` names the table's key or a whole unique index of it, as an ON CONFLICT
/// clause needs -- with the index's collation agreeing with the column's (dilc review
/// 2026-10-18, pass 2).
fn unique_target(h: &Db, ti: &TableInfo, target: &[String], why: Option<&mut String>) -> bool {
    let want: BTreeSet<String> = target.iter().map(|c| upper_of(c)).collect();
    let key: BTreeSet<String> = ti.pk.iter().map(|c| upper_of(c)).collect();
    let is_pk = !want.is_empty() && key == want;
    let mut indexes = Vec::new();
    each_row(h, &format!("PRAGMA index_list({})", quote_ident(&ti.name)), |st| {
        // seq, name, unique, origin, partial
        if st.column_int(2) != 0
            && st.column_int(4) == 0
            && let Some(n) = col_text(st, 1)
        {
            indexes.push(n);
        }
    });
    let mut why = why;
    let mut index_matched = false; // some index has exactly the target's columns
    for idx in &indexes {
        let mut cols = BTreeSet::new();
        let mut colls: Vec<(String, String)> = Vec::new(); // column -> index collation
        let mut expr = false;
        each_row(h, &format!("PRAGMA index_xinfo({})", quote_ident(idx)), |st| {
            // seqno, cid, name (NULL for an expression), desc, coll, key
            if st.column_int(5) == 0 {
                return; // rowid tail, not one of the index's own
            }
            match col_text(st, 2) {
                Some(n) => {
                    cols.insert(upper_of(&n));
                    let co = col_text(st, 4).map(|c| upper_of(&c)).unwrap_or_else(|| "BINARY".into());
                    colls.push((n, co));
                }
                None => expr = true,
            }
        });
        if expr || cols != want {
            continue;
        }
        index_matched = true;
        // Faithful only when the index's collation and the column's agree.
        let mut agree = true;
        for (col, icoll) in &colls {
            let Ok(meta) = h.table_column_metadata(None, &ti.name, col) else { continue };
            let cc = upper_of(if meta.coll_seq.is_empty() { "BINARY" } else { &meta.coll_seq });
            if cc != *icoll {
                agree = false;
                if let Some(w) = why.as_deref_mut() {
                    *w = format!(
                        "the unique index {idx} collates {col} {icoll} while the column compares {cc}, and the 3.22 rewrite's UPDATE uses the column's; declare the collation on the COLUMN, or target the PRIMARY KEY"
                    );
                }
            }
        }
        if agree {
            return true;
        }
    }
    // The key with no index of its own to collate differently: the rowid alias.
    is_pk && !index_matched
}

/// The template pieces of a fragment statement, being written.
struct PieceWriter {
    loc: Loc,
    out: QTemplate,
}

fn text_piece(s: &str, l: Loc) -> QTemplate {
    if s.is_empty() { Vec::new() } else { vec![QPiece { kind: QPieceKind::Text, loc: l, text: s.into(), ..QPiece::default() }] }
}

fn str_expr(frag: &QTemplate, raw: &str, l: Loc) -> QExprPtr {
    Rc::new(QExpr { kind: QExprKind::Str, loc: l, text: raw.into(), frag: frag.clone(), ..QExpr::default() })
}

fn name_expr(name: &str, l: Loc) -> QExprPtr {
    Rc::new(QExpr { kind: QExprKind::Name, loc: l, text: name.into(), ..QExpr::default() })
}

impl PieceWriter {
    fn text(&mut self, s: &str) {
        if s.is_empty() {
            return;
        }
        if let Some(last) = self.out.last_mut()
            && last.kind == QPieceKind::Text
        {
            last.text += s;
            return;
        }
        self.out.push(QPiece { kind: QPieceKind::Text, loc: self.loc, text: s.into(), ..QPiece::default() });
    }
    fn copy(&mut self, t: &QTemplate) {
        for p in t {
            if p.kind == QPieceKind::Text {
                self.text(&p.text);
            } else {
                self.out.push(p.clone());
            }
        }
    }
    fn bind(&mut self, next_id: &mut i32, prop: &str, l: Loc) {
        self.out.push(QPiece { kind: QPieceKind::Bind, loc: l, text: prop.into(), id: *next_id, ..QPiece::default() });
        *next_id += 1;
    }
    /// {{ cond ? yes : no }}
    #[allow(clippy::too_many_arguments)]
    fn hole(&mut self, next_id: &mut i32, cond: QExprPtr, yes: &QTemplate, yes_raw: &str, no: &QTemplate, no_raw: &str, l: Loc) {
        let t = QExpr { kind: QExprKind::Ternary, loc: l, a: Some(cond), b2: Some(str_expr(yes, yes_raw, l)), c: Some(str_expr(no, no_raw, l)), ..QExpr::default() };
        self.out.push(QPiece { kind: QPieceKind::Hole, loc: l, expr: Some(Rc::new(t)), id: *next_id, ..QPiece::default() });
        *next_id += 1;
    }
}

fn wrap(before: &str, mid: &QTemplate, after: &str, l: Loc) -> QTemplate {
    let mut t = text_piece(before, l);
    t.extend(mid.iter().cloned());
    if !after.is_empty() {
        t.push(text_piece(after, l).remove(0));
    }
    t
}

/// The member a column of the instance's row is read from: an explicit `map col ->
/// member`, else the column's own name (or its camelCase under `map natural camel`).
fn member_for(q: &QryQuery, col: &str) -> String {
    let mut camel = false;
    for m in &q.maps {
        if m.kind == QryMapKind::NaturalCamel {
            camel = true;
        }
        if m.kind == QryMapKind::Column && upper_of(&m.column) == upper_of(col) {
            return m.member.clone();
        }
    }
    if camel { qry_camel(col) } else { col.into() }
}

/// The SQL of one form of a column statement, from the columns it writes. Under --sqlite
/// android an upsert is 3.22's, which may be two statements: the UPDATE run first goes to
/// `update_first`.
fn column_sql(kind: QKind, ti: &TableInfo, used: &[&GenCol], conflict: &[String], update_first: &mut String) -> String {
    update_first.clear();
    let (mut values, mut keys, mut table_keys) = (Vec::new(), Vec::new(), Vec::new());
    for g in used {
        if g.key { &mut keys } else { &mut values }.push(g.column.clone());
        if g.table_key {
            table_keys.push(g.column.clone());
        }
    }
    match kind {
        QKind::Insert => sql_gen::insert_sql(&ti.name, &values),
        QKind::Upsert => {
            if qry_sqlite_is_android() {
                sql_gen::upsert_sql_322(&ti.name, &values, conflict, &table_keys, update_first)
            } else {
                sql_gen::upsert_sql(&ti.name, &values, conflict, &table_keys)
            }
        }
        QKind::Update => sql_gen::update_sql(&ti.name, &values, &keys),
        QKind::Delete => sql_gen::delete_sql(&ti.name, &keys),
        QKind::Select => String::new(),
    }
}

fn suffix_type_of(word: &str) -> Option<QColType> {
    Some(match word {
        "int" => QColType::Int,
        "real" => QColType::Real,
        "string" => QColType::String,
        "bool" => QColType::Bool,
        "bytes" => QColType::Bytes,
        _ => return None,
    })
}

/// What a hand-written upsert comes to under SQLite 3.22.
#[derive(Default)]
struct UpsertRewrite {
    /// the statement has an ON CONFLICT clause
    upsert: bool,
    /// why it has no faithful rewrite
    error: String,
    /// the statement the template becomes
    insert: String,
    /// the UPDATE run first (DO UPDATE)
    update_first: String,
    /// as written
    table: String,
    /// the conflict target, as SQLite reads it
    target: Vec<String>,
}

fn rewrite_upsert(sql: &str) -> UpsertRewrite {
    let mut out = UpsertRewrite::default();
    let t = rtokens(sql, 0, sql.len());
    let sb2 = sql.as_bytes();
    let is_w = |i: usize, w: &str| i < t.len() && t[i].k == RK::Word && t[i].up == w;
    let is_pc = |i: usize, p: u8| i < t.len() && t[i].k == RK::Punct && sb2[t[i].at] == p;
    let text = |a: usize, b: usize| if a < b { sql[t[a].at..t[b - 1].at + t[b - 1].len].to_string() } else { String::new() };
    let close_of = |open: usize| {
        let mut d = 0;
        for i in open..t.len() {
            if is_pc(i, b'(') {
                d += 1;
            } else if is_pc(i, b')') {
                d -= 1;
                if d == 0 {
                    return i;
                }
            }
        }
        t.len()
    };
    // Items of a list between t[a] and t[b] at depth 0: [first, past) pairs.
    let split = |a: usize, b: usize| {
        let mut items = Vec::new();
        let mut d = 0;
        let mut start = a;
        for i in a..b {
            if is_pc(i, b'(') {
                d += 1;
            } else if is_pc(i, b')') {
                d -= 1;
            } else if d == 0 && is_pc(i, b',') {
                items.push((start, i));
                start = i + 1;
            }
        }
        items.push((start, b));
        items
    };
    // ON CONFLICT, at depth 0.
    let mut on = t.len();
    {
        let mut d = 0;
        for i in 0..t.len().saturating_sub(1) {
            if is_pc(i, b'(') {
                d += 1;
            } else if is_pc(i, b')') {
                d -= 1;
            } else if d == 0 && is_w(i, "ON") && is_w(i + 1, "CONFLICT") {
                on = i;
                break;
            }
        }
    }
    if on == t.len() || !(is_w(0, "INSERT") || is_w(0, "WITH")) {
        return out;
    }
    out.upsert = true;
    macro_rules! fail {
        ($why:expr) => {{
            out.error = $why.into();
            return out;
        }};
    }
    if is_w(0, "WITH") {
        fail!("a WITH clause before it");
    }
    let mut i = 1;
    if is_w(i, "OR") {
        fail!("INSERT OR ... together with ON CONFLICT");
    }
    if !is_w(i, "INTO") {
        fail!("not INSERT INTO");
    }
    i += 1;
    let tab = i;
    while i < t.len() && !is_pc(i, b'(') && !is_w(i, "VALUES") && !is_w(i, "SELECT") && !is_w(i, "DEFAULT") && !is_w(i, "AS") {
        i += 1;
    }
    if is_w(i, "AS") {
        fail!("an alias on the table");
    }
    out.table = text(tab, i);
    if out.table.is_empty() || !is_pc(i, b'(') {
        fail!("no column list (INSERT INTO t (a, b) VALUES (...) is what has a rewrite)");
    }
    let (cols_open, cols_close) = (i, close_of(i));
    let mut cols: Vec<String> = Vec::new();
    for (a, b) in split(cols_open + 1, cols_close) {
        if b != a + 1 || (t[a].k != RK::Word && t[a].k != RK::Name) {
            fail!("a column list that is not plain names");
        }
        cols.push(t[a].name.clone());
    }
    i = cols_close + 1;
    if !is_w(i, "VALUES") {
        fail!("INSERT ... SELECT or DEFAULT VALUES (only one VALUES row has a rewrite)");
    }
    i += 1;
    if !is_pc(i, b'(') {
        fail!("VALUES without a row");
    }
    let vals_close = close_of(i);
    let vals: Vec<String> = split(i + 1, vals_close).into_iter().map(|(a, b)| text(a, b)).collect();
    if vals.len() != cols.len() {
        fail!("VALUES that do not match the column list");
    }
    if vals_close + 1 != on {
        fail!("more than one VALUES row");
    }
    let col_index = |name: &str| cols.iter().position(|c| upper_of(c) == upper_of(name));
    // A span with every excluded.c written as (c's value).
    let mut bad = String::new();
    let mut excluded = |a: usize, b: usize| -> String {
        let mut o = String::new();
        let mut pos = if a < b { t[a].at } else { 0 };
        let mut k = a;
        while k < b {
            if is_w(k, "EXCLUDED") && is_pc(k + 1, b'.') && k + 2 < b && (t[k + 2].k == RK::Word || t[k + 2].k == RK::Name) {
                let ci = col_index(&t[k + 2].name);
                if ci.is_none() {
                    bad = format!("excluded.{}, a column the INSERT does not write", t[k + 2].name);
                }
                o += &sql[pos..t[k].at];
                o += &format!("({})", ci.map_or("NULL".to_string(), |c| vals[c].clone()));
                pos = t[k + 2].at + t[k + 2].len;
                k += 3;
                continue;
            }
            k += 1;
        }
        if a < b {
            o += &sql[pos..t[b - 1].at + t[b - 1].len];
        }
        o
    };
    i = on + 2;
    if !is_pc(i, b'(') {
        fail!("ON CONFLICT with no target (name the unique columns: ON CONFLICT (a, b))");
    }
    let tgt_close = close_of(i);
    let mut where_target = String::new();
    for (a, b) in split(i + 1, tgt_close) {
        if b != a + 1 || (t[a].k != RK::Word && t[a].k != RK::Name) {
            fail!("a conflict target that is not plain column names");
        }
        let name = t[a].name.clone();
        let Some(ci) = col_index(&name) else {
            fail!(format!("the conflict target's {name} is not a column the INSERT writes"));
        };
        out.target.push(name);
        if !where_target.is_empty() {
            where_target += " AND ";
        }
        where_target += &format!("{} = ({})", text(a, b), vals[ci]);
    }
    i = tgt_close + 1;
    if is_w(i, "WHERE") {
        fail!("a conflict target with WHERE (a partial index)");
    }
    if !is_w(i, "DO") {
        fail!("no DO after the conflict target");
    }
    i += 1;
    let mut end = t.len();
    while end > 0 && is_pc(end - 1, b';') {
        end -= 1;
    }
    if (i..end).any(|k| is_w(k, "RETURNING")) {
        fail!("RETURNING, which SQLite 3.22 does not have either");
    }
    let all_cols = text(cols_open + 1, cols_close);
    if is_w(i, "NOTHING") && i + 1 == end {
        out.insert = format!(
            "INSERT INTO {} ({all_cols}) SELECT {} WHERE NOT EXISTS (SELECT 1 FROM {} WHERE {where_target})",
            out.table,
            vals.join(", "),
            out.table
        );
        return out;
    }
    if !is_w(i, "UPDATE") || !is_w(i + 1, "SET") {
        fail!("neither DO NOTHING nor DO UPDATE SET");
    }
    i += 2;
    let mut set_end = i;
    {
        let mut d = 0;
        while set_end < end && !(d == 0 && is_w(set_end, "WHERE")) {
            if is_pc(set_end, b'(') {
                d += 1;
            } else if is_pc(set_end, b')') {
                d -= 1;
            }
            set_end += 1;
        }
    }
    if set_end < end {
        fail!("DO UPDATE ... WHERE (the row it leaves alone would be inserted instead)");
    }
    let mut sets = String::new();
    for (a, b) in split(i, set_end) {
        if b < a + 3 || !is_pc(a + 1, b'=') || (t[a].k != RK::Word && t[a].k != RK::Name) {
            fail!("a SET item that is not `column = value`");
        }
        if !sets.is_empty() {
            sets += ", ";
        }
        sets += &format!("{} = {}", text(a, a + 1), excluded(a + 2, b));
    }
    if !bad.is_empty() {
        fail!(bad);
    }
    out.insert = sql[..t[on].at].trim_end_matches(|c: char| c_space(c)).to_string();
    out.update_first = format!("UPDATE {} SET {sets} WHERE {where_target}", out.table);
    out
}

/// The template of `sql`, which uses the template's own binds as ?1..?n: the first ?k is
/// bind piece k again, a later ?k stays text. False when the marks are not 1..n in
/// first-use order.
fn retemplate(q: &mut QryQuery, sql: &str) -> bool {
    let binds: Vec<QPiece> = q.tmpl.iter().filter(|p| p.kind == QPieceKind::Bind).cloned().collect();
    let first_loc = q.tmpl.first().map_or(q.loc, |p| p.loc);
    let mut out: QTemplate = Vec::new();
    let add_text = |out: &mut QTemplate, s: &str| {
        if s.is_empty() {
            return;
        }
        if let Some(last) = out.last_mut()
            && last.kind == QPieceKind::Text
        {
            last.text += s;
            return;
        }
        out.push(QPiece { kind: QPieceKind::Text, text: s.into(), loc: first_loc, ..QPiece::default() });
    };
    let (mut next, mut pos) = (1usize, 0usize);
    for tk in rtokens(sql, 0, sql.len()) {
        if tk.k != RK::Param || sql.as_bytes()[tk.at] != b'?' {
            continue;
        }
        let n = atoi(&sql[tk.at + 1..]) as usize;
        add_text(&mut out, &sql[pos..tk.at]);
        pos = tk.at + tk.len;
        if n == next && n <= binds.len() {
            out.push(binds[n - 1].clone());
            next += 1;
        } else if n >= 1 && n < next {
            add_text(&mut out, &sql[tk.at..tk.at + tk.len]);
        } else {
            return false;
        }
    }
    add_text(&mut out, &sql[pos..]);
    if next != binds.len() + 1 {
        return false;
    }
    q.tmpl = out;
    true
}

/// Where in the .qry the text SQLite's message names is: `near "X"`, or the name after the
/// last ": ". The query's own line when it cannot be found.
fn sql_error_loc(r: &Rendered, msg: &str, fallback: Loc) -> Loc {
    let word = if let Some(near) = msg.find("near \"") {
        match msg[near + 6..].find('"') {
            Some(end) => msg[near + 6..near + 6 + end].to_string(),
            None => String::new(),
        }
    } else {
        msg.rfind(": ").map_or(String::new(), |c| msg[c + 2..].to_string())
    };
    if word.is_empty() {
        return fallback;
    }
    // The word on its own, not inside a longer name.
    let s = r.sql.as_bytes();
    let wb = word.as_bytes();
    let word_char = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let mut at = None;
    let mut from = 0;
    while let Some(f) = r.sql[from..].find(&word).map(|x| x + from) {
        let alnum_before = f > 0 && word_char(s[f - 1]);
        let after = f + wb.len();
        let alnum_after = after < s.len() && word_char(s[after]);
        if !((wb[0].is_ascii_alphanumeric() && alnum_before) || (wb[wb.len() - 1].is_ascii_alphanumeric() && alnum_after)) {
            at = Some(f);
            break;
        }
        from = f + 1;
        while from < s.len() && !r.sql.is_char_boundary(from) {
            from += 1;
        }
    }
    let Some(at) = at else { return fallback };
    for (start, p) in r.texts.iter().rev() {
        if *start > at || at >= start + p.text.len() {
            continue;
        }
        if p.loc.line <= 0 {
            return fallback;
        }
        let mut l = p.loc;
        for &c in &s[*start..at] {
            if c == b'\n' {
                l.line += 1;
                l.col = 1;
            } else {
                l.col += 1;
            }
        }
        return l;
    }
    fallback
}

/// A `*`, or an INSERT with no column list, on a table whose columns an old file and a
/// fresh one order differently.
fn order_guard(toks: &[STok], s: &SchemaDb, say: &mut dyn FnMut(String)) {
    let named: BTreeSet<String> = tables_of(toks).into_iter().filter(|t| s.order_differs.contains(&upper_of(&t.name))).map(|t| t.name).collect();
    if named.is_empty() {
        return;
    }
    let list: Vec<String> = named.into_iter().collect();
    let why = format!(
        " on {}, whose columns an old file (the migrations add them at the end) and a fresh one (the Baseline) order differently: name the columns",
        list.join(", ")
    );
    if has_star_item(toks) {
        say(format!("the statement takes `*`{why}"));
    }
    for i in 1..toks.len() {
        if !is_kw(&toks[i], "INTO") {
            continue;
        }
        let mut j = i + 1;
        let mut name_at = j; // the table's own name: after `main.`
        if j < toks.len() && toks[j].k == SK::Ident {
            name_at = j;
            j += 1;
        }
        if j + 1 < toks.len() && is_p(&toks[j], ".") && toks[j + 1].k == SK::Ident {
            name_at = j + 1;
            j += 2;
        }
        if j < toks.len() && is_kw(&toks[j], "AS") && j + 1 < toks.len() {
            j += 2;
        }
        // INSERT INTO t DEFAULT VALUES is order-safe (dilc review pass 2).
        if j + 1 < toks.len() && is_kw(&toks[j], "DEFAULT") && is_kw(&toks[j + 1], "VALUES") {
            continue;
        }
        if j < toks.len() && !is_p(&toks[j], "(") && name_at < toks.len() && s.order_differs.contains(&upper_of(&toks[name_at].text)) {
            say(format!("the INSERT has no column list{why}"));
        }
    }
}

impl Checker<'_> {
    fn enums(&self) -> Vec<QryEnum> {
        self.f.enums.clone()
    }

    pub fn check_query(&mut self, q: &mut QryQuery) {
        let r = q.db.expect("a database");
        if !self.schema_for(r, false) {
            // A context Database's failure: said here, once (dilc review 2026-10-19).
            let own = matches!(r, QryDbRef::Own(_));
            if !own && self.said_broken.insert(r) {
                let db = self.database(r);
                let file = if db.file.is_empty() { "another .qry".to_string() } else { db.file.clone() };
                let m = format!("{} runs against the Database {} of {file}, whose schema does not build (its own file says why), so it cannot be checked", q.name, db.id);
                self.d.error(if q.database.set { q.database.loc } else { q.loc }, m);
            }
            return;
        }
        let s = self.schemas.remove(&r).expect("built");
        if q.kind.set {
            if !self.generate(q, &s) {
                self.schemas.insert(r, s);
                return;
            }
            if q.plan.column_mode {
                // No template: the plan is all there is -- and, with `returning`, the rows.
                if q.returning.set {
                    self.resolve_rows(q, &s);
                }
                self.schemas.insert(r, s);
                return;
            }
        }
        self.check_forms(q, &s);
        self.resolve_rows(q, &s);
        self.schemas.insert(r, s);
    }

    /// What the schema, the description and the source together say of a table.
    fn table_info(&mut self, q: &QryQuery, s: &SchemaDb, table: &str) -> TableInfo {
        let mut ti = TableInfo::default();
        let have = s.columns(table);
        if have.is_empty() {
            return ti;
        }
        ti.exists = true;
        ti.name = table.into();
        let r = q.db.expect("a database");
        let db = self.database(r).clone();
        let dt = db.tables.iter().rposition(|t| upper_of(&t.name) == upper_of(table));
        let src = dt.and_then(|i| self.source_cols.get(&(r, i)).cloned());
        let src_db = src.as_ref().and_then(|x| self.sources.get(&x.source)).and_then(|x| x.db.as_ref());
        ti.without_rowid = !has_rowid(src_db.unwrap_or(s.db()), table);
        let mut keyed: Vec<(i32, String)> = Vec::new();
        let mut key_decl = String::new();
        for (i, c) in have.iter().enumerate() {
            if c.hidden == 1 {
                continue;
            }
            let mut g = GCol { name: c.name.clone(), aff: c.aff, key: c.pk, has_default: c.has_dflt, readonly: c.hidden == 2 || c.hidden == 3, notnull: c.notnull };
            let mut pos = c.pk_pos;
            let mut decl = c.decl.clone();
            if let Some(dt) = dt {
                for dc in db.tables[dt].columns.iter().filter(|dc| upper_of(&dc.name) == upper_of(&c.name)) {
                    g.key = g.key || dc.key;
                    g.has_default = g.has_default || dc.has_default;
                    g.readonly = g.readonly || dc.readonly;
                }
            }
            if let Some(src) = &src {
                for sc in src.cols.iter().filter(|sc| upper_of(&sc.name) == upper_of(&c.name)) {
                    g.key = g.key || sc.pk;
                    g.has_default = g.has_default || sc.has_dflt;
                    g.notnull = g.notnull || sc.notnull; // the description carries none
                    g.readonly = g.readonly || sc.hidden == 2 || sc.hidden == 3;
                    if sc.pk_pos != 0 {
                        pos = sc.pk_pos;
                    }
                    decl = sc.decl.clone();
                }
            }
            if g.key {
                keyed.push((if pos != 0 { pos } else { 1000 + i as i32 }, g.name.clone()));
                key_decl = decl;
            }
            ti.cols.push(g);
        }
        keyed.sort_by_key(|k| k.0);
        ti.pk = keyed.into_iter().map(|k| k.1).collect();
        // A table's one INTEGER PRIMARY KEY is its rowid: the database fills it.
        if ti.pk.len() == 1 && !ti.without_rowid && upper_of(&key_decl) == "INTEGER" {
            ti.rowid_alias = true;
            for g in ti.cols.iter_mut().filter(|g| g.key) {
                g.has_default = true;
            }
        }
        ti
    }

    /// A `limit:` / `offset:` value as the pieces after its keyword.
    fn write_limit(&mut self, w: &mut PieceWriter, q: &QryQuery, l: &QOpt<QryLimit>, kw: &str, fallback: &str) {
        let kwt = format!(" {kw} ");
        if !l.v.is_prop {
            w.text(&format!("{kwt}{}", l.v.value));
            return;
        }
        if prop_of(q, &l.v.prop).is_some_and(|p| p.omit) {
            let mut yes = text_piece(&kwt, l.loc);
            yes.push(QPiece { kind: QPieceKind::Bind, loc: l.loc, text: l.v.prop.clone(), id: self.f.next_id, ..QPiece::default() });
            self.f.next_id += 1;
            w.hole(&mut self.f.next_id, name_expr(&l.v.prop, l.loc), &yes, &format!("{kwt}{{{}}}", l.v.prop), &text_piece(fallback, l.loc), fallback, l.loc);
            return;
        }
        w.text(&kwt);
        w.bind(&mut self.f.next_id, &l.v.prop, l.loc);
    }

    /// ` WHERE (a) AND (b) {{ ... }}`.
    fn write_where(&mut self, w: &mut PieceWriter, q: &QryQuery, ti: Option<&TableInfo>) {
        // An update or delete given a row and no `where`: the row's key finds it.
        let kind = if q.kind.set { QKind::from_i32(q.kind.v) } else { QKind::Select };
        if let Some(ti) = ti
            && q.instance.set
            && q.wheres.is_empty()
            && !q.where_all
            && (kind == QKind::Update || kind == QKind::Delete)
        {
            if ti.pk.is_empty() {
                self.d.error(q.kind.loc, format!("a generated {} given a row and no `where` finds it by the table's key, and {} has none; say `where` lines", qkind_name(kind), ti.name));
                return;
            }
            w.text(" WHERE ");
            for (i, k) in ti.pk.iter().enumerate() {
                if i > 0 {
                    w.text(" AND ");
                }
                w.text(&format!("{} = ", sql_gen::quote(k)));
                w.bind(&mut self.f.next_id, &format!("{}.{}", q.row_name(), member_for(q, k)), q.kind.loc);
            }
            return;
        }
        let always: Vec<&QryClause> = q.wheres.iter().filter(|c| c.when.is_none()).collect();
        let cond: Vec<&QryClause> = q.wheres.iter().filter(|c| c.when.is_some()).collect();
        if !always.is_empty() {
            w.text(" WHERE ");
            for (i, c) in always.iter().enumerate() {
                if i > 0 {
                    w.text(" AND ");
                }
                w.text("(");
                w.copy(&c.frag);
                w.text(")");
            }
        } else if !cond.is_empty() {
            w.text(" WHERE 1");
        }
        for c in cond {
            w.hole(&mut self.f.next_id, c.when.clone().expect("a when"), &wrap(" AND (", &c.frag, ")", c.loc), &format!(" AND ({})", c.text), &Vec::new(), "", c.loc);
        }
    }

    /// ` RETURNING "id", "created_at"`, or "" when the block says none.
    fn returning_clause(&mut self, q: &QryQuery, ti: &TableInfo) -> String {
        if !q.returning.set {
            return String::new();
        }
        let mut s = String::new();
        for n in &q.returning_cols {
            let c = if n == "*" { None } else { find_col(ti, n) };
            if n != "*" && c.is_none() {
                self.d.error(q.returning.loc, format!("`returning \"{}\"`: table {} has no column called {n}{}", q.returning.v, ti.name, did_you_mean(n, &col_names(ti))));
                return String::new();
            }
            s += if s.is_empty() { " RETURNING " } else { ", " };
            s += &c.map_or("*".to_string(), |c| sql_gen::quote(&c.name));
        }
        s
    }

    /// The statement a fragment kind comes to, written into `q.tmpl`.
    fn generate_fragment(&mut self, q: &mut QryQuery, ti: &TableInfo) -> bool {
        let kind = QKind::from_i32(q.kind.v);
        let mut w = PieceWriter { loc: q.kind.loc, out: Vec::new() };
        if kind == QKind::Select {
            let cols: Vec<String> = ti.cols.iter().map(|c| sql_gen::quote(&c.name)).collect();
            w.text(&format!("SELECT {} FROM {}", cols.join(", "), sql_gen::quote(&ti.name)));
            self.write_where(&mut w, q, Some(ti));
            if q.order.set {
                w.text(" ORDER BY ");
                w.copy(&q.order_tmpl);
            }
            let r = QReturns::from_i32(q.returns.v);
            if q.limit.set {
                let lim = q.limit.clone();
                self.write_limit(&mut w, q, &lim, "LIMIT", if q.offset.set { " LIMIT -1" } else { "" });
            } else if q.offset.set {
                w.text(" LIMIT -1");
            } else if r == QReturns::One || r == QReturns::Exists {
                w.text(" LIMIT 1");
            }
            if q.offset.set {
                let off = q.offset.clone();
                self.write_limit(&mut w, q, &off, "OFFSET", "");
            }
        } else if kind == QKind::Update || kind == QKind::Delete {
            if kind == QKind::Update {
                w.text(&format!("UPDATE {} SET ", sql_gen::quote(&ti.name)));
                for (i, s) in q.sets.iter().enumerate() {
                    if i > 0 {
                        w.text(", ");
                    }
                    w.copy(&s.frag);
                }
            } else {
                w.text(&format!("DELETE FROM {}", sql_gen::quote(&ti.name)));
            }
            if !q.limit.set {
                self.write_where(&mut w, q, Some(ti));
            } else {
                // The rows are picked by a sub-select, on the rowid (or the key of a WITHOUT
                // ROWID table).
                let mut key = "rowid".to_string();
                if ti.without_rowid {
                    if ti.pk.len() != 1 {
                        let what = if ti.pk.is_empty() { "no key" } else { "a key of several columns" };
                        self.d.error(
                            q.limit.loc,
                            format!("`limit:` on a {} of table {}, which is WITHOUT ROWID and has {what}, has no row to pick by; use `where` instead", qkind_name(kind), ti.name),
                        );
                        return false;
                    }
                    key = sql_gen::quote(&ti.pk[0]);
                }
                w.text(&format!(" WHERE {key} IN (SELECT {key} FROM {}", sql_gen::quote(&ti.name)));
                self.write_where(&mut w, q, Some(ti));
                if q.order.set {
                    w.text(" ORDER BY ");
                    w.copy(&q.order_tmpl);
                }
                let lim = q.limit.clone();
                self.write_limit(&mut w, q, &lim, "LIMIT", "");
                w.text(")");
                q.plan.limit_form = true;
            }
            let ret = self.returning_clause(q, ti);
            if !ret.is_empty() {
                w.text(&ret);
            }
        }
        q.tmpl = w.out;
        let before = self.d.items().len();
        let enums = self.enums();
        qry_check_template(q, &enums, self.d);
        self.d.items().len() == before
    }

    fn enum_literal_ok(&mut self, mp: &QryMap) -> bool {
        if !mp.has_on_null || mp.on_null.kind != QType::Enum {
            return true;
        }
        let e = self.f.enums.iter().rev().find(|x| x.name == mp.on_null_enum);
        let ok = e.is_some_and(|e| e.values.iter().any(|v| v.name == mp.on_null.text));
        if !ok {
            let why = if e.is_some() { format!("{} has no such value", mp.on_null_enum) } else { format!("there is no enum called {}", mp.on_null_enum) };
            self.d.error(mp.loc, format!("`on null {}.{}`: {why}", mp.on_null_enum, mp.on_null.text));
        }
        ok
    }

    fn generate_columns(&mut self, q: &mut QryQuery, ti: &TableInfo, s: &SchemaDb) -> bool {
        let kind = QKind::from_i32(q.kind.v);
        let inst = q.instance.set;
        let at = q.kind.loc;
        let what = format!("a generated {}", qkind_name(kind));
        let errors_before = self.d.items().len();
        // How the map lines read: `map natural` (nothing at all means natural), and the
        // explicit ones.
        let (mut natural, mut camel) = (q.maps.is_empty(), false);
        let mut explicit_maps: Vec<QryMap> = Vec::new();
        for m in &q.maps {
            match m.kind {
                QryMapKind::Natural => natural = true,
                QryMapKind::NaturalCamel => {
                    natural = true;
                    camel = true;
                }
                QryMapKind::Column => explicit_maps.push(m.clone()),
            }
        }
        let mut explicit_of: BTreeMap<String, QryMap> = BTreeMap::new(); // upper column -> its line
        for m in &explicit_maps {
            let Some(c) = find_col(ti, &m.column) else {
                self.d.error(m.loc, format!("`map {} -> {}`: table {} has no column called {}{}", m.column, m.member, ti.name, m.column, did_you_mean(&m.column, &col_names(ti))));
                continue;
            };
            if c.readonly {
                self.d.error(m.loc, format!("`map {} -> {}`: {} is a generated column, which is read and never written", m.column, m.member, c.name));
                continue;
            }
            if !inst && prop_of(q, &m.member).is_none() {
                let names: Vec<String> = q.props.iter().map(|p| p.name.clone()).collect();
                self.d.error(
                    m.loc,
                    format!("`map {} -> {}`: {} has no property called {} to take the value from{}", m.column, m.member, q.name, m.member, did_you_mean(&m.member, &names)),
                );
                continue;
            }
            self.enum_literal_ok(m);
            if let Some(other) = explicit_of.get(&upper_of(&c.name))
                && other.member != m.member
            {
                self.d.error(
                    m.loc,
                    format!("the column {} is mapped to {} (line {}) and to {}: a column that is written takes its value from one", c.name, other.member, other.loc.line, m.member),
                );
                continue;
            }
            explicit_of.insert(upper_of(&c.name), m.clone());
        }
        // Which columns say which row (an update or a delete).
        let by_key = kind == QKind::Update || kind == QKind::Delete;
        if by_key && ti.pk.is_empty() {
            self.d.error(
                at,
                format!("{what} with no `where` finds its row by the table's key, and {} has none (a `key` on a column, or a PRIMARY KEY); say `where` lines, or `where all`", ti.name),
            );
            return false;
        }
        let mut cols: Vec<GenCol> = Vec::new();
        for c in &ti.cols {
            if c.readonly {
                continue;
            }
            let mut g = GenCol { loc: at, column: c.name.clone(), key: by_key && c.key, table_key: c.key, ..GenCol::default() };
            if kind == QKind::Delete && !g.key {
                continue; // a delete writes nothing: only the key says which row
            }
            if let Some(m) = explicit_of.get(&upper_of(&c.name)) {
                g.member = m.member.clone();
                g.loc = m.loc;
                g.has_on_null = m.has_on_null;
                g.on_null = m.on_null.clone();
                g.on_null_enum = m.on_null_enum.clone();
                g.via = m.via.clone();
            } else if natural {
                g.member = if camel { qry_camel(&c.name) } else { c.name.clone() };
                if inst {
                    g.natural = true;
                } else if prop_of(q, &g.member).is_none() {
                    if g.key {
                        self.d.error(
                            at,
                            format!("{what} finds its row by {}, the table's key, and has no property called {} for it (or a `map {} -> ...` line)", c.name, g.member, c.name),
                        );
                        return false;
                    }
                    continue; // no property for it: the database fills it
                }
            } else {
                if g.key {
                    self.d.error(at, format!("{what} finds its row by {}, the table's key, and the `map` lines pair no property with it", c.name));
                    return false;
                }
                continue;
            }
            if g.key && inst {
                g.natural = false; // the row has to be found: the member must exist
            }
            g.text_enum = c.aff == Aff::Text;
            if (kind == QKind::Insert || kind == QKind::Upsert) && c.has_default {
                g.omit = true;
                g.writeback = c.key && ti.rowid_alias;
            }
            cols.push(g);
        }
        if self.d.items().len() != errors_before {
            return false;
        }
        // The key columns of an update or delete that no member or property feeds.
        if by_key {
            if !cols.iter().any(|g| g.key) {
                let more = if ti.pk.len() > 1 { ", ..." } else { "" };
                self.d.error(at, format!("{what} finds its row by the table's key ({}{more}), and nothing pairs with it", ti.pk[0]));
                return false;
            }
            for k in &ti.pk {
                if !cols.iter().any(|g| g.key && upper_of(&g.column) == upper_of(k)) {
                    let from = if inst { "member" } else { "property" };
                    self.d.error(at, format!("{what} finds its row by the whole key of {}, and {k} has no {from} to take it from", ti.name));
                    return false;
                }
            }
        }
        // Nothing to write?
        let writes = cols.iter().filter(|g| !g.key).count();
        if !inst && kind == QKind::Update && writes == 0 {
            self.d.error(at, format!("a generated update sets what its properties hold, and none of {}'s properties pairs with a column of {} that is not the key", q.name, ti.name));
            return false;
        }
        if !inst && kind != QKind::Delete && cols.is_empty() {
            self.d.error(at, format!("{}'s properties pair with no column of {} (a property is paired with the column of its name, or by a `map` line)", q.name, ti.name));
            return false;
        }
        // An upsert's conflict target.
        let mut conflict: Vec<String> = Vec::new();
        if kind == QKind::Upsert {
            if q.conflict.set {
                for n in &q.conflict_cols {
                    let Some(c) = find_col(ti, n) else {
                        self.d.error(q.conflict.loc, format!("`conflict: \"{}\"`: table {} has no column called {n}{}", q.conflict.v, ti.name, did_you_mean(n, &col_names(ti))));
                        return false;
                    };
                    conflict.push(c.name.clone());
                }
            } else {
                conflict = ti.pk.clone();
            }
            if conflict.is_empty() {
                self.d.error(at, format!("an upsert needs the columns a conflict is looked for on: `conflict: \"a, b\"`, or a table with a key ({} has none)", ti.name));
                return false;
            }
            // A target column with a database DEFAULT that a form may leave out (dilc review
            // pass 2, 2026-10-18).
            if qry_sqlite_is_android() {
                for k in &conflict {
                    let written = cols.iter().rev().find(|g| upper_of(&g.column) == upper_of(k));
                    if written.is_some_and(|w| !w.omit) {
                        continue;
                    }
                    let mut defaulted = false; // a DEFAULT, and not DEFAULT NULL
                    each_row(s.db(), &format!("PRAGMA table_info({})", quote_ident(&ti.name)), |st| {
                        if upper_of(&text_at(st, 1)) == upper_of(k) && st.column_type(4) != SQLITE_NULL && upper_of(&text_at(st, 4)) != "NULL" {
                            defaulted = true;
                        }
                    });
                    if !defaulted {
                        continue;
                    }
                    self.d.error(
                        at,
                        format!(
                            "{}: the conflict target {}.{k} has a DEFAULT, and this upsert may leave the column out -- under SQLite 3.22 (Android 9's, for an app built `SQLITE system`) the rewrite cannot match a defaulted conflict target the statement does not write; write the column, or drop its DEFAULT",
                            q.name, ti.name
                        ),
                    );
                    return false;
                }
            }
        }
        // A NOT NULL column with no default that nothing pairs with.
        if kind == QKind::Insert || kind == QKind::Upsert {
            for c in &ti.cols {
                if !c.notnull || c.has_default || c.readonly || (c.key && ti.rowid_alias) {
                    continue;
                }
                if c.key && self.d.items().len() != errors_before {
                    continue;
                }
                if !cols.iter().any(|g| upper_of(&g.column) == upper_of(&c.name)) {
                    self.d.warn(
                        at,
                        format!("{}: {}.{} is NOT NULL with no default, and this {} writes nothing into it, so it can only fail; give it a property or a `map` line", q.name, ti.name, c.name, qkind_name(kind)),
                    );
                }
            }
        }
        q.plan.column_mode = true;
        q.plan.table = ti.name.clone();
        q.plan.cols = cols.clone();
        q.plan.conflict = conflict.clone();

        // ---- the forms the statement can come to, prepared ----
        let omittable: Vec<usize> = (0..cols.len()).filter(|&i| cols[i].omit).collect();
        if q.unchecked {
            return true;
        }
        let mut forms: Vec<BTreeSet<usize>> = vec![BTreeSet::new()];
        if !omittable.is_empty() {
            forms.push(omittable.iter().copied().collect());
            if omittable.len() > 1 {
                for &i in &omittable {
                    forms.push([i].into_iter().collect());
                }
            }
        }
        let mut said: BTreeSet<String> = BTreeSet::new();
        for left_out in &forms {
            let used: Vec<&GenCol> = (0..cols.len()).filter(|i| !left_out.contains(i)).map(|i| &cols[i]).collect();
            let mut first = String::new();
            let mut sql = column_sql(kind, ti, &used, &conflict, &mut first);
            if !sql.is_empty() {
                sql += &self.returning_clause(q, ti); // `returning`
            }
            if sql.is_empty() {
                if said.insert("empty".into()) {
                    self.d.error(at, format!("{what} has nothing to set: every column it would write is the table's key or is left out"));
                }
                continue;
            }
            if kind == QKind::Upsert && qry_sqlite_is_android() && !unique_target(s.db(), ti, &conflict, None) && said.insert("target".into()) {
                self.d.error(
                    at,
                    format!(
                        "{}: the conflict target ({}) is not the table's PRIMARY KEY or a unique index of it\n    (an upsert's conflict target has to be one: say `conflict: \"...\"`)",
                        q.name,
                        conflict.join(", ")
                    ),
                );
            }
            // A 3.22 upsert's UPDATE first, when it has one; then the statement.
            for (pi, one) in [&first, &sql].into_iter().enumerate() {
                if one.is_empty() {
                    continue;
                }
                q.checked.variants.push(one.clone());
                let prepared = s.db().prepare(&sb(one));
                let ok = prepared.is_ok();
                // What `returning` hands back, from the fullest form.
                if let Ok(Some(st)) = &prepared
                    && q.returning.set
                    && pi == 1
                    && !q.checked.has_columns
                {
                    let cols = self.result_columns(q, s, st, false);
                    q.checked.columns = cols;
                    q.checked.has_columns = true;
                    // `returning "*"` reads by name (dilc review 2026-10-19).
                    if q.returning_cols.iter().any(|c| c == "*") {
                        q.checked.has_star = true;
                    }
                }
                drop(prepared);
                if !ok {
                    let msg = sql_error(s.db());
                    if said.insert(msg.clone()) {
                        let tail = if kind == QKind::Upsert && msg.contains("ON CONFLICT") {
                            "\n    (an upsert's conflict target has to be a PRIMARY KEY or a unique index of the table: say `conflict: \"...\"`)"
                        } else {
                            ""
                        };
                        self.d.error(at, format!("{}: SQLite says: {msg}\n    the statement: {one}{tail}", q.name));
                    }
                }
                // With a Baseline the statement runs on an old file's schema too (dilc
                // review pass 2, 2026-10-18).
                if let Some(chain) = &s.chain {
                    if chain.db().prepare(&sb(one)).is_err() {
                        let msg = format!("on a file the migrations brought up from an older version, SQLite says: {}", sql_error(chain.db()));
                        if said.insert(msg.clone()) {
                            self.d.error(at, format!("{}: {msg}\n    the statement: {one}", q.name));
                        }
                    }
                    if !s.order_differs.is_empty() {
                        let name = q.name.clone();
                        let d = &mut *self.d;
                        let mut say = |msg: String| {
                            if said.insert(msg.clone()) {
                                d.error(at, format!("{name}: {msg}\n    the statement: {one}"));
                            }
                        };
                        order_guard(&sql_tokens(one), s, &mut say);
                    }
                }
            }
        }
        q.checked.ran = self.d.items().len() == errors_before;
        self.d.items().len() == errors_before
    }

    /// Writes what a `kind:` comes to: a template (a fragment statement) or a plan (a
    /// column statement). False after an error.
    fn generate(&mut self, q: &mut QryQuery, s: &SchemaDb) -> bool {
        let table = q.table.v.clone();
        let ti = self.table_info(q, s, &table);
        if !ti.exists {
            let mut names: Vec<String> = s.migrated.iter().cloned().collect();
            let db = self.database(q.db.expect("a database")).clone();
            names.extend(db.tables.iter().map(|t| t.name.clone()));
            self.d.error(
                if q.table.set { q.table.loc } else { q.kind.loc },
                format!("the table {table} is neither created by a migration nor described in the Database {}{}", db.id, did_you_mean(&table, &names)),
            );
            return false;
        }
        let kind = QKind::from_i32(q.kind.v);
        let frag = kind == QKind::Select || !q.wheres.is_empty() || !q.sets.is_empty() || q.where_all || q.limit.set || q.order.set;
        if frag { self.generate_fragment(q, &ti) } else { self.generate_columns(q, &ti, s) }
    }

    // ---- result columns and the mapping ----

    /// The type of the column behind a result column, from what the schema says about the
    /// table it came out of.
    fn origin_type(&mut self, q: &QryQuery, s: &SchemaDb, table: &str, column: &str) -> Option<(QColType, bool)> {
        let r = q.db.expect("a database");
        let db = self.database(r).clone();
        for (ti, t) in db.tables.iter().enumerate() {
            if upper_of(&t.name) != upper_of(table) {
                continue;
            }
            if let Some(c) = t.columns.iter().find(|c| upper_of(&c.name) == upper_of(column)) {
                let ty = c.ty;
                let mut nullable = c.null;
                // With a source, `null` is read from the real schema (dilc review 2026-10-19).
                if let Some(src) = self.source_cols.get(&(r, ti)).cloned() {
                    let sdb = self.sources.get(&src.source).and_then(|x| x.db.as_ref());
                    for sc in src.cols.iter().filter(|sc| upper_of(&sc.name) == upper_of(column)) {
                        let mut key_notnull = false;
                        if sc.pk {
                            if sdb.is_some_and(|h| !has_rowid(h, &t.name)) {
                                key_notnull = true;
                            } else {
                                let keyed = src.cols.iter().filter(|k| k.pk).count();
                                key_notnull = keyed == 1 && upper_of(&sc.decl) == "INTEGER";
                            }
                        }
                        nullable = nullable || (!sc.notnull && !key_notnull);
                    }
                }
                return Some((ty, nullable));
            }
        }
        let cols = s.columns(table);
        for c in &cols {
            if upper_of(&c.name) != upper_of(column) {
                continue;
            }
            // In a rowid table a PRIMARY KEY that is not the INTEGER rowid alias may hold
            // NULL (dilc review pass 2, 2026-10-18).
            let mut key_notnull = false;
            if c.pk {
                if !has_rowid(s.db(), table) {
                    key_notnull = true;
                } else {
                    let keyed = cols.iter().filter(|k| k.pk).count();
                    key_notnull = keyed == 1 && upper_of(&c.decl) == "INTEGER";
                }
            }
            let nullable = !c.notnull && !key_notnull;
            let boolish = upper_of(&c.decl).contains("BOOL");
            return match c.aff {
                Aff::Integer => Some((if boolish { QColType::Bool } else { QColType::Int }, nullable)),
                Aff::Real => Some((QColType::Real, nullable)),
                Aff::Text => Some((QColType::String, nullable)),
                Aff::Blob => Some((QColType::Bytes, nullable)),
                Aff::Numeric if boolish => Some((QColType::Bool, nullable)),
                Aff::Numeric | Aff::None => None,
            };
        }
        None
    }

    /// Whether a view (by name) has an outer join in its own SQL, or in a view it reads.
    fn view_outer_join(s: &SchemaDb, name: &str, depth: i32) -> bool {
        if depth > 8 {
            return false;
        }
        let esc = name.replace('\'', "''");
        let mut sql = String::new();
        if let Ok(Some(mut st)) = s.db().prepare(&sb(&format!("SELECT sql FROM sqlite_master WHERE type = 'view' AND name = '{esc}' COLLATE NOCASE")))
            && st.step() == SQLITE_ROW
        {
            sql = text_at(&st, 0);
        }
        if sql.is_empty() {
            return false;
        }
        let toks = sql_tokens(&sql);
        if has_outer_join(&toks) {
            return true;
        }
        tables_of(&toks).iter().any(|r| upper_of(&r.name) != upper_of(name) && Self::view_outer_join(s, &r.name, depth + 1))
    }

    /// What a prepared statement returns, one entry a column.
    fn result_columns(&mut self, q: &QryQuery, s: &SchemaDb, st: &rdil_sqlite::Stmt, outer_join: bool) -> Vec<ResultCol> {
        let n = st.column_count();
        // The tables the statement names itself, and whether one of them is a view with an
        // outer join in it (dilc review 2026-10-19).
        let mut named = BTreeSet::new();
        let mut view_join = false;
        let text = crate::loader::source_text(&st.sql());
        for r in tables_of(&sql_tokens(&text)) {
            named.insert(upper_of(&r.name));
            view_join = view_join || Self::view_outer_join(s, &r.name, 0);
        }
        let mut cols = Vec::new();
        for i in 0..n {
            let raw = st.column_name(i).unwrap_or_default();
            let mut c = ResultCol { raw: raw.clone(), name: raw.clone(), ..ResultCol::default() };
            // `n:int`, `flag:bool?`: the query says the type.
            if let Some(colon) = raw.rfind(':')
                && colon > 0
            {
                let mut tail = &raw[colon + 1..];
                let mut opt = false;
                if let Some(t) = tail.strip_suffix('?') {
                    opt = true;
                    tail = t;
                }
                if let Some(t) = suffix_type_of(tail) {
                    c.name = raw[..colon].to_string();
                    c.has_suffix = true;
                    c.suffix_type = t;
                    c.suffix_optional = opt;
                    c.ty = t;
                    c.type_known = true;
                    c.nullable = opt;
                }
            }
            if !c.has_suffix
                && let (Some(tb), Some(og)) = (st.column_table_name(i), st.column_origin_name(i))
                && let Some((t, nullable)) = self.origin_type(q, s, &tb, &og)
            {
                c.ty = t;
                c.type_known = true;
                c.nullable = nullable || outer_join || (view_join && !named.contains(&upper_of(&tb)));
            }
            cols.push(c);
        }
        cols
    }

    /// Every column the schema knows of the tables this query reads: what a `map natural`
    /// line has a name for.
    fn resolve_rows(&mut self, q: &mut QryQuery, s: &SchemaDb) {
        if q.checked.prepare_failed {
            return;
        }
        let mut tables: BTreeSet<String> = BTreeSet::new();
        if q.checked.ran {
            for sql in &q.checked.variants {
                for t in tables_of(&sql_tokens(sql)) {
                    tables.insert(t.name);
                }
            }
        } else {
            tables.extend(s.migrated.iter().cloned());
            let db = self.database(q.db.expect("a database")).clone();
            tables.extend(db.tables.iter().map(|t| t.name.clone()));
        }
        let mut seen = BTreeSet::new();
        let mut known = Vec::new();
        for t in &tables {
            for c in s.columns(t) {
                if seen.insert(upper_of(&c.name)) {
                    known.push(c.name);
                }
            }
        }
        let enums = self.enums();
        let ctx = QryMapContext { known: &known, enums: Some(&enums) };
        qry_resolve_mapping(q, &ctx, self.d);
    }

    // ---- binds ----

    /// -1: cannot tell; 0: an integer column; 1: a text column.
    fn enum_binding_of(s: &SchemaDb, tabs: &[TableRef], c: &ColRef) -> i32 {
        if !c.known {
            return -1;
        }
        let mut seen = BTreeSet::new();
        // The table it is written to, when the statement says: only that one.
        let only = [TableRef { name: c.table.clone(), alias: String::new() }];
        let list: &[TableRef] = if c.table.is_empty() { tabs } else { &only };
        for t in list {
            if !c.qual.is_empty() && upper_of(&c.qual) != upper_of(if t.alias.is_empty() { &t.name } else { &t.alias }) && upper_of(&c.qual) != upper_of(&t.name) {
                continue;
            }
            for col in s.columns(&t.name) {
                if upper_of(&col.name) != upper_of(&c.name) {
                    continue;
                }
                seen.insert(match col.aff {
                    Aff::Integer | Aff::Numeric => 0,
                    Aff::Text => 1,
                    _ => -1,
                });
            }
        }
        if seen.len() != 1 { -1 } else { *seen.iter().next().expect("one") }
    }

    /// Works out, for each enum bind in a rendered statement, whether it binds as an int or
    /// as text.
    fn type_binds(&mut self, q: &mut QryQuery, s: &SchemaDb, r: &Rendered, done: &mut BTreeSet<i32>, reported: &mut BTreeSet<i32>) {
        if !r.binds.iter().any(|b| needs_column(q, b)) {
            return;
        }
        let toks = sql_tokens(&r.sql);
        let tabs = tables_of(&toks);
        let cols = bind_columns(&toks);
        for (n, b) in r.binds.iter().enumerate() {
            if !needs_column(q, b) {
                continue;
            }
            let as_ = cols.get(&(n as i32 + 1)).map_or(-1, |c| Self::enum_binding_of(s, &tabs, c));
            if as_ < 0 {
                if reported.insert(b.id) {
                    self.d.error(
                        b.loc,
                        format!(
                            "{{{}}} is an enum, and it binds as the integer or the name by the type of the column it meets; here that column is not one this build can tell -- say {{{}:int}} or {{{}:text}}",
                            b.text, b.text, b.text
                        ),
                    );
                }
                continue;
            }
            if let Some(&had) = q.checked.bind_as.get(&b.id)
                && had != as_
            {
                if reported.insert(b.id) {
                    self.d.error(
                        b.loc,
                        format!("{{{}}} meets an integer column in one form of this query and a text column in another; say {{{}:int}} or {{{}:text}}", b.text, b.text, b.text),
                    );
                }
                continue;
            }
            q.checked.bind_as.insert(b.id, as_);
            done.insert(b.id);
        }
    }

    /// A list property's {bind} reads as SQL only as the whole list of an IN (...) (dilc
    /// review pass 2, 2026-10-18).
    fn check_list_binds(&mut self, q: &QryQuery, r: &Rendered, reported: &mut BTreeSet<i32>) {
        let is_list = |b: &QPiece| prop_of(q, &b.text).is_some_and(|p| qtype_is_list(p.ty.kind));
        if !r.binds.iter().any(is_list) {
            return;
        }
        let t = sql_tokens(&r.sql);
        for i in 0..t.len() {
            if t[i].k != SK::Param || t[i].param <= 0 || t[i].param as usize > r.binds.len() {
                continue;
            }
            let b = &r.binds[t[i].param as usize - 1];
            let Some(p) = prop_of(q, &b.text).filter(|p| qtype_is_list(p.ty.kind)) else { continue };
            let alone = i >= 2 && is_p(&t[i - 1], "(") && is_kw(&t[i - 2], "IN") && i + 1 < t.len() && is_p(&t[i + 1], ")");
            if !alone && reported.insert(b.id) {
                self.d.error(
                    b.loc,
                    format!(
                        "{{{}}} is {}, and a list binds inside IN (...), alone between the parens -- at run time it becomes one mark per element, which is SQL nowhere else: write `IN ({{{}}})`",
                        b.text,
                        qry_a(qtype_name(p.ty.kind)),
                        b.text
                    ),
                );
            }
        }
    }

    // ---- a hand-written upsert, for SQLite 3.22 ----

    /// The rewrite, for a query whose text is an upsert: true when check_forms() goes on,
    /// false when it was refused.
    fn rewrite_upsert_322(&mut self, q: &mut QryQuery, s: &SchemaDb) -> bool {
        // A hole with one text known now -- `{{table}}` -- is written in before anything
        // else looks (dilc review 2026-10-19).
        let as_written = q.tmpl.clone();
        {
            let enums = self.enums();
            let sc = QScope { props: Some(&q.props), enums: Some(&enums), has_table: q.table.set, table: &q.table.v, instance: "" };
            let mut flat: QTemplate = Vec::new();
            let mut all_fixed = true;
            for p in &q.tmpl {
                let Some(e) = p.expr.as_deref().filter(|_| p.kind == QPieceKind::Hole) else {
                    flat.push(p.clone());
                    continue;
                };
                let mut alts = Vec::new();
                let mut why = String::new();
                if qry_hole_alts(e, &sc, &mut alts, &mut why) && alts.len() == 1 {
                    flat.extend(alts[0].pieces.iter().cloned());
                } else {
                    all_fixed = false;
                    flat.push(p.clone());
                }
            }
            if all_fixed {
                q.tmpl = flat;
            }
        }
        let holes = q.tmpl.iter().any(|p| p.kind == QPieceKind::Hole);
        let mut r = Rendered::default();
        for p in &q.tmpl {
            if p.kind != QPieceKind::Hole {
                render_piece(p, &mut r);
            } else {
                r.sql.push(' ');
            }
        }
        let u = rewrite_upsert(&r.sql);
        // ON CONFLICT written inside a hole is an upsert too: looked for as the two keywords
        // in the text each alternative of the hole can write (dilc review 2026-10-18, pass
        // 2).
        fn streams_of(x: &QExpr) -> Vec<Vec<String>> {
            match x.kind {
                QExprKind::Str => vec![rtokens(&x.text, 0, x.text.len()).into_iter().map(|t| if t.k == RK::Word { t.up } else { String::new() }).collect()],
                QExprKind::Ternary => {
                    let mut yes = x.b2.as_deref().map_or(vec![vec![]], streams_of);
                    let no = x.c.as_deref().map_or(vec![vec![]], streams_of);
                    yes.extend(no);
                    yes.truncate(MAX_VARIANTS);
                    yes
                }
                QExprKind::Binary if x.text == "+" => {
                    let l = x.a.as_deref().map_or(vec![vec![]], streams_of);
                    let r2 = x.b2.as_deref().map_or(vec![vec![]], streams_of);
                    let mut out2 = Vec::new();
                    for a in &l {
                        for b in &r2 {
                            if out2.len() >= MAX_VARIANTS {
                                return out2;
                            }
                            let mut j = a.clone();
                            j.extend(b.iter().cloned());
                            out2.push(j);
                        }
                    }
                    out2
                }
                // A property's value, say: unknown text, standing between the fragments.
                _ => vec![vec![String::new()]],
            }
        }
        let in_hole = q
            .tmpl
            .iter()
            .filter(|p| p.kind == QPieceKind::Hole)
            .filter_map(|p| p.expr.as_deref())
            .any(|e| streams_of(e).iter().any(|alt| (1..alt.len()).any(|k| alt[k] == "CONFLICT" && alt[k - 1] == "ON")));
        if !u.upsert && !in_hole {
            q.tmpl = as_written;
            return true;
        }
        let at = if q.sql_text.set { q.sql_text.loc } else { q.loc };
        let why_322 = " -- SQLite 3.22 (Android 9's, for an app built `SQLITE system`) has no ON CONFLICT, and dilc rewrites an upsert into what it does have only when ";
        if holes {
            self.d.error(
                at,
                format!("{}: an upsert with a {{{{ }}}} hole that can write more than one text (or text not known at build time){why_322}every {{{{ }}}} has one fixed text, as `{{{{table}}}}` does", q.name),
            );
            return false;
        }
        // The binds after ON CONFLICT would be lost to the INSERT that is kept.
        {
            let toks = rtokens(&r.sql, 0, r.sql.len());
            let mut past_on = false;
            for k in 0..toks.len() {
                if toks[k].k == RK::Word && toks[k].up == "CONFLICT" && k > 0 && toks[k - 1].up == "ON" {
                    past_on = true;
                } else if past_on && toks[k].k == RK::Param {
                    self.d.error(at, format!("{}: an upsert with a {{bind}} after ON CONFLICT{why_322}every value is in VALUES (use excluded.column)", q.name));
                    return false;
                }
            }
        }
        if !u.error.is_empty() {
            self.d.error(
                at,
                format!(
                    "{}: this upsert has {}{why_322}it is INSERT INTO t (columns) VALUES (one row) ON CONFLICT (target) DO NOTHING or DO UPDATE SET column = value, ...",
                    q.name, u.error
                ),
            );
            return false;
        }
        // The target has to be what ON CONFLICT would have taken.
        {
            let mut ti = TableInfo { name: u.table.clone(), ..TableInfo::default() };
            // A schema qualifier (`main.t`) is not part of the name (dilc review
            // 2026-10-18). A QUOTED name keeps any dot it holds.
            let quoted = |n: &str| n.starts_with(['"', '`', '[']);
            if !ti.name.is_empty()
                && !quoted(&ti.name)
                && let Some(qual) = ti.name.rfind('.')
            {
                ti.name = ti.name[qual + 1..].to_string();
            }
            if !ti.name.is_empty() && quoted(&ti.name) {
                ti.name = ti.name[1..ti.name.len() - 1].to_string();
            }
            ti.pk = s.columns(&ti.name).into_iter().filter(|c| c.pk).map(|c| c.name).collect();
            let mut why = String::new();
            if !unique_target(s.db(), &ti, &u.target, Some(&mut why)) {
                let m = if why.is_empty() {
                    "the conflict target is not the table's PRIMARY KEY or a unique index of it (an upsert's conflict target has to be one)".to_string()
                } else {
                    why
                };
                self.d.error(at, format!("{}: {m}", q.name));
                return false;
            }
        }
        // Enum binds are typed on the text as written.
        {
            let (mut done, mut reported) = (BTreeSet::new(), BTreeSet::new());
            self.type_binds(q, s, &r, &mut done, &mut reported);
        }
        if !retemplate(q, &u.insert) {
            self.d.error(at, format!("{}: dilc could not rewrite this upsert for SQLite 3.22 (its binds)", q.name));
            return false;
        }
        q.update_first = u.update_first;
        // How many binds the UPDATE takes: the highest ?N in it.
        q.update_first_binds = 0;
        for tk in rtokens(&q.update_first, 0, q.update_first.len()) {
            if tk.k == RK::Param && q.update_first.as_bytes()[tk.at] == b'?' {
                q.update_first_binds = q.update_first_binds.max(atoi(&q.update_first[tk.at + 1..]) as i32);
            }
        }
        if !q.update_first.is_empty() {
            q.checked.variants.push(q.update_first.clone());
            if s.db().prepare(&sb(&q.update_first)).is_err() {
                self.d.error(
                    at,
                    format!("{}: the UPDATE this upsert is rewritten into for SQLite 3.22 does not prepare: {}\n    the statement: {}", q.name, sql_error(s.db()), q.update_first),
                );
            }
        }
        true
    }

    // ---- every form ----

    fn check_forms(&mut self, q: &mut QryQuery, s: &SchemaDb) {
        if qry_sqlite_is_android() && !q.unchecked && !self.rewrite_upsert_322(q, s) {
            q.checked.prepare_failed = true;
            return;
        }
        // Which holes can be listed.
        let enums = self.enums();
        let mut holes: Vec<(usize, Vec<QAlt>, bool)> = Vec::new(); // (piece index, alts, known)
        let mut all_known = true;
        {
            let sc = QScope { props: Some(&q.props), enums: Some(&enums), has_table: q.table.set, table: &q.table.v, instance: "" };
            for (pi, p) in q.tmpl.iter().enumerate() {
                if p.kind != QPieceKind::Hole {
                    continue;
                }
                let mut alts = Vec::new();
                let mut why = String::new();
                let known = qry_hole_alts(p.expr.as_deref().expect("a hole's expression"), &sc, &mut alts, &mut why);
                all_known = all_known && known;
                holes.push((pi, alts, known));
            }
        }
        let mut reported = BTreeSet::new();
        let mut done = BTreeSet::new();
        let mut list_said = BTreeSet::new(); // list binds already refused, by piece id

        // ---- the combinations ----
        if !q.unchecked && all_known {
            let mut total: usize = 1;
            for h in &holes {
                total = (total * h.1.len().max(1)).min(1 << 20);
            }
            if total > MAX_VARIANTS {
                return; // sema said so
            }
            let mut pick = vec![0usize; holes.len()];
            let mut errors: BTreeSet<String> = BTreeSet::new();
            for v in 0..total {
                let mut r = Rendered::default();
                let mut hi = 0;
                for p in &q.tmpl {
                    if p.kind == QPieceKind::Hole {
                        render_pieces(&holes[hi].1[pick[hi]].pieces, &mut r);
                        hi += 1;
                    } else {
                        render_piece(p, &mut r);
                    }
                }
                q.checked.variants.push(r.sql.clone());
                self.prepare_variant(q, s, &r, &mut errors, v == 0);
                self.type_binds(q, s, &r, &mut done, &mut reported);
                self.check_list_binds(q, &r, &mut list_said);
                // next combination
                for k in (0..holes.len()).rev() {
                    pick[k] += 1;
                    if pick[k] < holes[k].1.len() {
                        break;
                    }
                    pick[k] = 0;
                }
            }
            q.checked.ran = true;
            return;
        }

        // ---- not prepared: type what can be typed ----
        let mut r = Rendered::default();
        for (pi, p) in q.tmpl.iter().enumerate() {
            if p.kind == QPieceKind::Hole {
                for h in &holes {
                    if h.0 == pi && h.2 && !h.1.is_empty() {
                        render_pieces(&h.1[0].pieces, &mut r);
                    }
                }
            } else {
                render_piece(p, &mut r);
            }
        }
        self.type_binds(q, s, &r, &mut done, &mut reported);
        // Anything else that needs a column and was not reached is asked for.
        let mut wanted: Vec<QPiece> = Vec::new();
        for p in &q.tmpl {
            if p.kind == QPieceKind::Bind && needs_column(q, p) {
                wanted.push(p.clone());
            } else if p.kind == QPieceKind::Hole {
                collect_enum_binds(q, p.expr.as_deref().expect("a hole's expression"), &mut wanted);
            }
        }
        for p in wanted {
            if !done.contains(&p.id) && reported.insert(p.id) {
                self.d.error(p.loc, format!("{{{}}} is an enum, and this query is not checked, so its column is not known: say {{{}:int}} or {{{}:text}}", p.text, p.text, p.text));
            }
        }
    }

    fn prepare_variant(&mut self, q: &mut QryQuery, s: &SchemaDb, r: &Rendered, errors: &mut BTreeSet<String>, first: bool) {
        let home = if q.sql_text.set { q.sql_text.loc } else { q.loc };
        let mut where_ = home;
        let name = q.name.clone();
        let hole_count = q.checked.hole_count;
        let mut failed = false;
        let mut say = |me: &mut Self, where_: &mut Loc, msg: String| {
            failed = true;
            if !errors.insert(msg.clone()) {
                return;
            }
            // The statement, on one line and not too long to read.
            let shown: String = r.sql.chars().map(|c| if matches!(c, '\n' | '\r' | '\t') { ' ' } else { c }).collect();
            let mut squeezed = String::new();
            for c in shown.chars() {
                if !(c == ' ' && squeezed.ends_with(' ')) {
                    squeezed.push(c);
                }
            }
            if squeezed.len() > 240 {
                let mut cut = 237;
                while !squeezed.is_char_boundary(cut) {
                    cut -= 1;
                }
                squeezed = format!("{}...", &squeezed[..cut]);
            }
            let tail = if hole_count > 0 { format!("\n    in the form: {squeezed}") } else { format!("\n    the statement: {squeezed}") };
            me.d.error(*where_, format!("{name}: {msg}{tail}"));
            *where_ = home;
        };
        let prepared = s.db().prepare_tail(&sb(&r.sql));
        let (st, tail) = match prepared {
            Err(_) => {
                let raw = crate::loader::source_text(&s.db().errmsg_bytes());
                where_ = sql_error_loc(r, &raw, where_);
                let m = format!("SQLite says: {}", sql_error(s.db()));
                say(self, &mut where_, m);
                q.checked.prepare_failed |= failed;
                return;
            }
            Ok((None, _)) => {
                say(self, &mut where_, "the query is empty (nothing but comments or white space)".into());
                q.checked.prepare_failed |= failed;
                return;
            }
            Ok((Some(st), tail)) => (st, tail),
        };
        // One statement: what is left is white space, comments, or `;`.
        let bytes = sb(&r.sql);
        let rest = crate::loader::source_text(&bytes[tail.min(bytes.len())..]);
        if sql_tokens(&rest).iter().any(|t| !is_p(t, ";")) {
            say(self, &mut where_, "a query is one statement, and this has more after the first `;`".into());
        }
        // What it returns, and whether every form of the query returns the same.
        let toks = sql_tokens(&r.sql);
        let have = st.bind_parameter_count();
        if have < r.binds.len() as i32 {
            // Fewer marks than binds: a {bind}'s ?N landed inside a SQL string literal or a
            // comment (dilc review pass 2, 2026-10-18).
            let seen: BTreeSet<i32> = toks.iter().filter(|t| t.k == SK::Param).map(|t| t.param).collect();
            let lost: Vec<String> = (0..r.binds.len()).filter(|n| !seen.contains(&(*n as i32 + 1))).map(|n| format!("{{{}}}", r.binds[n].text)).collect();
            let lost = if lost.is_empty() { "a {bind}".to_string() } else { lost.join(", ") };
            say(
                self,
                &mut where_,
                format!("{lost} sits inside a SQL string or comment, where its ?N is just text to SQLite, not a parameter; a bind goes outside the quotes (a bound value needs none)"),
            );
        } else if have != r.binds.len() as i32 {
            say(
                self,
                &mut where_,
                format!("the SQL holds {} parameter mark(s) of its own (a `?` or a `:name`), and a value goes in as a {{bind}} here", have - r.binds.len() as i32),
            );
        }
        if has_star_item(&toks) {
            q.checked.has_star = true;
        }
        if is_compound(&toks) {
            q.checked.compound = true;
        }
        // With a Baseline, an old file's schema too.
        if let Some(chain) = &s.chain {
            if chain.db().prepare(&sb(&r.sql)).is_err() {
                let m = format!("on a file the migrations brought up from an older version, SQLite says: {} (it runs on the Baseline's schema)", sql_error(chain.db()));
                say(self, &mut where_, m);
            }
            if !s.order_differs.is_empty() {
                let mut msgs = Vec::new();
                order_guard(&toks, s, &mut |m| msgs.push(m));
                for m in msgs {
                    say(self, &mut where_, m);
                }
            }
        }
        let cols = self.result_columns(q, s, &st, has_outer_join(&toks));
        drop(st);
        q.checked.prepare_failed |= failed;
        if first {
            q.checked.columns = cols;
            q.checked.has_columns = true;
        } else if q.checked.columns_agree {
            let mut diff = String::new();
            if cols.len() != q.checked.columns.len() {
                diff = format!("one form returns {} column(s) and another {}", q.checked.columns.len(), cols.len());
            } else if let Some(i) = (0..cols.len()).find(|&i| cols[i].name != q.checked.columns[i].name) {
                diff = format!("column {} is `{}` in one form and `{}` in another", i + 1, q.checked.columns[i].name, cols[i].name);
            }
            if !diff.is_empty() {
                q.checked.columns_agree = false;
                q.checked.columns_differ = diff;
            }
        }
    }
}
