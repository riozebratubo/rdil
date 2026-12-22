//! dilc's third front end: the AST of a .qry file (dil_qry_ast.h).
//!
//! A .qry declares the queries an app runs over dil::sql the way a .req declares its
//! requests -- a block per query, saying what it takes, what it runs and what comes back.
//! Like .req's, the AST is flat: a file is a list of enums, databases, groups and blocks; a
//! block is properties, `require` lines, a few settings and one SQL template. The one
//! thing with a shape of its own is an expression (expr.rs). The lexer is shared with
//! .dil, apart from strings being allowed to run over lines.
//!
//! dilc's shared_ptr<QExpr> is an Rc; its `const QryDatabase*` is a [`QryDbRef`].

use crate::ast::NativeBlock;
use crate::diag::Loc;
use crate::lexer::{Tok, Token};
use std::collections::BTreeMap;
use std::rc::Rc;

/// A C identifier, ASCII only: a letter or `_`, then letters, digits and `_`.
pub fn qry_is_identifier(s: &str) -> bool {
    let start = |c: u8| c.is_ascii_alphabetic() || c == b'_';
    let b = s.as_bytes();
    !b.is_empty() && start(b[0]) && b.iter().all(|&c| start(c) || c.is_ascii_digit())
}

/// `int` -> "an int", `string` -> "a string": a type's name with its article.
pub fn qry_a(w: &str) -> String {
    let c = w.bytes().next().unwrap_or(b'x');
    format!("{}{w}", if b"aeiou".contains(&c) { "an " } else { "a " })
}

/// A whole-number token as the i64 it spells, `neg` when a `-` came before it. The lexer's
/// value is a double, which rounds past 2^53, so the digits are read again here; None when
/// the number does not fit (or is not whole).
pub fn qry_whole_number(t: &Token, neg: bool) -> Option<i64> {
    if t.kind != Tok::Number || !t.is_int {
        return None;
    }
    let s = t.text.as_bytes();
    let lim: u64 = if neg { 9223372036854775808 } else { 9223372036854775807 };
    let mut v: u64 = 0;
    let digits_only = !s.is_empty() && s.iter().all(u8::is_ascii_digit);
    if s.len() > 2 && s[0] == b'0' && (s[1] == b'x' || s[1] == b'X') {
        for &c in &s[2..] {
            let d = match c {
                b'0'..=b'9' => c - b'0',
                b'a'..=b'f' => c - b'a' + 10,
                _ => c.wrapping_sub(b'A').wrapping_add(10),
            } as u64;
            if v > lim.wrapping_sub(d) / 16 {
                return None;
            }
            v = v * 16 + d;
        }
    } else if digits_only {
        for &c in s {
            let d = (c - b'0') as u64;
            if v > (lim - d) / 10 {
                return None;
            }
            v = v * 10 + d;
        }
    } else {
        // `1e3`: whole, and exact while it is no more than 2^53.
        let a = t.num.abs();
        if a > 9007199254740992.0 {
            return None;
        }
        v = a as u64;
    }
    Some(if neg {
        if v == 9223372036854775808 { i64::MIN } else { -(v as i64) }
    } else {
        v as i64
    })
}

// ---- settings, and what a property is ----

/// A `name: value` line that remembers whether it was said (dilc's QOpt, kept apart from
/// .req's ReqOpt so the two front ends stay two).
#[derive(Clone, Debug, Default)]
pub struct QOpt<T> {
    pub set: bool,
    pub v: T,
    pub loc: Loc,
}

impl<T: Clone> QOpt<T> {
    pub fn put(&mut self, x: T, l: Loc) {
        self.set = true;
        self.v = x;
        self.loc = l;
    }
    /// Take the other only if this block did not say.
    pub fn inherit(&mut self, other: &QOpt<T>) {
        if !self.set && other.set {
            *self = other.clone();
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum QType {
    #[default]
    Int,
    Real,
    Bool,
    String,
    /// list<int>
    IntList,
    /// list<real>
    RealList,
    /// list<string>
    StringList,
    /// one of the file's enums; the name is in QTypeRef::en
    Enum,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QTypeRef {
    pub kind: QType,
    /// the enum's name, for QType::Enum
    pub en: String,
}

/// A literal, as text, in the form the emitter prints it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct QLiteral {
    pub kind: QType,
    /// an int or real's digits; a string's decoded text; "true"/"false"; an enum value's
    /// name
    pub text: String,
    /// a list's elements
    pub items: Vec<QLiteral>,
}

#[derive(Clone, Debug, Default)]
pub struct QryProp {
    pub loc: Loc,
    pub name: String,
    pub ty: QTypeRef,
    pub has_default: bool,
    /// `: null` -- optional, and unset until set
    pub omit: bool,
    pub def: QLiteral,
    /// the block it was reused from; empty when it is the block's own
    pub from: String,
}

pub type QExprPtr = Rc<QExpr>;

/// `require <condition> "<message>"`
#[derive(Clone, Debug, Default)]
pub struct QryRequire {
    pub loc: Loc,
    pub cond: Option<QExprPtr>,
    pub message: String,
    /// the condition as written, for --dump-qry
    pub text: String,
    pub from: String,
}

// ---- SQL text with holes in it ----

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum QPieceKind {
    #[default]
    Text,
    Bind,
    Hole,
}

/// `SELECT id FROM {{table}} WHERE user_id = {userId}` is four pieces.
#[derive(Clone, Debug, Default)]
pub struct QPiece {
    pub kind: QPieceKind,
    pub loc: Loc,
    /// Text: the text.  Bind: the property's name.
    pub text: String,
    /// Bind: "int" or "text" when `{x:int}` said so
    pub as_: String,
    /// Hole: what to write
    pub expr: Option<QExprPtr>,
    /// Bind and Hole: unique in the file, keys per-query annotations
    pub id: i32,
}

pub type QTemplate = Vec<QPiece>;

// ---- expressions ----

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum QExprKind {
    #[default]
    Int,
    Real,
    Bool,
    Str,
    Null,
    /// a property, `table`, or an enum's name (only before a '.')
    Name,
    /// Name.member: an enum value, or .length
    Member,
    /// ! - not
    Unary,
    Binary,
    Ternary,
}

#[derive(Clone, Debug, Default)]
pub struct QExpr {
    pub kind: QExprKind,
    pub loc: Loc,
    /// Str: the raw body; Name: the name; Member: the object; Unary / Binary: the operator
    pub text: String,
    /// Member: what follows the dot
    pub member: String,
    pub i: i64,
    pub r: f64,
    pub b: bool,
    /// operands; a ? b2 : c for a Ternary
    pub a: Option<QExprPtr>,
    pub b2: Option<QExprPtr>,
    pub c: Option<QExprPtr>,
    /// Str: the body read as SQL text with binds, for where it is a fragment.
    pub frag: QTemplate,
    pub frag_error: String,
    pub frag_error_loc: Loc,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum QTyK {
    #[default]
    Unknown,
    Int,
    Real,
    Bool,
    String,
    Null,
    Enum,
    IntList,
    RealList,
    StringList,
    /// what is read off an instance (`post.userId`), a C++ value dilc has no type for
    Native,
}

/// What an expression is, as far as the type checker can say.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QTy {
    pub k: QTyK,
    /// Enum: the name
    pub en: String,
    /// a property that may be unset
    pub optional: bool,
}

// ---- enums and databases ----

#[derive(Clone, Debug, Default)]
pub struct QryEnumValue {
    pub loc: Loc,
    pub name: String,
    pub value: i64,
    pub explicit_value: bool,
}

#[derive(Clone, Debug, Default)]
pub struct QryEnum {
    pub loc: Loc,
    pub name: String,
    pub values: Vec<QryEnumValue>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum QColType {
    #[default]
    Int,
    Real,
    String,
    Bool,
    Bytes,
}

#[derive(Clone, Debug, Default)]
pub struct QryColumn {
    pub loc: Loc,
    pub name: String,
    pub ty: QColType,
    pub key: bool,
    pub null: bool,
    /// `default`: the database fills it
    pub has_default: bool,
    /// a generated column
    pub readonly: bool,
    /// `unique`: a UNIQUE index of its own (an upsert's target)
    pub unique: bool,
}

/// `unique (a, b)` in a table description.
#[derive(Clone, Debug, Default)]
pub struct QryUnique {
    pub loc: Loc,
    pub columns: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct QryTable {
    pub loc: Loc,
    pub name: String,
    /// errors of comparing with the source only warn
    pub force: bool,
    pub force_loc: Loc,
    /// silences this table's warnings
    pub unchecked: bool,
    pub unchecked_loc: Loc,
    pub source: QOpt<String>,
    pub columns: Vec<QryColumn>,
    pub uniques: Vec<QryUnique>,
}

/// `ensure column t.c "decl"` in a Migration.
#[derive(Clone, Debug, Default)]
pub struct QryEnsureColumn {
    pub loc: Loc,
    pub table: String,
    pub column: String,
    pub decl: String,
}

#[derive(Clone, Debug, Default)]
pub struct QryMigration {
    pub loc: Loc,
    pub version: i64,
    /// may be empty when there are ensures
    pub sql: String,
    pub ensures: Vec<QryEnsureColumn>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum QryAllowKind {
    #[default]
    Column,
    Index,
    Table,
}

/// `allow extra column t.c` / `allow extra index n` / `allow extra table t` in a
/// Baseline.
#[derive(Clone, Debug, Default)]
pub struct QryAllow {
    pub loc: Loc,
    pub kind: QryAllowKind,
    /// Column, Table
    pub table: String,
    /// Column: the column; Index: the index
    pub name: String,
    /// the proof met it (dilc's `mutable`)
    pub used: std::cell::Cell<bool>,
}

/// `Baseline { version: N; sql: ... }`.
#[derive(Clone, Debug, Default)]
pub struct QryBaseline {
    pub loc: Loc,
    pub version: i64,
    pub sql: String,
    pub allows: Vec<QryAllow>,
}

#[derive(Clone, Debug, Default)]
pub struct QryFunction {
    pub loc: Loc,
    pub name: String,
    /// -1 for any number
    pub nargs: i32,
}

#[derive(Clone, Debug, Default)]
pub struct QryCollation {
    pub loc: Loc,
    pub name: String,
}

#[derive(Clone, Debug, Default)]
pub struct QryDatabase {
    pub loc: Loc,
    pub id: String,
    pub has_id: bool,
    pub id_loc: Loc,
    /// "app" or "per_thread"
    pub connection: QOpt<String>,
    /// the default for the described tables
    pub source: QOpt<String>,
    /// `versions: table "dil_schema"`; user_version when unset
    pub versions_table: QOpt<String>,
    /// `... column "version"`: an app-owned table, MAX(column)
    pub versions_column: QOpt<String>,
    /// sorted by version once sema has run
    pub migrations: Vec<QryMigration>,
    pub has_baseline: bool,
    pub baseline: QryBaseline,
    pub tables: Vec<QryTable>,
    pub functions: Vec<QryFunction>,
    pub collations: Vec<QryCollation>,
    /// the .qry it was declared in, for a message
    pub file: String,
    /// ...and the directory `source:` paths are relative to
    pub dir: String,
}

// ---- queries ----

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum QReturns {
    /// no `returns:`: the statement runs, and the facts are the outcome
    #[default]
    None,
    ScalarInt,
    ScalarReal,
    ScalarString,
    ScalarBool,
    /// std::vector<Row> rows
    List,
    /// std::optional<Row> row
    One,
    /// bool exists: did the statement return a row
    Exists,
    /// nothing but the outcome's `changes`, said out loud
    Changes,
    /// `list T`: std::vector<T> values, the first column of each row
    Values,
    /// `map K -> V`: std::map<K, V> values, the first two columns
    Pairs,
}

impl QReturns {
    pub fn from_i32(v: i32) -> QReturns {
        use QReturns::*;
        [None, ScalarInt, ScalarReal, ScalarString, ScalarBool, List, One, Exists, Changes, Values, Pairs].get(v as usize).copied().unwrap_or(None)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum QryMapKind {
    #[default]
    Natural,
    NaturalCamel,
    Column,
}

/// `map natural`, `map natural camel`, and `map column -> member`.
#[derive(Clone, Debug, Default)]
pub struct QryMap {
    pub loc: Loc,
    pub kind: QryMapKind,
    /// Column: the column, as written
    pub column: String,
    /// Column: the member of the entity
    pub member: String,
    pub has_on_null: bool,
    /// what a NULL column becomes (`on null 0`)
    pub on_null: QLiteral,
    /// the enum's name, when the literal is one
    pub on_null_enum: String,
    /// `via "app::Codec"`: a class with a static from_db(In)
    pub via: String,
    /// the block it was reused from
    pub from: String,
}

#[derive(Clone, Debug, Default)]
pub struct QryUse {
    pub loc: Loc,
    /// "Block" or "Group.Block"
    pub name: String,
}

/// What `kind:` says to generate, when there is no `query:`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum QKind {
    #[default]
    Select,
    Insert,
    Update,
    Upsert,
    Delete,
}

impl QKind {
    pub fn from_i32(v: i32) -> QKind {
        use QKind::*;
        [Select, Insert, Update, Upsert, Delete].get(v as usize).copied().unwrap_or(Select)
    }
}

/// A `where "..." [when cond]` or a `set "..."` line of a generated statement.
#[derive(Clone, Debug, Default)]
pub struct QryClause {
    pub loc: Loc,
    /// the fragment as written (escapes intact), for --dump-qry
    pub text: String,
    /// ...read: text and binds
    pub frag: QTemplate,
    /// `where` only; None = always
    pub when: Option<QExprPtr>,
    pub when_text: String,
    /// the block it was reused from
    pub from: String,
}

/// `limit: 20` or `limit: count` (an int property); the same for `offset:`.
#[derive(Clone, Debug, Default)]
pub struct QryLimit {
    pub is_prop: bool,
    pub value: i64,
    pub prop: String,
}

/// One table column paired with the property or instance member that feeds it -- or, for
/// the columns that say which row, that names it.
#[derive(Clone, Debug, Default)]
pub struct GenCol {
    pub loc: Loc,
    /// as the table spells it
    pub column: String,
    /// the property, or the instance's member
    pub member: String,
    /// names the row (a WHERE), else a value written
    pub key: bool,
    /// a column of the table's key (an upsert never updates it)
    pub table_key: bool,
    /// paired by `map natural`
    pub natural: bool,
    /// left out while the member holds its default
    pub omit: bool,
    /// ...and the new rowid goes back into the member
    pub writeback: bool,
    /// an enum member is written as its name: the column is TEXT
    pub text_enum: bool,
    pub has_on_null: bool,
    pub on_null: QLiteral,
    pub on_null_enum: String,
    pub via: String,
}

/// A statement written from the table's columns and their members.
#[derive(Clone, Debug, Default)]
pub struct QryPlan {
    pub column_mode: bool,
    pub table: String,
    /// in the order they are written
    pub cols: Vec<GenCol>,
    /// an upsert's target columns
    pub conflict: Vec<String>,
    /// a fragment update/delete that says `limit`
    pub limit_form: bool,
}

/// What the check learnt of one result column.
#[derive(Clone, Debug, Default)]
pub struct ResultCol {
    /// the name SQLite gave it: `n:int`
    pub raw: String,
    /// ...without the `:type` suffix
    pub name: String,
    pub has_suffix: bool,
    pub suffix_type: QColType,
    pub suffix_optional: bool,
    /// a suffix, or a table column behind it
    pub type_known: bool,
    pub ty: QColType,
    pub nullable: bool,
}

/// Filled in by the check.
#[derive(Clone, Debug)]
pub struct Checked {
    /// the prepare pass happened
    pub ran: bool,
    /// a hole can write text nobody knows
    pub free_hole: bool,
    /// ...and which one
    pub why_free: String,
    /// the statement of each combination
    pub variants: Vec<String>,
    /// Bind piece id -> 0 int, 1 text
    pub bind_as: BTreeMap<i32, i32>,
    pub hole_count: i32,
    pub has_columns: bool,
    pub columns: Vec<ResultCol>,
    /// a `*` in a select list: the device may return more
    pub has_star: bool,
    /// a top-level UNION / EXCEPT / INTERSECT
    pub compound: bool,
    /// every form returns the same columns
    pub columns_agree: bool,
    /// ...and if not, how
    pub columns_differ: String,
    pub prepare_failed: bool,
}

impl Default for Checked {
    fn default() -> Self {
        Checked {
            ran: false,
            free_hole: false,
            why_free: String::new(),
            variants: Vec::new(),
            bind_as: BTreeMap::new(),
            hole_count: 0,
            has_columns: false,
            columns: Vec::new(),
            has_star: false,
            compound: false,
            columns_agree: true,
            columns_differ: String::new(),
            prepare_failed: false,
        }
    }
}

/// One rule of a row mapping (dil_qry_map.cpp).
#[derive(Clone, Debug, Default)]
pub struct MapRule {
    /// lower case, without a suffix: what a result column is matched by
    pub column: String,
    /// the member it feeds
    pub member: String,
    /// a `map natural` rule: a missing member is not a mistake
    pub natural: bool,
    /// the map line it came from
    pub order: i32,
    /// a case of the by-name assign function
    pub slot: i32,
    /// rules with one member compete
    pub member_id: i32,
    pub has_on_null: bool,
    pub on_null: QLiteral,
    pub on_null_enum: String,
    pub via: String,
    pub loc: Loc,
}

#[derive(Clone, Debug, Default)]
pub struct GenMember {
    pub name: String,
    pub ty: QColType,
    pub optional: bool,
}

/// The row mapping, filled in by the mapping pass for a query with a row payload.
#[derive(Clone, Debug, Default)]
pub struct Mapping {
    /// this query fills an entity
    pub rows: bool,
    /// List or One
    pub shape: QReturns,
    /// its C++ name (`Row` for a generated one)
    pub entity: String,
    /// dilc writes the struct
    pub generated: bool,
    /// columns by position, else by name
    pub fixed: bool,
    pub rules: Vec<MapRule>,
    /// a generated struct's
    pub members: Vec<GenMember>,
    /// checked: the rules that land on a column the build knows, and the column each is on
    pub hit_rules: Vec<i32>,
    pub hit_at: Vec<i32>,
}

/// A Database a query names: in this file, or in one of the context files sema was given.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum QryDbRef {
    /// `QryFile::databases[i]`
    Own(usize),
    /// `QrySemaOptions::context[file].databases[i]`
    Context(usize, usize),
}

#[derive(Clone, Debug, Default)]
pub struct QryQuery {
    pub loc: Loc,
    /// the block's name: the C++ class
    pub name: String,
    /// the group it sits in; empty at the top
    pub group: String,
    pub uses: Vec<QryUse>,
    pub id: QOpt<String>,
    pub database: QOpt<String>,
    pub table: QOpt<String>,
    /// `query: "..."`, as written, for --dump-qry
    pub sql_text: QOpt<String>,
    /// QReturns
    pub returns: QOpt<i32>,
    /// `returns: list T?` / `returns: map K -> V?`: the types, beside `returns`
    pub values_key: QColType,
    pub values_type: QColType,
    pub values_optional: bool,
    /// `entity: native "app::Post"`; absent: dilc writes a struct
    pub entity: QOpt<String>,
    /// it came from the group: a default, which a query that returns no rows ignores
    pub entity_group_default: bool,
    /// the same for `table:` and `database:` (dilc review 2026-10-19)
    pub table_group_default: bool,
    pub database_group_default: bool,
    /// `kind:` / `query:` that arrived by `use`: the block they came from and the `use`
    /// line
    pub kind_from: String,
    pub query_from: String,
    pub kind_from_loc: Loc,
    pub query_from_loc: Loc,
    /// `entity: native "T" boxed`
    pub entity_boxed: bool,
    pub unchecked: bool,
    pub unchecked_loc: Loc,
    pub props: Vec<QryProp>,
    pub requires: Vec<QryRequire>,
    /// in the order they run
    pub maps: Vec<QryMap>,
    /// QKind
    pub kind: QOpt<i32>,
    pub wheres: Vec<QryClause>,
    pub sets: Vec<QryClause>,
    /// `where all`: no condition, on purpose
    pub where_all: bool,
    pub where_all_loc: Loc,
    /// `order: "id DESC"`, as written
    pub order: QOpt<String>,
    /// ...read: it may hold a {{ }} and binds
    pub order_tmpl: QTemplate,
    pub limit: QOpt<QryLimit>,
    pub offset: QOpt<QryLimit>,
    /// `instance: post` / `instances: post`: the row's name
    pub instance: QOpt<String>,
    pub instance_many: bool,
    /// `instances: posts as post`
    pub instance_as: QOpt<String>,
    /// `returning "id, created_at"` on a generated write
    pub returning: QOpt<String>,
    pub returning_cols: Vec<String>,
    /// `conflict: "a, b"`
    pub conflict: QOpt<String>,
    pub conflict_cols: Vec<String>,
    /// `into model "app::recent_posts()" [key "id"]`
    pub into_model: QOpt<String>,
    pub model_key: QOpt<String>,
    /// Under --sqlite android, a hand-written upsert rewritten for SQLite 3.22
    pub update_first: String,
    pub update_first_binds: i32,
    /// sql_text, read into pieces
    pub tmpl: QTemplate,
    /// a `query:` or a `kind:`: a class of its own
    pub has_query: bool,
    pub plan: QryPlan,
    // Filled in by sema.
    pub resolved: bool,
    pub resolving: bool,
    pub chain: i32,
    pub final_id: String,
    pub db: Option<QryDbRef>,
    // Filled in by the check.
    pub checked: Checked,
    pub mapping: Mapping,
}

impl QryQuery {
    /// The name a row is read by: the `as` word, else the instance's own.
    pub fn row_name(&self) -> &str {
        if self.instance_as.set { &self.instance_as.v } else { &self.instance.v }
    }
    pub fn is_generated(&self) -> bool {
        self.kind.set
    }
}

#[derive(Clone, Debug, Default)]
pub struct QryGroup {
    pub loc: Loc,
    pub name: String,
    pub database: QOpt<String>,
    pub table: QOpt<String>,
    pub entity: QOpt<String>,
    pub entity_boxed: bool,
}

#[derive(Clone, Debug)]
pub struct QryFile {
    /// the `native { }` bodies, pasted into the generated header
    pub native: String,
    pub natives: Vec<NativeBlock>,
    pub enums: Vec<QryEnum>,
    pub databases: Vec<QryDatabase>,
    pub groups: Vec<QryGroup>,
    /// every block, grouped or not, in file order
    pub queries: Vec<QryQuery>,
    pub next_id: i32,
}

impl Default for QryFile {
    fn default() -> Self {
        QryFile { native: String::new(), natives: Vec::new(), enums: Vec::new(), databases: Vec::new(), groups: Vec::new(), queries: Vec::new(), next_id: 1 }
    }
}

/// What expressions are checked against (dilc's QScope).
#[derive(Clone, Copy, Debug, Default)]
pub struct QScope<'a> {
    pub props: Option<&'a [QryProp]>,
    pub enums: Option<&'a [QryEnum]>,
    /// `table` names a string
    pub has_table: bool,
    pub table: &'a str,
    /// `post`, when the query takes one: `post.x` reads a member
    pub instance: &'a str,
}

/// One text a hole can come to, as pieces (Text and Bind).
#[derive(Clone, Debug, Default)]
pub struct QAlt {
    pub pieces: QTemplate,
}

/// sema's options (dilc's QrySemaOptions).
#[derive(Clone, Debug, Default)]
pub struct QrySemaOptions {
    /// the directory the .qry sits in
    pub dir: String,
    /// its path, for a message
    pub file: String,
    /// The other .qry files the app compiles: their Databases are visible here and their
    /// ids and enums must not collide with this file's.
    pub context: Vec<Rc<QryFile>>,
    pub context_names: Vec<String>,
    pub context_dirs: Vec<String>,
}

/// What a query's rows go into (dilc's QryMapContext).
#[derive(Clone, Copy, Debug, Default)]
pub struct QryMapContext<'a> {
    pub known: &'a [String],
    pub enums: Option<&'a [QryEnum]>,
}

/// The order the members of a row are set in.
#[derive(Clone, Copy, Debug, Default)]
pub struct QryMapRuleOrder {
    pub natural: bool,
    /// where it lands (by position) -- or -1 by name
    pub column: i32,
    /// its map line
    pub order: i32,
}

// ---- the queries a .dil is compiled against ----

#[derive(Clone, Debug)]
pub struct QryCatalogEntry {
    /// the file, and the query's index in it
    pub file: Rc<QryFile>,
    pub query: usize,
    /// "app.qry.h", as the generated screen includes it
    pub header: String,
    /// the namespace its classes went into, "qry" by default
    pub ns: String,
    /// "app/app.qry", for a message
    pub source: String,
}

impl QryCatalogEntry {
    pub fn q(&self) -> &QryQuery {
        &self.file.queries[self.query]
    }
}

#[derive(Clone, Debug, Default)]
pub struct QryCatalog {
    /// Kept here: the .qry files the catalog points into.
    pub files: Vec<Rc<QryFile>>,
    pub entries: Vec<QryCatalogEntry>,
}

impl QryCatalog {
    pub fn find(&self, id: &str) -> Option<usize> {
        self.entries.iter().position(|e| e.q().final_id == id)
    }
    pub fn ids(&self) -> Vec<String> {
        self.entries.iter().map(|e| e.q().final_id.clone()).collect()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum QryResultReadKind {
    #[default]
    Value,
    Found,
    Exists,
    Member,
}

/// What a .dil can read of a Query's answer, after `result.`.
#[derive(Clone, Debug, Default)]
pub struct QryResultRead {
    /// what the .dil writes after `result.`
    pub name: String,
    pub kind: QryResultReadKind,
    /// Int, Real, Bool or String: what DIL sees
    pub ty: QType,
    /// Member: the member of the row
    pub member: String,
    /// Member: an std::optional<T>
    pub optional: bool,
    /// Found: the row is a `boxed` std::unique_ptr
    pub boxed: bool,
}
