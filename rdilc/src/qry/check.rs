//! The schema, in SQLite, and every query prepared against it (dil_qry_check.cpp).
//!
//! rdilc links the same SQLite the device does (rdil-sqlite), built with the same -D list,
//! so that what it refuses is what the phone would refuse. For each Database it builds the
//! schema in memory -- the migrations in order, each in its own transaction, and every
//! `table` description a CREATE TABLE of its described columns -- then compares described
//! tables with their sources, and prepares every query in every combination of the texts
//! its holes can write (check_query.rs).
//!
//! This file: the Checker's state, the schema of one Database (migrations, the Baseline's
//! proof, described tables, sources). dilc's pointers (a Database, a table, a source) are
//! keys here: a [`QryDbRef`], `(QryDbRef, table index)`, a source's path.

use super::ast::*;
use super::parser::qcol_type_name;
use super::sql_text::*;
use super::{engine, qry_sqlite_is_android, qry_sqlite_version};
use crate::diag::{Diags, Loc};
use crate::loader::{source_bytes, source_text};
use rdil_sqlite::{Db, SQLITE_NULL, SQLITE_OPEN_READONLY, SQLITE_OPEN_URI, SQLITE_ROW};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

pub const MAX_VARIANTS: usize = 64;

/// What one column of a table is, as PRAGMA table_xinfo says.
#[derive(Clone, Debug, Default)]
pub struct ColInfo {
    pub name: String,
    pub decl: String,
    pub aff: Aff,
    pub notnull: bool,
    pub pk: bool,
    /// 1.. in the key's order, 0 for none
    pub pk_pos: i32,
    /// DEFAULT <something>
    pub has_dflt: bool,
    /// table_xinfo: 1 a virtual table's hidden column, 2 virtual and 3 stored generated
    pub hidden: i32,
}

/// A read-only view of a database file or a .sql's result.
pub struct SourceDb {
    pub db: Option<Db>,
    pub error: String,
    pub user_version: i64,
}

/// The schema of one Database, in an in-memory SQLite.
pub struct SchemaDb {
    pub db: Option<Db>,
    pub ok: bool,
    pub migrated: BTreeSet<String>,
    pub columns_cache: std::cell::RefCell<HashMap<String, Vec<ColInfo>>>,
    /// With a Baseline: what an old file climbs to by the whole chain.
    pub chain: Option<Box<SchemaDb>>,
    /// Tables (upper-cased) whose columns the two order differently.
    pub order_differs: BTreeSet<String>,
}

impl Default for SchemaDb {
    fn default() -> Self {
        Self::new()
    }
}

impl SchemaDb {
    pub fn new() -> SchemaDb {
        SchemaDb { db: None, ok: true, migrated: BTreeSet::new(), columns_cache: std::cell::RefCell::new(HashMap::new()), chain: None, order_differs: BTreeSet::new() }
    }
    pub fn db(&self) -> &Db {
        self.db.as_ref().expect("an open schema")
    }
    /// PRAGMA table_info, cached. Empty for a table that is not there.
    pub fn columns(&self, table: &str) -> Vec<ColInfo> {
        if let Some(c) = self.columns_cache.borrow().get(table) {
            return c.clone();
        }
        let cols = read_columns(self.db(), table);
        self.columns_cache.borrow_mut().insert(table.into(), cols.clone());
        cols
    }
}

/// SQL as the bytes dilc hands SQLite.
pub fn sb(s: &str) -> Vec<u8> {
    source_bytes(s)
}

/// A column's text, as a string (None for NULL).
pub fn col_text(st: &rdil_sqlite::Stmt, i: i32) -> Option<String> {
    st.column_text(i).map(|b| source_text(&b))
}

/// The text of column `i`, "" for NULL (dilc's text_at).
pub fn text_at(st: &rdil_sqlite::Stmt, i: i32) -> String {
    col_text(st, i).unwrap_or_default()
}

/// Each row `sql` returns; nothing when it does not prepare.
pub fn each_row(d: &Db, sql: &str, mut f: impl FnMut(&rdil_sqlite::Stmt)) {
    let Ok(Some(mut st)) = d.prepare(&sb(sql)) else { return };
    while st.step() == SQLITE_ROW {
        f(&st);
    }
}

pub fn read_columns(d: &Db, table: &str) -> Vec<ColInfo> {
    // table_xinfo is 3.26's; on an older engine the pragma answers no rows. table_info has
    // the same first six columns.
    let pragma = if engine().version_number() >= 3026000 { "table_xinfo" } else { "table_info" };
    let mut cols = Vec::new();
    each_row(d, &format!("PRAGMA {pragma}({})", quote_ident(table)), |st| {
        let decl = text_at(st, 2);
        let pk_pos = st.column_int(5);
        cols.push(ColInfo {
            name: text_at(st, 1),
            aff: affinity_of(&decl),
            decl,
            notnull: st.column_int(3) != 0,
            pk_pos,
            pk: pk_pos != 0,
            has_dflt: st.column_type(4) != SQLITE_NULL,
            hidden: st.column_int(6),
        });
    });
    cols
}

/// Under --sqlite android: what goes after SQLite's message to say which SQLite refused it.
pub fn engine_note() -> String {
    if !qry_sqlite_is_android() {
        return String::new();
    }
    format!(" (SQLite {}, the oldest an app built `SQLITE system` meets: Android 9's)", qry_sqlite_version())
}

pub fn sql_error(d: &Db) -> String {
    source_text(&d.errmsg_bytes()) + &engine_note()
}

fn is_absolute_path(p: &str) -> bool {
    let b = p.as_bytes();
    if b.is_empty() {
        return false;
    }
    if b[0] == b'/' || b[0] == b'\\' {
        return true;
    }
    b.len() > 2 && b[1] == b':' && (b[2] == b'/' || b[2] == b'\\')
}

pub fn join_path(dir: &str, p: &str) -> String {
    if dir.is_empty() || is_absolute_path(p) { p.into() } else { format!("{dir}/{p}") }
}

fn ends_with_ci(s: &str, suffix: &str) -> bool {
    s.len() >= suffix.len() && s.as_bytes()[s.len() - suffix.len()..].eq_ignore_ascii_case(suffix.as_bytes())
}

/// The URI that opens a file read-only, immutable: no lock file, no -wal or -shm.
fn file_uri(path: &str) -> String {
    // A relative path is the working folder's: as a URI it would be the drive's root
    // (`file:///fx_ok.db`). Found in R18, DIL's qry-error-test run from a relative -WorkDir.
    let abs = std::path::absolute(path).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| path.to_string());
    let mut p = String::new();
    for c in abs.chars() {
        match c {
            '\\' => p.push('/'),
            '%' => p += "%25",
            '?' => p += "%3f",
            '#' => p += "%23",
            c => p.push(c),
        }
    }
    if p.starts_with('/') { format!("file://{p}?mode=ro&immutable=1") } else { format!("file:///{p}?mode=ro&immutable=1") }
}

/// Where diagnostics go: the file's, or nowhere (what one schema says when the other said
/// it already).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum To {
    Main,
    Quiet,
}

/// A described table's source columns, kept for the attributes (a key, a default) the
/// description need not spell; and the source they came from.
#[derive(Clone)]
pub struct SourceCols {
    pub cols: Vec<ColInfo>,
    pub source: String,
}

// ---- the Baseline's proof ----

#[derive(Clone, Debug, Default)]
struct ColFact {
    name: String,
    decl: String,
    dflt: String,
    notnull: bool,
    pk: i32,
    hidden: i32,
    collate: String,
    checks: String,
    generated: String,
}

#[derive(Clone, Debug, Default)]
struct TableFact {
    name: String,
    cols: Vec<ColFact>,
    autoinc: bool,
    without_rowid: bool,
    strict: bool,
    fks: BTreeSet<String>,
    keys: BTreeSet<String>,
    checks: BTreeSet<String>,
}

#[derive(Clone, Debug, Default)]
struct IndexFact {
    name: String,
    table: String,
    shape: String,
}

#[derive(Default)]
struct Facts {
    tables: BTreeMap<String, TableFact>,
    indexes: BTreeMap<String, IndexFact>,
    others: BTreeMap<String, String>,
    texts: BTreeMap<String, TableText>,
}

/// An index's columns, in order, with DESC and collation; and its partial WHERE.
fn index_shape(d: &Db, name: &str, unique: bool, sql: &str) -> String {
    let mut cols = String::new();
    each_row(d, &format!("PRAGMA index_xinfo({})", quote_ident(name)), |st| {
        if st.column_int(5) == 0 {
            return; // not a key column (the rowid at the end)
        }
        if !cols.is_empty() {
            cols += ", ";
        }
        let cid = st.column_int(1);
        cols += &if cid == -2 { "<expression>".to_string() } else { upper_of(&text_at(st, 2)) };
        if st.column_int(3) != 0 {
            cols += " DESC";
        }
        let coll = upper_of(&text_at(st, 4));
        if !coll.is_empty() && coll != "BINARY" {
            cols += &format!(" COLLATE {coll}");
        }
    });
    let mut shape = format!("{}({cols})", if unique { "UNIQUE " } else { "" });
    // The partial index's WHERE: what follows the last top-level WHERE.
    let t = sql_tokens(sql);
    let mut depth = 0;
    let mut wh = t.len();
    for (i, x) in t.iter().enumerate() {
        if is_p(x, "(") {
            depth += 1;
        } else if is_p(x, ")") {
            depth -= 1;
        } else if depth == 0 && is_kw(x, "WHERE") {
            wh = i;
        }
    }
    if wh < t.len() {
        let w: Vec<String> = t[wh..].iter().map(|x| if x.k == SK::Ident { x.up.clone() } else { x.text.clone() }).collect();
        shape += &format!(" {}", w.join(" "));
    }
    shape
}

fn facts_of(d: &Db) -> Facts {
    let mut f = Facts::default();
    each_row(d, "SELECT type, name, sql FROM sqlite_master WHERE name NOT LIKE 'sqlite_%'", |st| {
        let (ty, name, sql) = (text_at(st, 0), text_at(st, 1), text_at(st, 2));
        if ty == "table" {
            let toks = sql_tokens(&sql);
            let mut t = TableFact { name: name.clone(), autoinc: toks.iter().any(|k| is_kw(k, "AUTOINCREMENT")), ..TableFact::default() };
            // Anywhere past the closing ')' (dilc review 2026-10-18).
            t.without_rowid = (1..toks.len()).any(|k| is_kw(&toks[k - 1], "WITHOUT") && is_kw(&toks[k], "ROWID"));
            let tt = table_text(&sql);
            t.strict = tt.strict;
            t.checks = tt.checks.clone();
            f.texts.insert(upper_of(&name), tt);
            f.tables.insert(upper_of(&name), t);
        } else if ty == "view" || ty == "trigger" {
            f.others.insert(format!("{ty} {}", upper_of(&name)), normal_sql(&sql));
        }
    });
    let keys: Vec<String> = f.tables.keys().cloned().collect();
    for key in keys {
        let tt = f.texts.get(&key).cloned().unwrap_or_default();
        let tname = f.tables[&key].name.clone();
        let mut cols: Vec<ColFact> = Vec::new();
        // table_xinfo, not table_info: a generated column shows (hidden 2/3). 3.22 has no
        // table_xinfo: table_info then.
        let mut xinfo = false;
        let mut col_row = |st: &rdil_sqlite::Stmt, xinfo: &mut bool| {
            *xinfo = true;
            let mut c = ColFact {
                name: text_at(st, 1),
                decl: normal_sql(&text_at(st, 2)),
                notnull: st.column_int(3) != 0,
                pk: st.column_int(5),
                hidden: if st.column_count() > 6 { st.column_int(6) } else { 0 },
                ..ColFact::default()
            };
            if st.column_type(4) != SQLITE_NULL {
                c.dflt = normal_sql(&text_at(st, 4));
            }
            if let Some(tc) = tt.cols.get(&upper_of(&c.name)) {
                c.collate = tc.collate.clone();
                c.checks = tc.checks.clone();
                c.generated = tc.generated.clone();
            }
            if c.collate == "BINARY" {
                c.collate.clear();
            }
            cols.push(c);
        };
        each_row(d, &format!("PRAGMA table_xinfo({})", quote_ident(&tname)), |st| col_row(st, &mut xinfo));
        if !xinfo {
            each_row(d, &format!("PRAGMA table_info({})", quote_ident(&tname)), |st| col_row(st, &mut xinfo));
        }
        // Foreign keys, one line each (a key of several columns is several rows).
        let mut fk: BTreeMap<i32, (String, String, String)> = BTreeMap::new();
        each_row(d, &format!("PRAGMA foreign_key_list({})", quote_ident(&tname)), |st| {
            let k = fk.entry(st.column_int(0)).or_default();
            if !k.0.is_empty() {
                k.0 += ", ";
            }
            k.0 += &upper_of(&text_at(st, 3));
            if !k.1.is_empty() {
                k.1 += ", ";
            }
            k.1 += &upper_of(&text_at(st, 4));
            let m = text_at(st, 7);
            k.2 = format!("{} ON UPDATE {} ON DELETE {}{}", upper_of(&text_at(st, 2)), text_at(st, 5), text_at(st, 6), if m == "NONE" { String::new() } else { format!(" MATCH {m}") });
        });
        let mut fks = BTreeSet::new();
        for (from, to, rest) in fk.values() {
            let sp = rest.find(' ').unwrap_or(rest.len());
            fks.insert(format!("({from}) REFERENCES {}({to}){}", &rest[..sp], &rest[sp..]));
        }
        // The table's indexes: the ones CREATE INDEX made are facts of their own.
        let mut keyset = BTreeSet::new();
        let mut list: Vec<(String, bool, String)> = Vec::new();
        each_row(d, &format!("PRAGMA index_list({})", quote_ident(&tname)), |st| list.push((text_at(st, 1), st.column_int(2) != 0, text_at(st, 3))));
        for (name, unique, origin) in list {
            // The name goes in escaped (dilc review 2026-10-18).
            let esc = name.replace('\'', "''");
            let mut sql = String::new();
            each_row(d, &format!("SELECT sql FROM sqlite_master WHERE type = 'index' AND name = '{esc}'"), |s2| sql = text_at(s2, 0));
            let shape = index_shape(d, &name, unique, &sql);
            if origin == "c" {
                f.indexes.insert(upper_of(&name), IndexFact { name, table: tname.clone(), shape });
            } else {
                keyset.insert(format!("{}{shape}", if origin == "pk" { "PRIMARY KEY " } else { "" }));
            }
        }
        let t = f.tables.get_mut(&key).expect("listed");
        t.cols = cols;
        t.fks = fks;
        t.keys = keyset;
    }
    f
}

/// Whether `table` has a rowid: `SELECT rowid` prepares.
pub fn has_rowid(d: &Db, table: &str) -> bool {
    d.prepare(&sb(&format!("SELECT rowid FROM {} LIMIT 0", quote_ident(table)))).is_ok()
}

/// A source table's UNIQUE indexes (not partial, not on an expression), each as its
/// columns.
fn unique_sets(h: &Db, table: &str) -> Vec<Vec<String>> {
    let mut idx = Vec::new();
    each_row(h, &format!("PRAGMA index_list({})", quote_ident(table)), |st| {
        // seq, name, unique, origin, partial
        if st.column_int(2) != 0 && st.column_int(4) == 0 && text_at(st, 3) != "pk" {
            idx.push(text_at(st, 1));
        }
    });
    let mut out = Vec::new();
    for i in idx {
        let mut cols = Vec::new();
        let mut expr = false;
        each_row(h, &format!("PRAGMA index_info({})", quote_ident(&i)), |st| {
            let n = text_at(st, 2);
            if n.is_empty() {
                expr = true;
            } else {
                cols.push(n);
            }
        });
        if expr || cols.is_empty() {
            continue;
        }
        out.push(cols);
    }
    out
}

fn upper_sorted(v: &[String]) -> Vec<String> {
    let mut v: Vec<String> = v.iter().map(|x| upper_of(x)).collect();
    v.sort();
    v
}

/// The Checker's state (dilc's Checker class): the file, the context's databases, and what
/// was built.
pub struct Checker<'a> {
    pub f: &'a mut QryFile,
    pub d: &'a mut Diags,
    pub opt: &'a QrySemaOptions,
    pub quiet: Diags,
    pub schemas: HashMap<QryDbRef, SchemaDb>,
    pub sources: HashMap<String, SourceDb>,
    /// by (Database, table index)
    pub source_cols: HashMap<(QryDbRef, usize), SourceCols>,
    /// a context Database's failure, said once
    pub said_broken: HashSet<QryDbRef>,
    /// dilc_src_<n> indexes made
    pub unique_made: i32,
}

impl Checker<'_> {
    pub fn out(&mut self, to: To) -> &mut Diags {
        match to {
            To::Main => self.d,
            To::Quiet => &mut self.quiet,
        }
    }

    /// The Database a query or a ref names.
    pub fn database(&self, r: QryDbRef) -> &QryDatabase {
        match r {
            QryDbRef::Own(i) => &self.f.databases[i],
            QryDbRef::Context(fi, i) => &self.opt.context[fi].databases[i],
        }
    }

    pub fn run(&mut self) -> bool {
        for i in 0..self.f.databases.len() {
            if self.f.databases[i].has_id {
                self.schema_for(QryDbRef::Own(i), true);
            }
        }
        for qi in 0..self.f.queries.len() {
            let q = &self.f.queries[qi];
            if q.has_query && q.db.is_some() && (!q.tmpl.is_empty() || q.kind.set) {
                let mut q = std::mem::take(&mut self.f.queries[qi]);
                self.check_query(&mut q);
                self.f.queries[qi] = q;
            }
        }
        !self.d.failed()
    }

    // ---- Databases ----

    /// The schema of a Database, built once; None when it did not build.
    pub fn schema_for(&mut self, r: QryDbRef, report: bool) -> bool {
        if let Some(s) = self.schemas.get(&r) {
            return s.ok;
        }
        let db = self.database(r).clone();
        let mut s = SchemaDb::new();
        self.build(r, &db, &mut s, if report { To::Main } else { To::Quiet });
        let ok = s.ok;
        self.schemas.insert(r, s);
        ok
    }

    fn build(&mut self, r: QryDbRef, db: &QryDatabase, s: &mut SchemaDb, out: To) {
        if !self.open_schema(db, s, out) {
            return;
        }
        if !db.has_baseline {
            self.replay(db, s, 0, out, None, None);
        } else {
            // The chain an old file climbs...
            let mut chain = SchemaDb::new();
            let mut chain_ran = BTreeSet::new();
            if self.open_schema(db, &mut chain, To::Quiet) {
                self.replay(db, &mut chain, 0, out, Some(&mut chain_ran), None);
            } else {
                s.ok = false;
            }
            // ...and what an empty file gets: the Baseline, then what follows it.
            let b = QryMigration { loc: db.baseline.loc, version: db.baseline.version, sql: db.baseline.sql.clone(), ensures: Vec::new() };
            if !self.step(db, s, &b, "the Baseline", out) {
                s.ok = false;
            } else {
                self.replay(db, s, db.baseline.version, out, None, Some(&chain_ran));
            }
            if !chain.ok {
                s.ok = false;
            } else if s.ok {
                self.prove(db, &chain, s, out);
            }
            s.chain = Some(Box::new(chain));
        }
        // The tables the migrations made.
        read_migrated(s);
        if let Some(c) = s.chain.as_deref_mut() {
            read_migrated(c);
        }
        // The tables the file describes.
        for t in &db.tables {
            if s.migrated.contains(&t.name) || s.chain.as_ref().is_some_and(|c| c.migrated.contains(&t.name)) {
                self.out(out).error(t.loc, format!("table {} is both created by a migration and described; a migrated table is described by its migrations, so drop the `table` block", t.name));
                s.ok = false;
                continue;
            }
            self.create_described(s, t, out);
            if let Some(mut c) = s.chain.take() {
                self.create_described(&mut c, t, To::Quiet);
                s.chain = Some(c);
            }
        }
        // ...and each compared with its source.
        if s.ok {
            self.compare_sources(r, db, s, out);
        }
    }

    fn open_schema(&mut self, db: &QryDatabase, s: &mut SchemaDb, out: To) -> bool {
        match engine().open(b":memory:") {
            Ok(h) => s.db = Some(h),
            Err(_) => {
                self.out(out).error(db.loc, "dilc could not open its in-memory SQLite");
                s.ok = false;
                return false;
            }
        }
        // Android's own engine takes no SQL function or collation written in C++.
        if qry_sqlite_is_android() {
            for func in &db.functions {
                self.out(out).error(db.loc, format!("function {}: an app built `SQLITE system` runs on Android's own SQLite, which cannot be given a function of the app's", func.name));
            }
            for c in &db.collations {
                self.out(out).error(db.loc, format!("collation {}: an app built `SQLITE system` runs on Android's own SQLite, which cannot be given a collation of the app's", c.name));
            }
        }
        // What the app registers on its own connection.
        let h = s.db();
        for func in &db.functions {
            h.create_null_function(&func.name, func.nargs);
        }
        for c in &db.collations {
            h.create_byte_collation(&c.name);
        }
        // `versions: table "..."` with no `column`: DIL's own table, made before anything
        // else runs (dilc review pass 2, 2026-10-18).
        if db.versions_table.set && !db.versions_column.set {
            let make = format!("CREATE TABLE IF NOT EXISTS {}(id INTEGER PRIMARY KEY CHECK (id = 1), version INTEGER NOT NULL)", quote_ident(&db.versions_table.v));
            if let Err((_, msg)) = h.exec(&sb(&make)) {
                let m = format!("the versions table {} cannot be created: {}", db.versions_table.v, msg.unwrap_or_default());
                self.out(out).error(db.versions_table.loc, m);
                s.ok = false;
                return false;
            }
        }
        true
    }

    /// The migrations after `from`, in order. `ran` collects the versions that ran; `only`
    /// (after a Baseline) reports a failure only for a migration the chain ran.
    fn replay(&mut self, db: &QryDatabase, s: &mut SchemaDb, from: i64, out: To, mut ran: Option<&mut BTreeSet<i64>>, only: Option<&BTreeSet<i64>>) {
        for m in &db.migrations {
            if m.version <= from {
                continue;
            }
            let report = only.is_none_or(|o| o.contains(&m.version));
            let what = format!("migration {}{}", m.version, if only.is_some() { " (on a file the Baseline made)" } else { "" });
            let ok = self.step(db, s, m, &what, if report { out } else { To::Quiet });
            if !ok {
                s.ok = false;
            } else if let Some(r) = ran.as_deref_mut() {
                r.insert(m.version);
            }
        }
    }

    /// One migration (or the Baseline) in the transaction migrate() runs it in: its `ensure
    /// column`s, its sql, and -- for an app-owned counter -- the bump.
    fn step(&mut self, db: &QryDatabase, s: &mut SchemaDb, m: &QryMigration, what: &str, out: To) -> bool {
        if !self.check_migration_text(m, what, out) {
            return false;
        }
        let h = s.db.as_ref().expect("an open schema");
        if let Err((_, msg)) = h.exec(b"BEGIN") {
            self.out(out).error(m.loc, format!("BEGIN failed: {}", msg.unwrap_or_default()));
            return false;
        }
        let fail = |me: &mut Self, loc: Loc, text: String| -> bool {
            me.out(out).error(loc, text);
            let _ = h.exec(b"ROLLBACK");
            false
        };
        for e in &m.ensures {
            let cols = read_columns(h, &e.table);
            if cols.is_empty() {
                return fail(self, e.loc, format!("{what}: ensure column {}.{}: there is no table {} at this point of the chain", e.table, e.column, e.table));
            }
            if cols.iter().any(|c| upper_of(&c.name) == upper_of(&e.column)) {
                continue;
            }
            let alter = format!("ALTER TABLE {} ADD COLUMN {} {}", quote_ident(&e.table), quote_ident(&e.column), e.decl);
            // The file it is for has rows, and SQLite refuses some columns only then: the
            // same ALTER on the table with a row in it, undone after.
            {
                let (mut notnull, mut dflt, mut bad_default) = (false, false, false);
                let mut depth = 0;
                let dtoks = sql_tokens(&e.decl);
                for k in 0..dtoks.len() {
                    if is_p(&dtoks[k], "(") {
                        depth += 1;
                    } else if is_p(&dtoks[k], ")") {
                        depth -= 1;
                    }
                    // Only the constraint NOT NULL, at constraint level (dilc review pass 2).
                    notnull = notnull || (depth == 0 && is_kw(&dtoks[k], "NOT") && k + 1 < dtoks.len() && is_kw(&dtoks[k + 1], "NULL"));
                    if !is_kw(&dtoks[k], "DEFAULT") {
                        continue;
                    }
                    dflt = true;
                    // Said textually too (dilc review 2026-10-18).
                    if k + 1 < dtoks.len() && (is_p(&dtoks[k + 1], "(") || ["CURRENT_TIME", "CURRENT_DATE", "CURRENT_TIMESTAMP"].iter().any(|w| is_kw(&dtoks[k + 1], w))) {
                        bad_default = true;
                    }
                }
                if notnull && !dflt {
                    return fail(self, e.loc, format!("{what}: ensure column {}.{} is NOT NULL with no default, which SQLite cannot add to a table that has rows", e.table, e.column));
                }
                if bad_default {
                    return fail(
                        self,
                        e.loc,
                        format!(
                            "{what}: ensure column {}.{}: a default of CURRENT_TIME, CURRENT_DATE, CURRENT_TIMESTAMP or a parenthesised expression cannot be ADDed to a table that has rows",
                            e.table, e.column
                        ),
                    );
                }
                let probe = format!("SAVEPOINT dilc_probe; INSERT INTO {} DEFAULT VALUES", quote_ident(&e.table));
                if h.exec(&sb(&probe)).is_ok()
                    && let Err((_, msg)) = h.exec(&sb(&alter))
                {
                    let why = msg.unwrap_or_else(|| sql_error(h));
                    let _ = h.exec(b"ROLLBACK TO dilc_probe; RELEASE dilc_probe");
                    return fail(self, e.loc, format!("{what}: ensure column {}.{} does not run on a table with rows: {why}{} ({alter})", e.table, e.column, engine_note()));
                }
                let _ = h.exec(b"ROLLBACK TO dilc_probe; RELEASE dilc_probe");
            }
            if let Err((_, msg)) = h.exec(&sb(&alter)) {
                let why = match msg {
                    Some(m) => m + &engine_note(),
                    None => sql_error(h),
                };
                return fail(self, e.loc, format!("{what}: ensure column {}.{} does not run: {why} ({alter})", e.table, e.column));
            }
        }
        if !m.sql.is_empty()
            && let Err((_, msg)) = h.exec(&sb(&m.sql))
        {
            let why = match msg {
                Some(x) => x + &engine_note(),
                None => sql_error(h),
            };
            return fail(self, m.loc, format!("{what} does not run: {why} (it runs inside a transaction of its own, so it says neither BEGIN nor COMMIT)"));
        }
        if db.versions_column.set {
            let (t, c) = (quote_ident(&db.versions_table.v), quote_ident(&db.versions_column.v));
            let bump = format!("CREATE TABLE IF NOT EXISTS {t}({c} INTEGER PRIMARY KEY); DELETE FROM {t}; INSERT INTO {t}({c}) VALUES ({})", m.version);
            if let Err((_, msg)) = h.exec(&sb(&bump)) {
                let why = msg.unwrap_or_else(|| sql_error(h));
                return fail(
                    self,
                    db.versions_column.loc,
                    format!(
                        "{what}: its version cannot be recorded in {}.{}: {why} (a bump replaces the table's rows with one, its other columns taking their defaults)",
                        db.versions_table.v, db.versions_column.v
                    ),
                );
            }
        } else if db.versions_table.set {
            // DIL's own versions table: one row, REPLACEd.
            let bump = format!("INSERT OR REPLACE INTO {}(id, version) VALUES (1, {})", quote_ident(&db.versions_table.v), m.version);
            if let Err((_, msg)) = h.exec(&sb(&bump)) {
                let why = msg.unwrap_or_else(|| sql_error(h));
                return fail(self, db.versions_table.loc, format!("{what}: its version cannot be recorded in {}: {why}", db.versions_table.v));
            }
        }
        if let Err((_, msg)) = h.exec(b"COMMIT") {
            return fail(self, m.loc, format!("{what} leaves the transaction it runs in unable to commit: {} (does it say COMMIT or ROLLBACK itself?)", msg.unwrap_or_default()));
        }
        true
    }

    /// The schema an old file climbs to and the one a fresh file gets have to be the same,
    /// but for what the Baseline allows.
    fn prove(&mut self, db: &QryDatabase, chain: &SchemaDb, base: &mut SchemaDb, out: To) {
        let a = facts_of(chain.db());
        let b = facts_of(base.db());
        let bl = &db.baseline;
        let at = bl.loc;
        let mut ok = true;
        let mut differ = |me: &mut Self, what: String| {
            me.out(out).error(at, format!("the Baseline and the migrations differ: {what}"));
            ok = false;
        };
        let allowed = |k: QryAllowKind, table: &str, name: &str| -> bool {
            for x in &bl.allows {
                if x.kind == k && upper_of(&x.table) == upper_of(table) && upper_of(&x.name) == upper_of(name) {
                    x.used.set(true);
                    return true;
                }
            }
            false
        };
        let old_file = "the migrations give an old file ";
        let fresh = "the Baseline gives a fresh file ";
        for (key, ta) in &a.tables {
            let Some(tb) = b.tables.get(key) else {
                if !allowed(QryAllowKind::Table, &ta.name, "") {
                    differ(self, format!("{old_file}a table {}, and the Baseline makes none (`allow extra table {}` if that is meant)", ta.name, ta.name));
                }
                continue;
            };
            for ca in &ta.cols {
                let Some(cb) = tb.cols.iter().rev().find(|c| upper_of(&c.name) == upper_of(&ca.name)) else {
                    if !allowed(QryAllowKind::Column, &ta.name, &ca.name) {
                        differ(
                            self,
                            format!("{old_file}a column {}.{}, and the Baseline's {} has none (`allow extra column {}.{}` if that is meant)", ta.name, ca.name, ta.name, ta.name, ca.name),
                        );
                    } else if ca.notnull && ca.dflt.is_empty() {
                        differ(self, format!("the extra column {}.{} is NOT NULL with no default, so an INSERT written for a fresh file fails on an old one", ta.name, ca.name));
                    }
                    // An allowed extra still changes the columns' positions on an old file
                    // (dilc review 2026-10-18).
                    base.order_differs.insert(key.clone());
                    continue;
                };
                let col = format!("{}.{}", ta.name, ca.name);
                if ca.decl != cb.decl {
                    differ(self, format!("{col} is declared `{}` by the migrations and `{}` by the Baseline", ca.decl, cb.decl));
                }
                if ca.dflt != cb.dflt {
                    let n = |s: &str| if s.is_empty() { "none".to_string() } else { s.to_string() };
                    differ(self, format!("{col}'s default is {} by the migrations and {} by the Baseline", n(&ca.dflt), n(&cb.dflt)));
                }
                if ca.notnull != cb.notnull {
                    differ(
                        self,
                        format!("{col} is {}NOT NULL by the migrations and {}by the Baseline", if ca.notnull { "" } else { "not " }, if cb.notnull { "" } else { "not " }),
                    );
                }
                if ca.pk != cb.pk {
                    let a1 = if ca.pk != 0 { format!("column {} of the primary key", ca.pk) } else { "not in the primary key".into() };
                    let b1 = if cb.pk != 0 { format!("column {} of it", cb.pk) } else { "not in it".into() };
                    differ(self, format!("{col} is {a1} by the migrations and {b1} by the Baseline"));
                }
                // What table_info does not show (dilc review 2026-10-19).
                if ca.collate != cb.collate {
                    let n = |s: &str| if s.is_empty() { "BINARY".to_string() } else { s.to_string() };
                    differ(self, format!("{col} is COLLATE {} by the migrations and COLLATE {} by the Baseline", n(&ca.collate), n(&cb.collate)));
                }
                if ca.checks != cb.checks {
                    let n = |s: &str| if s.is_empty() { "none".to_string() } else { format!("({s})") };
                    differ(self, format!("{col}'s CHECK is {} by the migrations and {} by the Baseline", n(&ca.checks), n(&cb.checks)));
                }
                if ca.hidden != cb.hidden || ca.generated != cb.generated {
                    let n = |s: &str| if s.is_empty() { "a plain column".to_string() } else { format!("GENERATED AS {s}") };
                    differ(self, format!("{col} is {} by the migrations and {} by the Baseline", n(&ca.generated), n(&cb.generated)));
                }
            }
            for cb in &tb.cols {
                if !ta.cols.iter().any(|c| upper_of(&c.name) == upper_of(&cb.name)) {
                    differ(self, format!("{fresh}a column {}.{} that the migrations never add", tb.name, cb.name));
                }
            }
            // The order of the columns both have.
            let oa: Vec<String> = ta.cols.iter().flat_map(|c| tb.cols.iter().filter(move |d| upper_of(&c.name) == upper_of(&d.name)).map(move |_| upper_of(&c.name))).collect();
            let ob: Vec<String> = tb.cols.iter().flat_map(|c| ta.cols.iter().filter(move |d| upper_of(&c.name) == upper_of(&d.name)).map(move |_| upper_of(&c.name))).collect();
            if oa != ob {
                base.order_differs.insert(key.clone());
            }
            let not = |x: bool| if x { "" } else { "not " };
            let is = |x: bool| if x { "is" } else { "is not" };
            if ta.autoinc != tb.autoinc {
                differ(self, format!("{} is {}AUTOINCREMENT by the migrations and {}by the Baseline", ta.name, not(ta.autoinc), not(tb.autoinc)));
            }
            if ta.without_rowid != tb.without_rowid {
                differ(self, format!("{} is {}WITHOUT ROWID by the migrations and {} by the Baseline", ta.name, not(ta.without_rowid), is(tb.without_rowid)));
            }
            if ta.strict != tb.strict {
                differ(self, format!("{} is {}STRICT by the migrations and {} by the Baseline", ta.name, not(ta.strict), is(tb.strict)));
            }
            for (x, y, what) in [(&ta.fks, &tb.fks, "foreign key"), (&ta.keys, &tb.keys, "key constraint"), (&ta.checks, &tb.checks, "CHECK constraint")] {
                for v in x {
                    if !y.contains(v) {
                        differ(self, format!("{old_file}{}'s {what} {v}, which the Baseline's lacks", ta.name));
                    }
                }
                for v in y {
                    if !x.contains(v) {
                        differ(self, format!("{fresh}{}'s {what} {v}, which the migrations' lacks", tb.name));
                    }
                }
            }
        }
        for (key, t) in &b.tables {
            if !a.tables.contains_key(key) {
                differ(self, format!("{fresh}a table {} that the migrations never make", t.name));
            }
        }
        for (key, ia) in &a.indexes {
            let Some(ib) = b.indexes.get(key) else {
                if !allowed(QryAllowKind::Index, "", &ia.name) {
                    differ(self, format!("{old_file}an index {}, and the Baseline makes none (`allow extra index {}` if that is meant)", ia.name, ia.name));
                }
                continue;
            };
            if upper_of(&ia.table) != upper_of(&ib.table) || ia.shape != ib.shape {
                differ(self, format!("the index {} is {} {} by the migrations and {} {} by the Baseline", ia.name, ia.table, ia.shape, ib.table, ib.shape));
            }
        }
        for (key, ib) in &b.indexes {
            if !a.indexes.contains_key(key) {
                differ(self, format!("{fresh}an index {} that the migrations never make", ib.name));
            }
        }
        for (key, sa) in &a.others {
            match b.others.get(key) {
                None => differ(self, format!("{old_file}a {key} that the Baseline does not make")),
                Some(sb2) if sb2 != sa => differ(self, format!("the {key} is not the same in the migrations and in the Baseline")),
                Some(_) => {}
            }
        }
        for key in b.others.keys() {
            if !a.others.contains_key(key) {
                differ(self, format!("{fresh}a {key} that the migrations never make"));
            }
        }
        for x in &bl.allows {
            if !x.used.get() {
                let what = match x.kind {
                    QryAllowKind::Column => format!("the column {}.{}", x.table, x.name),
                    QryAllowKind::Index => format!("the index {}", x.name),
                    QryAllowKind::Table => format!("the table {}", x.table),
                };
                self.out(out).warn(x.loc, format!("this `allow` line allows nothing: {what} is not something the migrations have and the Baseline lacks"));
            }
        }
        if !ok {
            base.ok = false;
        }
    }

    /// A migration cannot hold what SQLite refuses inside a transaction, or what it
    /// silently ignores there.
    fn check_migration_text(&mut self, m: &QryMigration, what: &str, out: To) -> bool {
        // SQLite 3.22 reads a bare TRUE or FALSE after DEFAULT as a name (dilc review
        // 2026-10-19).
        if qry_sqlite_is_android() {
            let bool_default = |me: &mut Self, sql: &str, at: Loc| -> bool {
                let t = sql_tokens(sql);
                for i in 0..t.len().saturating_sub(1) {
                    if is_kw(&t[i], "DEFAULT") && !t[i + 1].quoted && (is_kw(&t[i + 1], "TRUE") || is_kw(&t[i + 1], "FALSE")) {
                        let v = if is_kw(&t[i + 1], "TRUE") { "1" } else { "0" };
                        let up = &t[i + 1].up;
                        me.out(out).error(
                            at,
                            format!("{what} says DEFAULT {up}, which SQLite 3.22 (Android 9's, for an app built `SQLITE system`) reads as the text '{up}' and newer engines as {v}: write DEFAULT {v}"),
                        );
                        return false;
                    }
                }
                true
            };
            for e in &m.ensures {
                if !bool_default(self, &e.decl, e.loc) {
                    return false;
                }
            }
            if !bool_default(self, &m.sql, m.loc) {
                return false;
            }
        }
        let toks = sql_tokens(&m.sql);
        for i in 0..toks.len() {
            if is_kw(&toks[i], "VACUUM") {
                self.out(out).error(m.loc, format!("{what} holds VACUUM, which SQLite refuses inside a transaction, and every migration runs in one"));
                return false;
            }
            if is_kw(&toks[i], "PRAGMA") && i + 1 < toks.len() && ["JOURNAL_MODE", "FOREIGN_KEYS", "MAIN", "TEMP"].contains(&toks[i + 1].up.as_str()) {
                let mut j = i + 1;
                if toks[j].up == "MAIN" || toks[j].up == "TEMP" {
                    j += 2; // schema '.' name
                }
                if j < toks.len() && toks[j].up == "JOURNAL_MODE" {
                    self.out(out).error(m.loc, format!("{what} sets PRAGMA journal_mode, which does nothing inside a transaction, and every migration runs in one"));
                    return false;
                }
                // Just as dead (dilc review 2026-10-19).
                if j < toks.len() && toks[j].up == "FOREIGN_KEYS" {
                    self.out(out).error(
                        m.loc,
                        format!(
                            "{what} sets PRAGMA foreign_keys, which does nothing inside a transaction, and every migration runs in one (migrate() turns foreign keys off around each step itself; the app turns them on when it opens the database)"
                        ),
                    );
                    return false;
                }
            }
        }
        true
    }

    fn create_described(&mut self, s: &mut SchemaDb, t: &QryTable, out: To) {
        let mut sql = format!("CREATE TABLE {} (", quote_ident(&t.name));
        let mut keys = String::new();
        for (i, c) in t.columns.iter().enumerate() {
            if i > 0 {
                sql += ", ";
            }
            sql += &format!("{} {}", quote_ident(&c.name), sql_type_of(c.ty));
            if c.key {
                if !keys.is_empty() {
                    keys += ", ";
                }
                keys += &quote_ident(&c.name);
            }
        }
        if !keys.is_empty() {
            sql += &format!(", PRIMARY KEY ({keys})");
        }
        // `unique` on a column and `unique (a, b)` lines (dilc review 2026-10-19).
        for c in t.columns.iter().filter(|c| c.unique) {
            sql += &format!(", UNIQUE ({})", quote_ident(&c.name));
        }
        for u in &t.uniques {
            let cols: Vec<String> = u.columns.iter().map(|c| quote_ident(c)).collect();
            sql += &format!(", UNIQUE ({})", cols.join(", "));
        }
        sql.push(')');
        if let Err((_, msg)) = s.db().exec(&sb(&sql)) {
            self.out(out).error(t.loc, format!("table {} cannot be created from its description: {}", t.name, msg.unwrap_or_default()));
            s.ok = false;
        }
    }

    /// The source's unique indexes onto the described table (dilc review 2026-10-19,
    /// user's decision). One over a column the description leaves out is skipped.
    fn copy_unique_indexes(&mut self, s: &mut SchemaDb, t: &QryTable, src: &str) {
        let mut have: BTreeSet<Vec<String>> = unique_sets(s.db(), &t.name).iter().map(|u| upper_sorted(u)).collect();
        let src_sets = unique_sets(self.sources[src].db.as_ref().expect("an open source"), &t.name);
        for u in src_sets {
            let described = u.iter().all(|c| t.columns.iter().any(|dc| upper_of(&dc.name) == upper_of(c)));
            if !described || !have.insert(upper_sorted(&u)) {
                continue;
            }
            let cols: Vec<String> = u.iter().map(|c| quote_ident(c)).collect();
            let make = format!("CREATE UNIQUE INDEX {} ON {} ({})", quote_ident(&format!("dilc_src_{}", self.unique_made)), quote_ident(&t.name), cols.join(", "));
            self.unique_made += 1;
            let _ = s.db().exec(&sb(&make));
            if let Some(c) = &s.chain {
                let _ = c.db().exec(&sb(&make));
            }
        }
    }

    // ---- sources ----

    fn load_source(&mut self, path: &str, loc: Loc, out: To) -> bool {
        if let Some(s) = self.sources.get(path) {
            return s.db.is_some();
        }
        let mut s = SourceDb { db: None, error: String::new(), user_version: 0 };
        if ends_with_ci(path, ".sql") {
            match std::fs::read(path) {
                Err(_) => s.error = format!("cannot read {path}"),
                Ok(text) => match engine().open(b":memory:") {
                    Err(_) => s.error = "cannot open an in-memory database".into(),
                    Ok(h) => match h.exec(&text) {
                        Err((_, msg)) => s.error = format!("{path} does not run: {}", msg.unwrap_or_default()),
                        Ok(()) => s.db = Some(h),
                    },
                },
            }
        } else {
            match engine().open_v2(&sb(&file_uri(path)), SQLITE_OPEN_READONLY | SQLITE_OPEN_URI) {
                Err((_, msg)) => s.error = format!("cannot open {path} ({})", if msg.is_empty() { "?".into() } else { msg + &engine_note() }),
                Ok(h) => {
                    // Opening is lazy: this is what finds out it is not a database.
                    let fine = match h.prepare(b"SELECT count(*) FROM sqlite_master") {
                        Ok(Some(mut st)) => st.step() == SQLITE_ROW,
                        _ => false,
                    };
                    if !fine {
                        s.error = format!("{path} is not a SQLite database ({})", sql_error(&h));
                    } else {
                        s.db = Some(h);
                    }
                }
            }
        }
        if let Some(h) = &s.db
            && let Ok(Some(mut st)) = h.prepare(b"PRAGMA user_version")
            && st.step() == SQLITE_ROW
        {
            s.user_version = st.column_int64(0);
        }
        let ok = s.db.is_some();
        if !ok {
            let e = s.error.clone();
            self.out(out).error(loc, e);
        }
        self.sources.insert(path.into(), s);
        ok
    }

    fn compare_sources(&mut self, r: QryDbRef, db: &QryDatabase, s: &mut SchemaDb, out: To) {
        let max_version = db.migrations.iter().map(|m| m.version).max().unwrap_or(0).max(0);
        for (ti, t) in db.tables.iter().enumerate() {
            let src = if t.source.set { &t.source } else { &db.source };
            if !src.set {
                continue;
            }
            let path = join_path(&db.dir, &src.v);
            if !self.load_source(&path, src.loc, out) {
                s.ok = false;
                continue;
            }
            let (user_version, have) = {
                let sd = &self.sources[&path];
                (sd.user_version, read_columns(sd.db.as_ref().expect("open"), &t.name))
            };
            // A version the migrations do not account for: the database is someone else's.
            if !db.migrations.is_empty() && !db.versions_table.set && user_version > max_version {
                self.out(out).error(
                    src.loc,
                    format!(
                        "the source {} is at user_version {user_version}, which this Database's migrations (up to {max_version}) do not account for; a database another program owns wants `versions: table \"...\"` so the migrations keep their count of their own",
                        src.v
                    ),
                );
                s.ok = false;
            }
            // Kept only when the source has the table.
            if !have.is_empty() {
                self.source_cols.insert((r, ti), SourceCols { cols: have.clone(), source: path.clone() });
            }
            let report = |me: &mut Self, s: &mut SchemaDb, msg: String| {
                if t.force {
                    if !t.unchecked {
                        me.out(out).warn(t.loc, format!("{msg} (forced: `force` turns this into a warning)"));
                    }
                } else {
                    me.out(out).error(t.loc, format!("{msg}; fix the description, or say `force` to make it a warning"));
                    s.ok = false;
                }
            };
            if have.is_empty() {
                report(self, s, format!("the source {} has no table called {}", src.v, t.name));
                continue;
            }
            self.copy_unique_indexes(s, t, &path);
            // A `unique` the description says and the source does not have.
            {
                let mut src_sets: BTreeSet<Vec<String>> = unique_sets(self.sources[&path].db.as_ref().expect("open"), &t.name).iter().map(|u| upper_sorted(u)).collect();
                let pk: Vec<String> = have.iter().filter(|h| h.pk).map(|h| h.name.clone()).collect();
                if !pk.is_empty() {
                    src_sets.insert(upper_sorted(&pk));
                }
                for c in t.columns.iter().filter(|c| c.unique) {
                    if !src_sets.contains(&upper_sorted(std::slice::from_ref(&c.name))) {
                        report(self, s, format!("table {} says `unique` on {}, and the source has no unique index over exactly those columns", t.name, c.name));
                    }
                }
                for u in &t.uniques {
                    if !src_sets.contains(&upper_sorted(&u.columns)) {
                        report(self, s, format!("table {} says `unique ({})`, and the source has no unique index over exactly those columns", t.name, u.columns.join(", ")));
                    }
                }
            }
            for c in &t.columns {
                let Some(found) = have.iter().rev().find(|h| upper_of(&h.name) == upper_of(&c.name)) else {
                    report(self, s, format!("table {} describes a column {}, and the source has none", t.name, c.name));
                    continue;
                };
                if found.aff == Aff::None {
                    if !t.unchecked {
                        self.out(out).warn(
                            c.loc,
                            format!(
                                "the column {}.{} is declared with no type in the source, so any type matches; the description is all that says it is {} (`unchecked` on the table silences this)",
                                t.name,
                                c.name,
                                qcol_type_name(c.ty)
                            ),
                        );
                    }
                    continue;
                }
                if !type_matches(c.ty, found.aff) {
                    let decl = if found.decl.is_empty() { String::new() } else { format!("{}, which is ", found.decl) };
                    report(self, s, format!("table {} describes {} as {}, and the source declares it {decl}{}", t.name, c.name, qcol_type_name(c.ty), aff_name(found.aff)));
                }
            }
        }
    }
}

pub fn read_migrated(s: &mut SchemaDb) {
    let mut names = Vec::new();
    each_row(s.db(), "SELECT name FROM sqlite_master WHERE type IN ('table','view') AND name NOT LIKE 'sqlite_%'", |st| {
        if let Some(n) = col_text(st, 0) {
            names.push(n);
        }
    });
    s.migrated.extend(names);
}

/// The schema, in SQLite, and every query prepared against it. The context files'
/// Databases come in `sema.context` (`--with`).
pub fn qry_check(f: &mut QryFile, d: &mut Diags, sema: &QrySemaOptions) -> bool {
    let mut c = Checker {
        f,
        d,
        opt: sema,
        quiet: Diags::new(""),
        schemas: HashMap::new(),
        sources: HashMap::new(),
        source_cols: HashMap::new(),
        said_broken: HashSet::new(),
        unique_made: 0,
    };
    c.run()
}

