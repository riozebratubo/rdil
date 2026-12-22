# 8. The Rust API

For `x.qry`, rdilc writes `qry_x.rs` into the build's `OUT_DIR`, and the app's glue
includes it: everything a `.qry` declares is under the module `crate::qry`. Bring it into
a file that runs queries:

```rust
use crate::qry;
```

The generated code is written against `rdil_sql::qry`. **Nothing panics**: every way a run
can go wrong is a `Failure` on the outcome.

## What the module declares

```rust
pub mod qry {
    pub enum Order { ASC, DESC }                  // each `enum`, with SqlEnum (name_of, from_name)

    pub mod notes {                               // each Database, by its id
        pub fn desc() -> &'static DatabaseDesc;
        pub fn migrate(db: &mut Database) -> Outcome;
        pub fn check_schema(db: &mut Database) -> CheckResult;
        pub fn use_db(db: &Database);  pub fn unuse();  pub fn handed() -> Option<Target>;
        // connection: per_thread adds home(), open(), close(), with_connection(),
        // migrate_here(), check_schema_here()
    }

    pub mod Notes {                               // each group
        pub struct AddNote { /* ... */ }          // each query block
        pub struct Newest { /* ... */ }
    }

    pub struct TopLevelQuery { /* ... */ }        // a block outside any group
}
```

(The names keep the `.qry`'s spelling, so a group's module is `Notes`, capitalised.)

## A query's struct

```rust
pub struct NewestRow { pub id: i64, pub title: String, pub stars: i64 } // the struct rdilc
                                                  // wrote (rows only), or the entity itself
pub struct NewestResult {                         // derefs to Outcome
    pub outcome: Outcome,
    pub row: Option<NewestRow>,                   // returns: one
}

impl Newest {
    pub fn new() -> Newest;
    pub fn id() -> &'static str;                  // "newest": the registry key
    pub fn desc() -> &'static QueryDesc;

    pub fn set_minStars(&mut self, v: i64) -> &mut Newest; // one chainable setter per property

    pub fn run(&self, db: &mut Database) -> NewestResult;  // blocking, on the calling thread
    pub fn run_async(&self, cx: &mut Cx, db: &Database,
                     done: impl FnOnce(&mut Cx, &mut NewestResult) + 'static) -> Handle;
    // ...
}
```

**Setters.** `set_<property>(value)` per property, returning `&mut Self`, so calls chain:
`qry::Notes::AddNote::new().set_title("x").set_stars(2).run(&mut db)`. Types are as
chapter [4](04-properties-and-require.md) lists. An optional property is unset until its
setter is called.

**`run()` forms.** What `run` takes depends on the block:

| Block | `run` |
|---|---|
| properties only | `run(&mut db)` |
| `instance:` on an insert or upsert | `run(&mut db, &mut row)`: the new key goes back into `row` |
| `instance:` on an update, delete or select | `run(&mut db, &row)` |
| `instances:` | `run(&mut db, &mut rows)` (insert/upsert) or `&rows` (update/delete), a `Vec<Entity>` |
| `instances:` of a `boxed` entity | the same, with a `Vec<Box<Entity>>` |
| `connection: per_thread` Database | `run_here()` / `run_here(&mut row)` instead: this thread's connection |
| `into model` | `run(cx, &mut db)` (it lands the rows), `run_raw(&mut db)` (rows left in the result) and `land(cx, &mut result)` |

Rust has no overloading, so the forms that DIL tells apart by their arguments have names
of their own: `run_here` (DIL's `run()` with no `db`), `run_async_here`, and `run_raw`.
Every struct also has `run_async(...)` (chapter [9](09-threads-and-models.md)) and an
associated `run_text(&mut db, &Fields)` that the registry calls.

**Result payloads**, by `returns:` (chapter [6](06-results-and-mapping.md)):

| `returns:` | Field |
|---|---|
| `list` | `rows: Vec<Row>` |
| `one` | `row: Option<Row>` |
| `list` with a `boxed` entity | `rows: Vec<Box<Row>>` |
| `one` with a `boxed` entity | `row: Option<Box<Row>>` |
| `exists` | `exists: bool` |
| `scalar int\|real\|string\|bool` | `scalar: Option<i64\|f64\|String\|bool>` |
| `list T`, `list T?` | `values: Vec<T>`, `values: Vec<Option<T>>` |
| `map K -> V`, `map K -> V?` | `values: BTreeMap<K, V>`, `values: BTreeMap<K, Option<V>>` |
| `changes`, `none`, or a write | the plain `Outcome` (in `outcome`) |

A Result is moved, never copied: take the rows with `std::mem::take(&mut r.rows)`.
`run_async()` hands `done` a `&mut Result`, so the callback can take the rows out on the
frame thread; and `instances:` given to `run_async()` are moved in (DIL copies them):

```rust
qry::Profiles::ListProfiles::new().run_async(cx, &db, |cx, r| {
    let profiles = std::mem::take(&mut r.rows); // ownership taken on the frame thread
    show_profiles(cx, profiles);
});
```

## `Outcome`

```rust
pub struct Outcome {
    pub success: bool,
    pub failure: Failure,    // Failure::None on success
    pub sqlite_code: i32,    // SQLite's primary result code when it refused, else 0
    pub message: String,     // names the clause, the property, or SQLite's own text
    pub changes: i32,        // rows inserted, updated or deleted (migrate(): migrations run)
    pub last_rowid: i64,     // the new rowid of an INSERT; 0 when it inserted none
    pub elapsed_us: i64,
    pub row_count: i64,      // rows a list / one came back with, or that went into the model
}
impl Outcome {
    pub fn summary(&self) -> String;
}
```

`summary()` is one line for a log or a screen: `ok, 1 row, rowid 7, 412 us` or
`require: a note needs a title`. `rdil_sql::qry::failure_name(f)` gives the short
lower-case name of a failure.

### `Failure`

| Value | When |
|---|---|
| `None` | it worked |
| `MissingField` | a required property was never set (before the connection is touched) |
| `Require` | a `require` line was false; `message` is its text |
| `UnknownField` | the registry was given a property the query doesn't have |
| `BadField` | ...or a string that isn't the property's type |
| `NoQuery` | the registry knows no query by that id |
| `Instance` | the registry was asked to run a query that takes an object |
| `NotOpen` | no connection: a closed `Database`, a `per_thread` one never opened, `:memory:` with `run_async`, a `Query` with nothing handed in |
| `Busy` | `SQLITE_BUSY` / `SQLITE_LOCKED` |
| `Constraint` | a UNIQUE, NOT NULL, FOREIGN KEY or CHECK constraint |
| `Sql` | anything else SQLite refuses (and an interrupted statement) |
| `BadColumn` | the statement returned a different number of columns than it was built for: a described table that drifted |
| `Migration` | a migration did not run, or cannot run here (inside a transaction) |
| `Schema` | `check_schema()` found differences |

The same values reach a `.dil` screen as the `QryFailure` enum (chapter
[10](10-query-element.md)).

## Transactions across queries

There is no declarative transaction block yet. Group queries with
`rdil_sql::Transaction`:

```rust
let mut tx = rdil_sql::Transaction::new(&mut db);
if tx.ok()
    && qry::Notes::AddNote::new().set_title("a").run(tx.db()).success
    && qry::Notes::AddNote::new().set_title("b").run(tx.db()).success
{
    tx.commit(); // otherwise dropping it rolls back
}
```

A batch (`instances:`) already runs in its own transaction, or in a savepoint inside
yours.

## The string-keyed registry

The generated code registers its queries at start-up, one descriptor per block. A query
can then be run by its id, with its properties as text:

```rust
use rdil_sql::qry as q;

let params: q::Fields = vec![("owner".into(), "7".into())];
let r = q::run(&mut db, "countOwner", &params);
if r.success && r.has_text {
    show(&r.text);                                  // the scalar, as text
}

q::run_per_thread("countOwner", &params);           // a per_thread Database: this thread's connection
q::run_async(cx, &db, "countOwner", params, |_cx, r| { /* ... */ }); // on the worker
let d = q::find_query("countOwner");                // None when no .qry declared it
```

- `Fields` is `Vec<(String, String)>`.
- Values are parsed by the property's type: an integer, a real, `true`/`false`, an enum's
  name. A list is its elements separated by commas, with a comma inside a string element
  written `\,`.
- Without the compiler's typing, `UnknownField` and `BadField` stand in for it. An
  unknown id is `NoQuery`, and a query that takes an object is `Instance`.
- `TextResult` adds `text` / `has_text` (a scalar result as text), and `exists`, to the
  `Outcome`, with `row_count` for rows. Rows, `list T` and `map K -> V` give the facts
  only: `row_count`, never the values.
- There is no registry `run_async` for a `per_thread` Database yet (DIL's
  `run_async(id, params, done)`); run the typed query's `run_async_here` instead.

`QueryDesc` (from `desc()` or `find_query`) describes a query as static data: `id`,
`name`, `group`, `database`, `file`, `line`, its `fields` (name, type, required, optional,
enum name), and whether it was `checked` at build time.
