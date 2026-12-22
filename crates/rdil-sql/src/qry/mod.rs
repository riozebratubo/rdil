//! The runtime under a compiled .qry file (DIL's dil_sql_qry.h/.cpp): what every query
//! gives back ([`Outcome`]), the statement a run comes to ([`Assembly`]: text with `?N`
//! marks and the values beside them), a cached run of it ([`Run`], [`execute`]), the
//! statements a table's columns write ([`Columns`], [`Batch`]), and a Database block's
//! migrations, schema check and the string-keyed registry. rdilc's .qry back end writes its
//! structs against this.
//!
//! Nothing panics: every way a run can go wrong is a [`Failure`] on the outcome.

pub mod map;
pub mod worker;

use crate::{code, Database, Statement};
use rdil_sqlite::sql_gen as sqlgen;
use std::collections::{BTreeSet, HashMap};
use std::sync::Mutex;

pub use map::{Cell, Entity, FromCell, SqlEnum, ToBind};
pub use worker::{fail_outcome, in_flight, pump, release_connections, run_async, set_worker_idle_ms, submit, Handle, Home, Job, Node, Target};

// ---- what can go wrong ----

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Failure {
    #[default]
    None,
    /// a property with no default was never set
    MissingField,
    /// a `require` line was false
    Require,
    /// the registry was given a property the query does not name
    UnknownField,
    /// ...or a string that is not the property's type
    BadField,
    /// the registry knows no query by that id
    NoQuery,
    /// ...or one that takes an object, which a string-keyed run cannot pass
    Instance,
    NotOpen,
    /// SQLITE_BUSY / SQLITE_LOCKED
    Busy,
    /// a UNIQUE, NOT NULL, FOREIGN KEY or CHECK
    Constraint,
    /// anything else SQLite refuses
    Sql,
    /// the statement returned another number of columns than the query was built for
    BadColumn,
    /// a migration did not run, or cannot run here
    Migration,
    /// check_schema() found the database is not what was described
    Schema,
}

/// "require", "constraint", ...: short, lower case, for a log or a screen.
pub fn failure_name(f: Failure) -> &'static str {
    match f {
        Failure::None => "none",
        Failure::MissingField => "missing field",
        Failure::Require => "require",
        Failure::UnknownField => "unknown field",
        Failure::BadField => "bad field",
        Failure::NoQuery => "no such query",
        Failure::Instance => "takes an instance",
        Failure::NotOpen => "not open",
        Failure::Busy => "busy",
        Failure::Constraint => "constraint",
        Failure::Sql => "sql",
        Failure::BadColumn => "bad column",
        Failure::Migration => "migration",
        Failure::Schema => "schema",
    }
}

// ---- what comes back ----

/// The facts every query gives, whatever its payload.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    pub success: bool,
    pub failure: Failure,
    /// SQLite's primary code when it refused, else 0
    pub sqlite_code: i32,
    /// names the clause, the property or SQLite's text
    pub message: String,
    /// rows this statement inserted, updated or deleted (migrate(): the migrations it ran)
    pub changes: i32,
    /// the new rowid of an INSERT; 0 when it inserted none
    pub last_rowid: i64,
    pub elapsed_us: i64,
    /// rows a `returns: list` / `one` came back with, or that `into model` merged
    pub row_count: i64,
}

impl Outcome {
    /// One line for a screen or a log.
    pub fn summary(&self) -> String {
        if self.success {
            let mut s = "ok".to_string();
            if !self.message.is_empty() {
                s += &format!(": {}", self.message);
            } else if self.changes != 0 {
                s += &format!(", {} {}", self.changes, if self.changes == 1 { "row" } else { "rows" });
            }
            if self.last_rowid != 0 {
                s += &format!(", rowid {}", self.last_rowid);
            }
            s += &format!(", {} us", self.elapsed_us);
            return s;
        }
        let mut s = failure_name(self.failure).to_string();
        if !self.message.is_empty() {
            s += &format!(": {}", self.message);
        }
        s
    }
}

/// What the registry gives back: the facts, and the scalar (if any) as text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextResult {
    pub outcome: Outcome,
    pub text: String,
    pub has_text: bool,
    /// for `returns: exists`
    pub exists: bool,
}

impl std::ops::Deref for TextResult {
    type Target = Outcome;
    fn deref(&self) -> &Outcome {
        &self.outcome
    }
}
impl std::ops::DerefMut for TextResult {
    fn deref_mut(&mut self) -> &mut Outcome {
        &mut self.outcome
    }
}

/// What check_schema() gives back: `problems` names every difference.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CheckResult {
    pub outcome: Outcome,
    pub problems: Vec<String>,
}

impl std::ops::Deref for CheckResult {
    type Target = Outcome;
    fn deref(&self) -> &Outcome {
        &self.outcome
    }
}
impl std::ops::DerefMut for CheckResult {
    fn deref_mut(&mut self) -> &mut Outcome {
        &mut self.outcome
    }
}

// ---- values, as the generated code reads them ----

/// A property's value in an expression: what it holds, or its default when unset.
pub fn val<T: Clone + Default>(o: &Option<T>) -> T {
    o.clone().unwrap_or_default()
}
pub fn len_str(o: &Option<String>) -> i64 {
    o.as_ref().map_or(0, |s| s.len() as i64)
}
pub fn len_list<T>(o: &Option<Vec<T>>) -> i64 {
    o.as_ref().map_or(0, |v| v.len() as i64)
}
/// Integer division and remainder that cannot fault: by zero, and i64::MIN / -1, answer 0.
pub fn idiv(a: i64, b: i64) -> i64 {
    if b == 0 || (b == -1 && a == i64::MIN) { 0 } else { a / b }
}
pub fn imod(a: i64, b: i64) -> i64 {
    if b == 0 || b == -1 { 0 } else { a % b }
}
/// +, - and * of ints, and a minus, wrapping as a .dil's ints do.
pub fn iadd(a: i64, b: i64) -> i64 {
    a.wrapping_add(b)
}
pub fn isub(a: i64, b: i64) -> i64 {
    a.wrapping_sub(b)
}
pub fn imul(a: i64, b: i64) -> i64 {
    a.wrapping_mul(b)
}
pub fn ineg(a: i64) -> i64 {
    a.wrapping_neg()
}
pub fn rdiv(a: f64, b: f64) -> f64 {
    if b == 0.0 { 0.0 } else { a / b }
}

/// %.17g, as C prints it.
fn g17(v: f64) -> String {
    if v == 0.0 {
        return if v.is_sign_negative() { "-0".into() } else { "0".into() };
    }
    let exp = v.abs().log10().floor() as i32;
    if !(-5..17).contains(&exp) {
        let s = format!("{:.16e}", v);
        let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
        let m = if m.contains('.') { m.trim_end_matches('0').trim_end_matches('.') } else { m };
        let e: i32 = e.parse().unwrap_or(0);
        return format!("{m}e{}{:02}", if e < 0 { '-' } else { '+' }, e.abs());
    }
    let decimals = (16 - exp).max(0) as usize;
    let s = format!("{v:.decimals$}");
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
}

/// A real as SQL text, with a decimal point so SQLite reads it as one.
pub fn real_text(v: f64) -> String {
    if !v.is_finite() {
        return "0.0".into();
    }
    let s = g17(v);
    if s.contains(['.', 'e', 'E']) { s } else { s + ".0" }
}

// ---- a statement, as it is assembled ----

/// One value a statement is bound with.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Bind {
    #[default]
    Null,
    Int(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

/// How long a list may be and still be written a mark a value. SQLite before 3.32 takes
/// 999 marks in a statement, and that is the engine an `SQLITE system` app meets on Android
/// 9 to 11 -- and its preview, built like it (`engine322`): past this many there, the values
/// are written into the text as literals, which no limit counts. The bundled engine takes
/// 32766 marks and keeps them.
const LIST_MARKS_UP_TO: usize = if cfg!(any(feature = "engine322", all(target_os = "android", feature = "system"))) { 64 } else { usize::MAX };

/// The text of a query and its binds: each bind writes `?N`, N the order it landed in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Assembly {
    sql: String,
    binds: Vec<Bind>,
    update_first: String,
    update_first_binds: i32,
    varies: bool,
}

fn int_literal(v: i64) -> String {
    if v == i64::MIN { "(-9223372036854775807-1)".into() } else { v.to_string() }
}

fn real_literal(v: f64) -> String {
    if v.is_nan() {
        "NULL".into()
    } else if v == f64::INFINITY {
        "9e999".into()
    } else if v == f64::NEG_INFINITY {
        "-9e999".into()
    } else {
        real_text(v)
    }
}

fn text_literal(v: &str) -> Option<String> {
    (!v.contains('\0')).then(|| format!("'{}'", v.replace('\'', "''")))
}

impl Assembly {
    pub fn new() -> Assembly {
        Assembly { update_first_binds: -1, ..Default::default() }
    }
    pub fn text(&mut self, s: &str) {
        self.sql.push_str(s);
    }
    fn push(&mut self, b: Bind) {
        self.binds.push(b);
        self.sql.push('?');
        self.sql.push_str(&self.binds.len().to_string());
    }
    pub fn bind(&mut self, b: Bind) {
        self.push(b);
    }
    pub fn bind_null(&mut self) {
        self.push(Bind::Null);
    }
    pub fn bind_int(&mut self, v: Option<i64>) {
        self.push(v.map_or(Bind::Null, Bind::Int));
    }
    pub fn bind_int_as_text(&mut self, v: Option<i64>) {
        self.push(v.map_or(Bind::Null, |v| Bind::Text(v.to_string())));
    }
    pub fn bind_real(&mut self, v: Option<f64>) {
        self.push(v.map_or(Bind::Null, Bind::Real));
    }
    pub fn bind_real_as_text(&mut self, v: Option<f64>) {
        self.push(v.map_or(Bind::Null, |v| Bind::Text(real_text(v))));
    }
    pub fn bind_bool(&mut self, v: Option<bool>) {
        self.push(v.map_or(Bind::Null, |b| Bind::Int(b as i64)));
    }
    pub fn bind_text(&mut self, v: Option<&str>) {
        self.push(v.map_or(Bind::Null, |s| Bind::Text(s.to_string())));
    }
    /// A member's value, by its type (a number, bool, enum, string, bytes or an Option).
    pub fn bind_value<T: ToBind + ?Sized>(&mut self, v: &T) {
        self.push(v.to_bind(false));
    }
    /// ...with an enum written as its name, an int or a real as text.
    pub fn bind_value_text<T: ToBind + ?Sized>(&mut self, v: &T) {
        self.push(v.to_bind_text());
    }
    fn list<T>(&mut self, v: Option<&[T]>, one: impl Fn(&mut Assembly, &T), literal: impl Fn(&T) -> Option<String>) {
        let Some(v) = v else {
            self.bind_null();
            return;
        };
        self.varies = true; // a mark per value: the text follows the length
        if v.is_empty() {
            self.sql.push_str("SELECT NULL WHERE 0");
            return;
        }
        for (i, x) in v.iter().enumerate() {
            if i > 0 {
                self.sql.push(',');
            }
            #[allow(clippy::absurd_extreme_comparisons)] // the bundled engine's bound is usize::MAX
            let as_literals = v.len() > LIST_MARKS_UP_TO;
            match as_literals.then(|| literal(x)).flatten() {
                Some(l) => self.sql.push_str(&l),
                None => one(self, x),
            }
        }
    }
    /// `IN ({ids})`: one mark per element (an empty list, none: `IN ()` is false); an unset
    /// list binds a single NULL.
    pub fn bind_ints(&mut self, v: Option<&[i64]>) {
        self.list(v, |a, x| a.bind_int(Some(*x)), |x| Some(int_literal(*x)));
    }
    pub fn bind_reals(&mut self, v: Option<&[f64]>) {
        self.list(v, |a, x| a.bind_real(Some(*x)), |x| Some(real_literal(*x)));
    }
    pub fn bind_texts(&mut self, v: Option<&[String]>) {
        self.list(v, |a, x| a.bind_text(Some(x)), |x| text_literal(x));
    }
    pub fn sql(&self) -> &str {
        &self.sql
    }
    pub fn bind_count(&self) -> usize {
        self.binds.len()
    }
    pub fn varies(&self) -> bool {
        self.varies
    }
    pub fn binds(&self) -> &[Bind] {
        &self.binds
    }
    pub fn add_bind_raw(&mut self, b: Bind) {
        self.binds.push(b);
    }
    /// SQLite 3.22's upsert: an UPDATE run first (`binds` of the binds are its), the INSERT
    /// when it changed nothing.
    pub fn set_update_first(&mut self, s: String, binds: i32) {
        self.update_first = s;
        self.update_first_binds = binds;
    }
    pub fn update_first(&self) -> &str {
        &self.update_first
    }
}

/// When a run started.
#[derive(Clone, Copy, Debug)]
pub struct Clock(std::time::Instant);

impl Default for Clock {
    fn default() -> Self {
        Clock::new()
    }
}

impl Clock {
    pub fn new() -> Clock {
        Clock(std::time::Instant::now())
    }
    pub fn elapsed_us(&self) -> i64 {
        self.0.elapsed().as_micros() as i64
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScalarKind {
    #[default]
    None,
    Int,
    Real,
    Text,
    Bool,
}

/// The first column of the first row, when a query returns one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scalar {
    /// a row, and a value in it that is not NULL
    pub has: bool,
    pub i: i64,
    pub r: f64,
    pub s: String,
}

pub fn set_failure(o: &mut Outcome, c: &Clock, why: Failure, message: impl Into<String>) {
    o.success = false;
    o.failure = why;
    o.message = message.into();
    o.elapsed_us = c.elapsed_us();
}

fn fail_from_sqlite(o: &mut Outcome, c: &Clock, sqlite_code: i32, text: &str) {
    let code = if sqlite_code != 0 { sqlite_code } else { code::ERROR };
    let why = match code {
        code::BUSY | code::LOCKED => Failure::Busy,
        code::CONSTRAINT => Failure::Constraint,
        _ => Failure::Sql,
    };
    set_failure(o, c, why, text);
    o.sqlite_code = code;
}

// ---- the statement cache, on the connection ----

/// Which column feeds which member, when the columns are known only at run time: a
/// column's name, the slot the generated assign function switches on, the member it
/// feeds (rules for one member compete: the highest order wins), the position of its
/// `map` line, and whether it is a `map natural` rule (set before every explicit line).
#[derive(Clone, Copy, Debug)]
pub struct NameRule {
    pub column: &'static str,
    pub slot: i16,
    pub member: i16,
    pub order: i16,
    pub natural: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Assign {
    pub column: i16,
    pub slot: i16,
}

struct Cached {
    st: Option<Statement>,
    pinned: bool,
    used: u64,
    plan: Option<Vec<Assign>>,
}

/// Prepared statements kept with the connection: a checked query's (pinned: at most a few
/// dozen forms) and, least recently used first up to a cap, the unchecked ones.
#[derive(Default)]
struct StatementCache {
    map: HashMap<(usize, String), Cached>,
    tick: u64,
}

const UNCHECKED_CAP: usize = 32;

impl StatementCache {
    fn evict(&mut self) {
        loop {
            let loose = self.map.values().filter(|c| !c.pinned).count();
            if loose <= UNCHECKED_CAP {
                return;
            }
            let oldest = self.map.iter().filter(|(_, c)| !c.pinned && c.st.is_some()).min_by_key(|(_, c)| c.used).map(|(k, _)| k.clone());
            match oldest {
                Some(k) => {
                    self.map.remove(&k);
                }
                None => return,
            }
        }
    }
}

fn cache_of(db: &mut Database) -> &mut StatementCache {
    let has = db.extra_mut().is_some_and(|e| e.is::<StatementCache>());
    if !has {
        db.set_extra(Some(Box::new(StatementCache::default())));
    }
    db.extra_mut().and_then(|e| e.downcast_mut::<StatementCache>()).expect("set above")
}

/// One run of a statement (taken out of the connection's cache while it runs, put back
/// by finish(); a second run of the same text meanwhile prepares its own).
///
/// ```ignore
/// let mut run = Run::new(db, &a, &mut o, &clk, pinned, owner);
/// if !run.ok() { return }
/// while run.step(db) { use(run.statement()) }
/// run.finish(db, &mut o);
/// ```
pub struct Run {
    key: Option<(usize, String)>,
    st: Option<Statement>,
    plan: Option<Vec<Assign>>,
    ok: bool,
    done: bool,
    finished: bool,
    total_before: i64,
    clk: Clock,
}

impl Run {
    pub fn new(db: &mut Database, a: &Assembly, o: &mut Outcome, c: &Clock, pinned: bool, owner: usize) -> Run {
        let mut run = Run { key: None, st: None, plan: None, ok: false, done: false, finished: false, total_before: 0, clk: *c };
        if !db.is_open() {
            set_failure(o, c, Failure::NotOpen, "the database is not open");
            run.finished = true;
            return run;
        }
        db.forget_last_insert_rowid();
        run.total_before = db.total_changes();
        let key = (owner, a.sql().to_string());
        let taken = {
            let cache = cache_of(db);
            cache.tick += 1;
            let tick = cache.tick;
            cache.map.get_mut(&key).and_then(|e| {
                e.used = tick;
                e.st.take().map(|s| (s, e.plan.clone()))
            })
        };
        let in_cache = cache_of(db).map.contains_key(&key);
        let (st, plan, cached) = match taken {
            Some((s, p)) => (s, p, true),
            None => {
                let s = db.prepare(a.sql());
                if !s.ok() {
                    fail_from_sqlite(o, c, s.error_code(), s.error());
                    run.finished = true;
                    return run;
                }
                // a new text goes into the cache; one busy already (a nested run) is this run's own
                (s, None, !in_cache)
            }
        };
        if cached {
            let pinned = pinned && !a.varies();
            let cache = cache_of(db);
            let used = cache.tick;
            cache.map.entry(key.clone()).or_insert(Cached { st: None, pinned, used, plan: None });
            if !pinned {
                cache.evict();
            }
            run.key = Some(key);
        }
        run.st = Some(st);
        run.plan = plan;
        let s = run.st.as_mut().expect("set above");
        s.reset();
        s.clear_bindings();
        for (i, b) in a.binds().iter().enumerate() {
            let n = i as i32 + 1;
            let bound = match b {
                Bind::Null => s.bind_null(n),
                Bind::Int(v) => s.bind_int(n, *v),
                Bind::Real(v) => s.bind_real(n, *v),
                Bind::Text(v) => s.bind_text(n, v),
                Bind::Blob(v) => s.bind_blob(n, v),
            };
            if !bound {
                fail_from_sqlite(o, c, s.error_code(), s.error());
                run.finish(db, o);
                return run;
            }
        }
        run.ok = true;
        run
    }

    pub fn ok(&self) -> bool {
        self.ok
    }

    /// The next row: false at the end, or when the statement failed (finish() says which).
    pub fn step(&mut self) -> bool {
        if !self.ok || self.done {
            return false;
        }
        let Some(s) = self.st.as_mut() else { return false };
        if s.step() {
            return true;
        }
        self.done = true;
        false
    }

    pub fn statement(&self) -> &Statement {
        self.st.as_ref().expect("a run that is ok has its statement")
    }

    pub fn columns(&self) -> i32 {
        self.st.as_ref().map_or(0, |s| s.column_count())
    }

    /// False -- with BadColumn on `o` -- when the statement does not return `n` columns.
    pub fn expect_columns(&mut self, db: &mut Database, o: &mut Outcome, n: i32) -> bool {
        if !self.ok {
            return false;
        }
        let have = self.columns();
        if have == n {
            return true;
        }
        set_failure(o, &self.clk, Failure::BadColumn, format!("the statement returns {have} column(s) and this query was built for {n} (has a table its `table` block describes changed?)"));
        self.ok = false;
        self.finish(db, o);
        false
    }

    /// False -- with BadColumn -- when it returns fewer than `n`.
    pub fn expect_at_least(&mut self, db: &mut Database, o: &mut Outcome, n: i32) -> bool {
        if !self.ok {
            return false;
        }
        let have = self.columns();
        if have >= n {
            return true;
        }
        let what = if n == 1 { "the first".to_string() } else { format!("the first {n}") };
        set_failure(o, &self.clk, Failure::BadColumn, format!("the statement returns {have} column(s) and this query reads {what}"));
        self.ok = false;
        self.finish(db, o);
        false
    }

    /// The result columns matched against `rules` (once per cached statement): the
    /// assignments in the order the members are set (`map natural` by column, then the
    /// explicit lines in the order written).
    pub fn plan(&mut self, rules: &[NameRule]) -> Vec<Assign> {
        if let Some(p) = &self.plan {
            return p.clone();
        }
        if !self.ok {
            return Vec::new();
        }
        struct Cand {
            column: i32,
            slot: i16,
            member: i16,
            order: i16,
            natural: bool,
        }
        let st = self.st.as_ref().expect("ok");
        let mut cands = Vec::new();
        for i in 0..st.column_count() {
            let name = base_column_name(&st.column_name(i));
            for r in rules.iter().filter(|r| r.column == name) {
                cands.push(Cand { column: i, slot: r.slot, member: r.member, order: r.order, natural: r.natural });
            }
        }
        let mut kept: Vec<&Cand> = cands.iter().filter(|c| !cands.iter().any(|d| !std::ptr::eq(*c, d) && d.member == c.member && (d.order > c.order || (d.order == c.order && d.column > c.column)))).collect();
        kept.sort_by(|a, b| {
            if a.natural != b.natural {
                return b.natural.cmp(&a.natural);
            }
            if a.natural {
                return a.column.cmp(&b.column);
            }
            a.order.cmp(&b.order).then(a.column.cmp(&b.column))
        });
        let out: Vec<Assign> = kept.iter().map(|c| Assign { column: c.column as i16, slot: c.slot }).collect();
        self.plan = Some(out.clone());
        out
    }

    /// Ends the run: the facts on success, or the failure of a step. Idempotent.
    pub fn finish(&mut self, db: &mut Database, o: &mut Outcome) {
        if self.finished {
            return;
        }
        self.finished = true;
        let Some(mut st) = self.st.take() else { return };
        if self.ok {
            if st.failed() {
                fail_from_sqlite(o, &self.clk, st.error_code(), st.error());
            } else {
                o.success = true;
                o.failure = Failure::None;
                o.changes = if db.total_changes() != self.total_before { db.changes() } else { 0 };
                o.last_rowid = db.last_insert_rowid();
                o.elapsed_us = self.clk.elapsed_us();
            }
        }
        st.reset();
        st.clear_bindings();
        if let Some(k) = self.key.take() {
            let plan = self.plan.take();
            if let Some(e) = cache_of(db).map.get_mut(&k) {
                e.st = Some(st);
                if e.plan.is_none() {
                    e.plan = plan;
                }
            }
        }
    }
}

/// A lower-cased column name with a trailing `:int`, `:real`, `:string`, `:bool` or
/// `:bytes` (and an optional `?`) taken off.
pub fn base_column_name(name: &str) -> String {
    let mut s = name.to_ascii_lowercase();
    if let Some(colon) = s.rfind(':') {
        let tail = s[colon + 1..].trim_end_matches('?');
        if matches!(tail, "int" | "real" | "string" | "bool" | "bytes") {
            s.truncate(colon);
        }
    }
    s
}

/// The highest `?N` of a statement's text (outside quotes).
fn highest_mark(sql: &str) -> usize {
    let b = sql.as_bytes();
    let (mut top, mut quote, mut i) = (0usize, 0u8, 0usize);
    while i < b.len() {
        let c = b[i];
        if quote != 0 {
            if c == quote {
                quote = 0;
            }
        } else if c == b'"' || c == b'\'' {
            quote = c;
        } else if c == b'?' {
            let mut n = 0usize;
            while i + 1 < b.len() && b[i + 1].is_ascii_digit() {
                i += 1;
                n = n * 10 + (b[i] - b'0') as usize;
            }
            top = top.max(n);
        }
        i += 1;
    }
    top
}

/// SQLite 3.22's upsert: the UPDATE, then the INSERT when it changed nothing, in one
/// transaction.
fn execute_update_first(db: &mut Database, a: &Assembly, o: &mut Outcome, c: &Clock, pinned: bool, owner: usize) {
    if !db.is_open() {
        return set_failure(o, c, Failure::NotOpen, "the database is not open");
    }
    if !db.begin() {
        let (code, err) = (db.error_code(), db.error().to_string());
        return fail_from_sqlite(o, c, code, &err);
    }
    let mut update = Assembly::new();
    update.text(a.update_first());
    let marks = if a.update_first_binds >= 0 { a.update_first_binds as usize } else { highest_mark(a.update_first()) };
    for b in a.binds().iter().take(marks) {
        update.add_bind_raw(b.clone());
    }
    execute(db, &update, o, c, ScalarKind::None, None, pinned, owner);
    if o.success && o.changes == 0 {
        let mut insert = a.clone();
        insert.update_first.clear();
        *o = Outcome::default();
        execute(db, &insert, o, c, ScalarKind::None, None, pinned, owner);
    }
    if !o.success {
        db.rollback();
        return;
    }
    if !db.commit() {
        let (code, err) = (db.error_code(), db.error().to_string());
        db.rollback();
        fail_from_sqlite(o, c, code, &err);
    }
}

/// Runs a statement to its end; the first column of the first row into `sc` when asked.
#[allow(clippy::too_many_arguments)]
pub fn execute(db: &mut Database, a: &Assembly, o: &mut Outcome, c: &Clock, kind: ScalarKind, mut sc: Option<&mut Scalar>, pinned: bool, owner: usize) {
    if !a.update_first().is_empty() {
        return execute_update_first(db, a, o, c, pinned, owner);
    }
    let mut run = Run::new(db, a, o, c, pinned, owner);
    if !run.ok() {
        return;
    }
    let mut first = true;
    while run.step() {
        let st = run.statement();
        if first
            && kind != ScalarKind::None
            && st.column_count() > 0
            && !st.is_null(0)
            && let Some(sc) = sc.as_deref_mut()
        {
            {
                sc.has = true;
                match kind {
                    ScalarKind::Int => sc.i = st.int64(0),
                    ScalarKind::Real => sc.r = st.real(0),
                    ScalarKind::Text => sc.s = st.string(0),
                    ScalarKind::Bool => sc.i = (st.int64(0) != 0) as i64,
                    ScalarKind::None => {}
                }
            }
        }
        first = false;
    }
    run.finish(db, o);
    if !o.success
        && let Some(sc) = sc
    {
        *sc = Scalar::default();
    }
}

// ---- generated writes ----

/// One column of a generated statement: what rdilc worked out of the table.
#[derive(Clone, Copy, Debug, Default)]
pub struct ColSpec {
    pub name: &'static str,
    /// names the row (an update's or delete's WHERE)
    pub key: bool,
    /// left out while the member holds its default
    pub omit: bool,
    /// an enum is written as its name
    pub text_enum: bool,
    /// ...and the new rowid goes back into the member
    pub writeback: bool,
    /// a column of the table's key: an upsert never updates it
    pub pk: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GenKind {
    Insert,
    Upsert,
    Update,
    Delete,
}

struct Item {
    name: &'static str,
    key: bool,
    pk: bool,
    bind: Bind,
}

/// The columns a generated write has values for this run, in the order rdilc paired them.
#[derive(Default)]
pub struct Columns {
    items: Vec<Item>,
    key_left_out: bool,
}

impl Columns {
    pub fn new() -> Columns {
        Columns::default()
    }

    /// A member's (or a property's) value under `spec`: left out while it holds its
    /// default and the column may be, NULL when it holds the `on null` value, else bound.
    pub fn put<V: ToBind + ?Sized>(&mut self, spec: &ColSpec, v: &V, on_null: Option<&dyn Fn(&V) -> bool>) {
        if spec.omit && v.is_default() {
            if spec.writeback {
                self.key_left_out = true;
            }
            return;
        }
        let null = on_null.is_some_and(|f| f(v));
        let bind = if null { Bind::Null } else if spec.text_enum { v.to_bind_text_enum() } else { v.to_bind(false) };
        self.items.push(Item { name: spec.name, key: spec.key, pk: spec.pk, bind });
    }

    /// A value already turned into its bind (a `map natural` member read by name, a `via`
    /// codec's): `is_default` says whether it holds its default, `null` whether it holds
    /// the `on null` value.
    pub fn put_bind(&mut self, spec: &ColSpec, bind: Bind, is_default: bool, null: bool) {
        if spec.omit && is_default {
            if spec.writeback {
                self.key_left_out = true;
            }
            return;
        }
        self.items.push(Item { name: spec.name, key: spec.key, pk: spec.pk, bind: if null { Bind::Null } else { bind } });
    }

    /// The key the database is to fill was left out: the new rowid is the instance's to be
    /// told.
    pub fn key_left_out(&self) -> bool {
        self.key_left_out
    }

    /// Writes the statement into `a` (empty). False when there is nothing to write (an
    /// update with no column to set, a delete with no key).
    pub fn build(&self, a: &mut Assembly, kind: GenKind, table: &str, conflict: &[&str], sql322: bool) -> bool {
        let (mut values, mut keys, mut table_keys) = (Vec::new(), Vec::new(), Vec::new());
        let (mut value_items, mut key_items) = (Vec::new(), Vec::new());
        for it in &self.items {
            if it.key {
                keys.push(it.name.to_string());
                key_items.push(it);
            } else {
                values.push(it.name.to_string());
                value_items.push(it);
            }
            if it.pk {
                table_keys.push(it.name.to_string());
            }
        }
        let sql = match kind {
            GenKind::Insert => sqlgen::insert_sql(table, &values),
            GenKind::Upsert => {
                let target: Vec<String> = conflict.iter().map(|s| s.to_string()).collect();
                if sql322 {
                    let mut first = String::new();
                    let s = sqlgen::upsert_sql_322(table, &values, &target, &table_keys, &mut first);
                    a.set_update_first(first, -1);
                    s
                } else {
                    sqlgen::upsert_sql(table, &values, &target, &table_keys)
                }
            }
            GenKind::Update => sqlgen::update_sql(table, &values, &keys),
            GenKind::Delete => sqlgen::delete_sql(table, &keys),
        };
        if sql.is_empty() {
            return false;
        }
        a.text(&sql);
        for it in value_items.into_iter().chain(key_items) {
            a.add_bind_raw(it.bind.clone());
        }
        true
    }
}

/// Many rows in one transaction: the statement run once for each, the first failure
/// rolling the lot back, the outcome the sum.
pub struct Batch {
    ok: bool,
    open: bool,
    done: bool,
    row: i32,
    changes: i32,
    last_rowid: i64,
    step_rowid: i64,
    clk: Clock,
}

impl Batch {
    pub fn new(db: &mut Database, o: &mut Outcome, c: &Clock) -> Batch {
        let mut b = Batch { ok: false, open: false, done: false, row: 0, changes: 0, last_rowid: 0, step_rowid: 0, clk: *c };
        if !db.is_open() {
            set_failure(o, c, Failure::NotOpen, "the database is not open");
            return b;
        }
        if !db.begin() {
            let (code, err) = (db.error_code(), db.error().to_string());
            fail_from_sqlite(o, c, code, &err);
            return b;
        }
        b.open = true;
        b.ok = true;
        b
    }
    pub fn ok(&self) -> bool {
        self.ok
    }
    /// Runs `a`; false -- the outcome holds why, and the row -- when it failed.
    pub fn step(&mut self, db: &mut Database, o: &mut Outcome, a: &Assembly, pinned: bool, owner: usize) -> bool {
        self.step_rowid = 0;
        if !self.ok {
            return false;
        }
        let mut one = Outcome::default();
        execute(db, a, &mut one, &self.clk, ScalarKind::None, None, pinned, owner);
        let row = self.row;
        self.row += 1;
        if !one.success {
            self.fail(o, one.failure, format!("row {row}: {}", one.message));
            o.sqlite_code = one.sqlite_code;
            return false;
        }
        self.changes += one.changes;
        self.step_rowid = one.last_rowid;
        if one.last_rowid != 0 {
            self.last_rowid = one.last_rowid;
        }
        true
    }
    /// Ends the batch by hand: the outcome fails, and finish() rolls back.
    pub fn fail(&mut self, o: &mut Outcome, why: Failure, message: String) {
        self.ok = false;
        set_failure(o, &self.clk, why, message);
    }
    pub fn last_rowid(&self) -> i64 {
        self.last_rowid
    }
    /// The rowid the last step inserted, 0 when it inserted none.
    pub fn step_rowid(&self) -> i64 {
        self.step_rowid
    }
    /// Commits (or rolls back after a failure) and fills the outcome. Idempotent.
    pub fn finish(&mut self, db: &mut Database, o: &mut Outcome) {
        if self.done {
            return;
        }
        self.done = true;
        if !self.open {
            return;
        }
        self.open = false;
        if !self.ok {
            db.rollback();
            return;
        }
        if !db.commit() {
            let (code, err) = (db.error_code(), db.error().to_string());
            db.rollback();
            self.ok = false;
            fail_from_sqlite(o, &self.clk, code, &err);
            return;
        }
        o.success = true;
        o.failure = Failure::None;
        o.changes = self.changes;
        o.last_rowid = self.last_rowid;
        o.elapsed_us = self.clk.elapsed_us();
    }
    /// A batch dropped before finish() rolls back.
    pub fn abandon(&mut self, db: &mut Database) {
        if !self.done {
            self.done = true;
            if self.open {
                db.rollback();
            }
            self.open = false;
        }
    }
}

// ---- parsing what the registry is given ----

pub fn parse_int(s: &str) -> Option<i64> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    t.parse::<i64>().ok()
}

pub fn parse_real(s: &str) -> Option<f64> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    t.parse::<f64>().ok()
}

pub fn parse_bool(s: &str) -> Option<bool> {
    match s.trim().to_ascii_lowercase().as_str() {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

/// Elements separated by commas (a comma inside one is `\,`).
fn split_list(s: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let b: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < b.len() {
        if b[i] == '\\' && i + 1 < b.len() && b[i + 1] == ',' {
            cur.push(',');
            i += 1;
        } else if b[i] == ',' {
            parts.push(std::mem::take(&mut cur));
        } else {
            cur.push(b[i]);
        }
        i += 1;
    }
    parts.push(cur);
    parts
}

pub fn parse_int_list(s: &str) -> Option<Vec<i64>> {
    if s.trim().is_empty() {
        return Some(Vec::new());
    }
    split_list(s).iter().map(|p| parse_int(p)).collect()
}

pub fn parse_real_list(s: &str) -> Option<Vec<f64>> {
    if s.trim().is_empty() {
        return Some(Vec::new());
    }
    split_list(s).iter().map(|p| parse_real(p)).collect()
}

pub fn parse_text_list(s: &str) -> Vec<String> {
    if s.is_empty() { Vec::new() } else { split_list(s) }
}

pub type Fields = Vec<(String, String)>;

// ---- descriptors ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldType {
    Int,
    Real,
    Bool,
    String,
    IntList,
    RealList,
    StringList,
    Enum,
}

pub fn field_type_name(t: FieldType) -> &'static str {
    match t {
        FieldType::Int => "int",
        FieldType::Real => "real",
        FieldType::Bool => "bool",
        FieldType::String => "string",
        FieldType::IntList => "list<int>",
        FieldType::RealList => "list<real>",
        FieldType::StringList => "list<string>",
        FieldType::Enum => "enum",
    }
}

#[derive(Clone, Copy, Debug)]
pub struct FieldDesc {
    pub name: &'static str,
    pub ty: FieldType,
    /// no default, and not `: null`
    pub required: bool,
    /// `: null`
    pub omit: bool,
    /// for Enum, else ""
    pub enum_name: &'static str,
}

/// What a query block compiled to, as static data.
#[derive(Clone, Copy)]
pub struct QueryDesc {
    /// the registry key
    pub id: &'static str,
    /// the block's name, which is also the struct
    pub name: &'static str,
    /// "" at the top
    pub group: &'static str,
    /// the Database's id
    pub database: &'static str,
    pub file: &'static str,
    pub line: i32,
    pub fields: &'static [FieldDesc],
    /// prepared against the schema at build time
    pub checked: bool,
    /// The string-keyed way in: builds the struct, fills it from `params` and runs it.
    pub run: fn(&mut Database, &Fields) -> TextResult,
    /// The Home of a `connection: per_thread` database.
    pub home: Option<fn() -> &'static Home>,
}

impl std::fmt::Debug for QueryDesc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "QueryDesc({})", self.id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColType {
    Int,
    Real,
    String,
    Bool,
    Bytes,
}

#[derive(Clone, Copy, Debug)]
pub struct ColumnDesc {
    pub name: &'static str,
    pub ty: ColType,
}

#[derive(Clone, Copy, Debug)]
pub struct TableDesc {
    pub name: &'static str,
    pub columns: &'static [ColumnDesc],
}

/// `ensure column t.c "decl"`: added only when PRAGMA table_info lacks it.
#[derive(Clone, Copy, Debug)]
pub struct EnsureColumnDesc {
    pub table: &'static str,
    pub column: &'static str,
    pub decl: &'static str,
}

#[derive(Clone, Copy, Debug)]
pub struct MigrationDesc {
    pub version: i64,
    pub sql: &'static str,
    /// run before sql
    pub ensures: &'static [EnsureColumnDesc],
}

#[derive(Clone, Copy, Debug)]
pub struct FunctionDesc {
    pub name: &'static str,
    /// -1 for any number
    pub nargs: i32,
}

/// What a Database block compiled to.
#[derive(Clone, Copy, Debug)]
pub struct DatabaseDesc {
    pub id: &'static str,
    /// ascending by version
    pub migrations: &'static [MigrationDesc],
    /// None: PRAGMA user_version
    pub versions_table: Option<&'static str>,
    /// with versions_table: the app's own table, the version its MAX(column); None:
    /// DIL's (id = 1, version) table
    pub versions_column: Option<&'static str>,
    /// the described ones; a migrated table is not here
    pub tables: &'static [TableDesc],
    pub functions: &'static [FunctionDesc],
    pub collations: &'static [&'static str],
    /// what an empty file runs instead of the migrations up to baseline.version
    pub baseline: Option<&'static MigrationDesc>,
}

// ---- a Database ----

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

fn read_int(db: &mut Database, sql: &str) -> Option<i64> {
    let mut st = db.prepare(sql);
    if !st.ok() {
        return None;
    }
    let v = if st.step() { st.int64(0) } else { 0 };
    (!st.failed()).then_some(v)
}

fn violations(db: &mut Database) -> Option<BTreeSet<String>> {
    let mut st = db.prepare("PRAGMA foreign_key_check");
    if !st.ok() {
        return None;
    }
    let mut out = BTreeSet::new();
    while st.step() {
        out.insert(format!("{}|{}|{}|{}", st.string(0), st.int64(1), st.string(2), st.int64(3)));
    }
    (!st.failed()).then_some(out)
}

fn set_version(db: &mut Database, d: &DatabaseDesc, v: i64) -> bool {
    let Some(table) = d.versions_table else { return db.set_user_version(v) };
    if let Some(col) = d.versions_column {
        let (t, c) = (quote(table), quote(col));
        if !db.exec(&format!("CREATE TABLE IF NOT EXISTS {t}({c} INTEGER PRIMARY KEY)")) || !db.exec(&format!("DELETE FROM {t}")) {
            return false;
        }
        let mut st = db.prepare(&format!("INSERT INTO {t}({c}) VALUES (?1)"));
        return st.ok() && st.bind_int(1, v) && st.exec();
    }
    let mut st = db.prepare(&format!("INSERT OR REPLACE INTO {}(id, version) VALUES (1, ?1)", quote(table)));
    st.ok() && st.bind_int(1, v) && st.exec()
}

fn has_table(db: &mut Database, name: &str) -> bool {
    let mut st = db.prepare("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1");
    st.ok() && st.bind_text(1, name) && st.step()
}

fn is_empty(db: &mut Database) -> Option<bool> {
    let mut st = db.prepare("SELECT 1 FROM sqlite_master WHERE name NOT LIKE 'sqlite\\_%' ESCAPE '\\' AND name <> 'android_metadata' LIMIT 1");
    if !st.ok() {
        return None;
    }
    let empty = !st.step();
    (!st.failed()).then_some(empty)
}

fn ensure_column(db: &mut Database, e: &EnsureColumnDesc) -> Result<(), String> {
    let mut st = db.prepare(&format!("PRAGMA table_info({})", quote(e.table)));
    if !st.ok() {
        return Err(db.error().to_string());
    }
    let (mut table, mut found) = (false, false);
    while !found && st.step() {
        table = true;
        found = st.string(1).eq_ignore_ascii_case(e.column);
    }
    if st.failed() {
        return Err(db.error().to_string());
    }
    drop(st);
    if found {
        return Ok(());
    }
    if !table {
        return Err(format!("ensure column {}.{}: there is no table {}", e.table, e.column, e.table));
    }
    if !db.exec(&format!("ALTER TABLE {} ADD COLUMN {} {}", quote(e.table), quote(e.column), e.decl)) {
        return Err(format!("ensure column {}.{}: {}", e.table, e.column, db.error()));
    }
    Ok(())
}

fn run_step(db: &mut Database, d: &DatabaseDesc, m: &MigrationDesc, fk_on: bool, name: &str, o: &mut Outcome, clk: &Clock) -> bool {
    if fk_on && !db.exec("PRAGMA foreign_keys=OFF") {
        set_failure(o, clk, Failure::Migration, format!("{name}: {}", db.error()));
        return false;
    }
    let began = db.begin();
    let mut ok = began;
    let mut why = String::new();
    if !ok {
        why = db.error().to_string();
    }
    let before = if ok { violations(db) } else { None };
    if ok && before.is_none() {
        ok = false;
        why = format!("cannot check foreign keys: {}", db.error());
    }
    for e in m.ensures {
        if !ok {
            break;
        }
        if let Err(w) = ensure_column(db, e) {
            ok = false;
            why = w;
        }
    }
    if ok && !m.sql.is_empty() && !db.exec(m.sql) {
        ok = false;
        why = db.error().to_string();
    }
    if ok && !set_version(db, d, m.version) {
        ok = false;
        why = format!("cannot record the version: {}", db.error());
    }
    let after = if ok { violations(db) } else { None };
    if ok && after.is_none() {
        ok = false;
        why = format!("cannot check foreign keys: {}", db.error());
    }
    if ok {
        let before = before.unwrap_or_default();
        if let Some(v) = after.unwrap_or_default().into_iter().find(|v| !before.contains(v)) {
            let mut parts = v.split('|');
            let (table, row) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
            ok = false;
            why = format!("it leaves a foreign-key violation it did not find ({table} row {row})");
        }
    }
    if ok && !db.commit() {
        ok = false;
        why = db.error().to_string();
    }
    let code = db.error_code();
    if !ok {
        if began {
            db.rollback();
        }
        if fk_on {
            db.exec("PRAGMA foreign_keys=ON");
        }
        set_failure(o, clk, Failure::Migration, format!("{name}: {why}"));
        o.sqlite_code = code;
        return false;
    }
    if fk_on && !db.exec("PRAGMA foreign_keys=ON") {
        set_failure(o, clk, Failure::Migration, format!("{name}: {}", db.error()));
        return false;
    }
    true
}

/// Runs the migrations `db` has not had, in order, each in a transaction of its own with
/// foreign keys off around it and the version bumped inside it; one that leaves a
/// foreign-key violation it did not find is rolled back. An empty file at version 0 runs
/// the baseline instead of the migrations it stands for.
pub fn migrate(db: &mut Database, d: &DatabaseDesc) -> Outcome {
    let mut o = Outcome::default();
    let clk = Clock::new();
    if !db.is_open() {
        set_failure(&mut o, &clk, Failure::NotOpen, "the database is not open");
        return o;
    }
    if db.in_transaction() {
        set_failure(&mut o, &clk, Failure::Migration, format!("{}.migrate() cannot run inside a transaction: SQLite ignores PRAGMA foreign_keys there, and a migration that rebuilds a table would cascade deletes", d.id));
        return o;
    }
    let mut empty = false;
    if d.baseline.is_some() {
        match is_empty(db) {
            Some(e) => empty = e,
            None => {
                set_failure(&mut o, &clk, Failure::Migration, format!("cannot read the schema: {}", db.error()));
                return o;
            }
        }
    }
    let mut current = 0i64;
    match (d.versions_table, d.versions_column) {
        (Some(t), Some(c)) => {
            if has_table(db, t) {
                match read_int(db, &format!("SELECT COALESCE(MAX({}), 0) FROM {}", quote(c), quote(t))) {
                    Some(v) => current = v,
                    None => {
                        set_failure(&mut o, &clk, Failure::Migration, format!("cannot read the version: {}", db.error()));
                        return o;
                    }
                }
            }
        }
        (Some(t), None) => {
            let t = quote(t);
            if !db.exec(&format!("CREATE TABLE IF NOT EXISTS {t}(id INTEGER PRIMARY KEY CHECK (id = 1), version INTEGER NOT NULL)")) {
                set_failure(&mut o, &clk, Failure::Migration, format!("cannot create the versions table: {}", db.error()));
                return o;
            }
            current = read_int(db, &format!("SELECT version FROM {t} WHERE id = 1")).unwrap_or(0);
        }
        _ => current = db.user_version(),
    }
    let fk_on = read_int(db, "PRAGMA foreign_keys").unwrap_or(0) != 0;
    let mut applied = 0;
    let mut baseline = false;
    if let Some(b) = d.baseline.filter(|_| empty && current == 0) {
        if !run_step(db, d, b, fk_on, "the baseline", &mut o, &clk) {
            return o;
        }
        current = b.version;
        baseline = true;
    }
    for m in d.migrations {
        if m.version <= current {
            continue;
        }
        if !run_step(db, d, m, fk_on, &format!("migration {}", m.version), &mut o, &clk) {
            return o;
        }
        current = m.version;
        applied += 1;
    }
    o.success = true;
    o.changes = applied + baseline as i32;
    o.elapsed_us = clk.elapsed_us();
    o.message = if baseline {
        format!("made the schema from the baseline (version {}){}", d.baseline.map_or(0, |b| b.version), if applied > 0 { format!(", then applied {applied} migration(s)") } else { String::new() })
    } else if applied > 0 {
        format!("applied {applied} migration(s)")
    } else {
        "up to date".into()
    };
    o
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Aff {
    Integer,
    Text,
    Blob,
    Real,
    Numeric,
    None,
}

fn affinity_of(decl: &str) -> Aff {
    let u = decl.to_ascii_uppercase();
    if u.is_empty() {
        Aff::None
    } else if u.contains("INT") {
        Aff::Integer
    } else if u.contains("CHAR") || u.contains("CLOB") || u.contains("TEXT") {
        Aff::Text
    } else if u.contains("BLOB") {
        Aff::Blob
    } else if u.contains("REAL") || u.contains("FLOA") || u.contains("DOUB") {
        Aff::Real
    } else {
        Aff::Numeric
    }
}

fn matches_aff(t: ColType, a: Aff) -> bool {
    if a == Aff::None {
        return true; // a column declared with no type holds anything
    }
    match t {
        ColType::Int | ColType::Bool => matches!(a, Aff::Integer | Aff::Numeric),
        ColType::Real => matches!(a, Aff::Real | Aff::Numeric),
        ColType::String => a == Aff::Text,
        ColType::Bytes => a == Aff::Blob,
    }
}

fn col_type_name(t: ColType) -> &'static str {
    match t {
        ColType::Int => "int",
        ColType::Real => "real",
        ColType::String => "string",
        ColType::Bool => "bool",
        ColType::Bytes => "bytes",
    }
}

/// The described tables against the database's own by SQLite's affinity, and the
/// functions and collations the Database names: every difference in `problems`.
pub fn check_schema(db: &mut Database, d: &DatabaseDesc) -> CheckResult {
    let mut r = CheckResult::default();
    let clk = Clock::new();
    if !db.is_open() {
        set_failure(&mut r, &clk, Failure::NotOpen, "the database is not open");
        return r;
    }
    for td in d.tables {
        let mut have: Vec<(String, String)> = Vec::new();
        for pragma in ["table_xinfo", "table_info"] {
            let mut st = db.prepare(&format!("PRAGMA {pragma}({})", quote(td.name)));
            while st.ok() && st.step() {
                have.push((st.string(1), st.string(2)));
            }
            if !have.is_empty() {
                break;
            }
        }
        if have.is_empty() {
            r.problems.push(format!("table {} is missing", td.name));
            continue;
        }
        for cd in td.columns {
            match have.iter().rev().find(|(n, _)| n.eq_ignore_ascii_case(cd.name)) {
                None => r.problems.push(format!("table {} has no column {}", td.name, cd.name)),
                Some((_, decl)) if !matches_aff(cd.ty, affinity_of(decl)) => r.problems.push(format!("column {}.{} is {decl}, and it is described as {}", td.name, cd.name, col_type_name(cd.ty))),
                Some(_) => {}
            }
        }
    }
    for f in d.functions {
        let n = if f.nargs < 0 { 1 } else { f.nargs };
        let args: Vec<&str> = (0..n).map(|_| "NULL").collect();
        let st = db.prepare(&format!("SELECT {}({})", quote(f.name), args.join(",")));
        if !st.ok() && st.error().contains("no such function") {
            r.problems.push(format!("the SQL function {} was never registered on this connection", f.name));
        }
    }
    for c in d.collations {
        let st = db.prepare(&format!("SELECT 'a' = 'b' COLLATE {}", quote(c)));
        if !st.ok() {
            r.problems.push(format!("the collation {c} was never registered on this connection"));
        }
    }
    r.elapsed_us = clk.elapsed_us();
    if r.problems.is_empty() {
        r.success = true;
        return r;
    }
    r.success = false;
    r.failure = Failure::Schema;
    r.message = r.problems[0].clone();
    if r.problems.len() > 1 {
        let more = r.problems.len() - 1;
        r.message += &format!(" (and {more} more)");
    }
    r
}

// ---- the registry ----

static REGISTRY: Mutex<Vec<&'static QueryDesc>> = Mutex::new(Vec::new());

/// The generated code registers its file's blocks at start-up (once a process).
pub fn register_queries(descs: &[&'static QueryDesc]) {
    let mut r = REGISTRY.lock().unwrap_or_else(|p| p.into_inner());
    for d in descs {
        if !r.iter().any(|x| std::ptr::eq(*x, *d)) {
            r.push(d);
        }
    }
}

pub fn find_query(id: &str) -> Option<&'static QueryDesc> {
    REGISTRY.lock().unwrap_or_else(|p| p.into_inner()).iter().find(|d| d.id == id).copied()
}

pub fn query_count() -> usize {
    REGISTRY.lock().unwrap_or_else(|p| p.into_inner()).len()
}

pub fn query_at(i: usize) -> Option<&'static QueryDesc> {
    REGISTRY.lock().unwrap_or_else(|p| p.into_inner()).get(i).copied()
}

/// Builds the query, fills it from `params` and runs it.
pub fn run(db: &mut Database, id: &str, params: &Fields) -> TextResult {
    match find_query(id) {
        Some(d) => (d.run)(db, params),
        None => {
            let mut r = TextResult::default();
            set_failure(&mut r, &Clock::new(), Failure::NoQuery, format!("no query is registered under the id \"{id}\""));
            r
        }
    }
}

/// The same on this thread's connection, for a query of a `connection: per_thread`
/// database.
pub fn run_per_thread(id: &str, params: &Fields) -> TextResult {
    let mut r = TextResult::default();
    let clk = Clock::new();
    let Some(d) = find_query(id) else {
        set_failure(&mut r, &clk, Failure::NoQuery, format!("no query is registered under the id \"{id}\""));
        return r;
    };
    let Some(home) = d.home else {
        set_failure(&mut r, &clk, Failure::NotOpen, format!("\"{id}\" is not a query of a `connection: per_thread` database: run it on a Database"));
        return r;
    };
    match home().with_connection(|db| (d.run)(db, params)) {
        Ok(t) => t,
        Err(why) => {
            set_failure(&mut r, &clk, Failure::NotOpen, why);
            r
        }
    }
}
