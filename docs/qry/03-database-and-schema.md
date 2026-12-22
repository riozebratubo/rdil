# 3. Database and schema

rdilc checks every statement against a schema it knows at build time. That schema comes
from a `Database` block, which owns a database file's **migrations** and its **table
descriptions**.

```qry fragment
Database {
    id: library                          // required: the Rust module qry::library
    connection: per_thread               // optional: `app` (default) or `per_thread`
    source: "schema/users.db"            // optional: the default `source:` of its tables
    versions: table "dil_schema"         // optional: keep the version in a table, not user_version

    // Tables this app creates ...
    Migration { version: 1; sql: "CREATE TABLE posts(id INTEGER PRIMARY KEY, text TEXT NOT NULL, user_id INTEGER)" }
    Migration { version: 2; sql: "CREATE INDEX posts_user ON posts(user_id)" }

    // ... and tables that already exist, described.
    table users {
        column int    id    key
        column string name
        column string bio   null
    }

    function rank(2)                     // an SQL function the app registers
    collation natural_order              // a collation the app registers
}
```

## Choosing the Database a query runs on

A query names its Database with `database: id`, on the block or inherited from its group.
When the app's `.qry` files declare only one Database, the line can be left out. With
several, a query that names none is an error that lists them.

Each Database becomes `mod qry::<id>` with:

```rust
pub fn desc() -> &'static DatabaseDesc;
pub fn migrate(db: &mut Database) -> Outcome;
pub fn check_schema(db: &mut Database) -> CheckResult;
// with `connection: app` (the default): the app's connection handed in (chapter 9)
pub fn use_db(db: &Database);
pub fn unuse();
pub fn handed() -> Option<Target>;
// with `connection: per_thread` (chapter 9): the layer's own connections
pub fn open(path: &str, options: rdil_sql::Options) -> Outcome;
pub fn close();
pub fn migrate_here() -> Outcome;                 // on this thread's connection
pub fn check_schema_here() -> CheckResult;
pub fn with_connection<R>(f: impl FnOnce(&mut Database) -> R) -> Result<R, String>;
```

A `connection: per_thread` Database also gets `home()`, the layer that holds them
(chapter [9](09-threads-and-models.md)). DIL's `connection()` pointer is
`with_connection(f)` here, and its argument-less `migrate()` / `check_schema()` are
`migrate_here()` / `check_schema_here()`: Rust has no overloading.

## Migrations

```qry fragment
Migration {
    version: 3
    sql: "ALTER TABLE posts ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0"
}
```

- `version:` is a whole number from 1, unique within the Database. Migrations run in
  version order, whatever order they're written in.
- `sql:` is one string. It may hold several statements separated by `;`.
- At build time rdilc runs every migration, in order, inside the same kind of transaction
  `migrate()` will give it, to build the schema it checks queries against. So a migration
  that doesn't run is a build error. A migration that says `BEGIN`, `COMMIT` or `VACUUM`
  also fails the build, and `PRAGMA journal_mode` and `PRAGMA foreign_keys` are refused
  (SQLite ignores them inside a transaction; `migrate()` turns foreign keys off around each
  step itself).
- With a `Baseline`, the proof that its schema and the chain's agree also compares each
  column's `COLLATE`, `CHECK` and `GENERATED` expression, the table's `CHECK`s and
  `STRICT`.

### What `migrate()` does at run time

`qry::<id>::migrate(db)` runs every migration the file has not had yet, in order:

1. it reads the current version (`PRAGMA user_version`, or the versions table);
2. for each newer migration: foreign keys off (*outside* any transaction, since
   `PRAGMA foreign_keys` does nothing inside one), `BEGIN`, the migration, the version
   bump, `PRAGMA foreign_key_check`, then commit or roll back, then foreign keys back on;
3. a migration that **adds** a foreign-key violation is rolled back, and `migrate()` fails
   with `Failure::Migration`. The check runs before and after and compares, so a shared
   database that already has violations is not locked out of every migration.

Foreign keys are off because SQLite's recipe for a change `ALTER TABLE` can't make
(create a new table, copy, drop the old one, rename) would otherwise cascade-delete every
child row when the old table is dropped.

- `migrate()` called inside a transaction fails clearly.
- The `Outcome`'s `changes` is the number of migrations it ran.
- `migrate()` is never called for you. `open()` on a `per_thread` Database does not
  migrate either.

### Where the version lives

By default the version is SQLite's `PRAGMA user_version`. **A database the app shares**
with another program (calibre's `metadata.db`, another app's file) has a `user_version`
that belongs to that program. Give it a table of the Database's own instead:

```qry fragment
versions: table "dil_schema"            // a one-row table; the name must be an identifier
```

When a Database has migrations and a `source:` whose file shows a `user_version` its
migrations don't account for, rdilc refuses it and asks for `versions: table`.

### Files an older build of the app made

Write migrations with `IF NOT EXISTS` so that a file an older build made (at
`user_version` 0) still opens. The converted apps keep the original app's own version table as
the authority:

- migration 1 is the whole schema, `IF NOT EXISTS` throughout;
- the app reads the old version first and runs the column fixes a file that old needs, as
  SQL text in the app's code, because they name columns the schema already has;
- when that version is behind the current one, the app sets `user_version` back to 0 so
  the idempotent migration runs again. An index that a pass which died never made is made
  then;
- then it stamps the version.

An app's `deck.qry` and the four G7 ports (another app, a third app, the skeleton,
An app) work this way.

The legacy steps can also live in the `.qry` itself:
`versions: table "schema_version" column "version"` counts in the app's own version table,
`ensure column t.c "decl"` in a Migration adds a column only when the file lacks it, and a
`Baseline { version: n; sql: "..." }` is what an empty file runs instead of the first `n`
migrations, with rdilc proving that a fresh file and an old one end with the same schema.
An app's and another app's `.qry` hold their original apps' whole histories this way and their
app code calls `migrate()` and nothing else. See "A file an older app made" in the reference
(`docs/REFERENCE.md`, "Data: SQL, ZIP and XML").

## Table descriptions

A `table` describes a table the app doesn't create: one that already exists in a file
another program made, or one made outside the migrations.

```qry fragment
table users {
    source: "schema/users.db"        // optional: compare with this file
    force                            // optional: a mismatch with the source only warns
    unchecked                        // optional: silence this table's warnings
    column int    id       key       // part of the primary key
    column string name
    column string bio      null      // may hold NULL
    column string created  default   // the database fills it
    column int    total    readonly  // a generated column: read, never written
}
```

- **Column types**: `int`, `real`, `string`, `bool`, `bytes` (a blob).
- **Attributes**, in any order after the name:
  - `key`: a column of the primary key. It finds the row in a generated update or delete,
    and is the default upsert target. A single `int` key counts as the rowid alias, which
    an insert leaves out while its member is 0 and fills in afterwards.
  - `null`: the column may hold NULL. A struct rdilc writes gets an `Option` member for
    it.
  - `default`: the database fills the column, so a generated insert leaves it out while
    the member holds its default value. This is only a flag: the value is the database's.
  - `readonly`: a generated column. It is read, and naming it in a write is an error.
  - `unique`: the column has a UNIQUE index of its own, which an upsert's `conflict:`
    (or `ON CONFLICT (...)`) can name.
- **`unique (a, b)`** on a line of its own: a UNIQUE index over several columns, for the
  same purpose. The columns have to be described ones.
- rdilc builds the description into its schema as a `CREATE TABLE` of just the described
  columns (with its `key`, `unique` and `unique (...)` constraints), so queries are
  checked against what was described. With a `source`, **the source's own UNIQUE
  indexes** over described columns are copied onto it too, and a `unique` the source
  does not have is a mismatch (an error, or with `force` a warning).
- For a migrated table, or one with a `source`, rdilc reads `key`, `null`, `default`,
  `readonly` and NOT NULL from the real schema: a column the source lets hold NULL is an
  `Option` member whatever the description says, and a NOT NULL column with no
  default that a generated insert leaves out is warned about. A bare description has to
  spell them. Attributes a description adds are combined with what the source says.

**A table both migrated and described (or given a `source`) is an error.** A migrated
table is described by its migrations.

### `source:`: comparing with a real file

`source:` names a file to compare a description with. It is relative to the `.qry`'s
directory, and can be set per table or once on the Database as the default.

- A **`.db`** file is opened read-only and only its schema is read.
- A **`.sql`** file is run into an empty in-memory database first.

SQLite reduces a declared type to an **affinity**, and the comparison goes by affinity:

| Described | Matches |
|---|---|
| `int` | INTEGER or NUMERIC |
| `real` | REAL or NUMERIC |
| `bool` | INTEGER or NUMERIC |
| `string` | TEXT |
| `bytes` | BLOB |

- A described table or column the source doesn't have, or a column of another affinity,
  is a **build error**. With `force` it is a warning instead.
- A column the source declares with **no type** matches any described type, with a
  warning. The description is then the only statement of what the column holds.
- An extra column in the real table is fine.
- A table with no `source` is guarded only by `check_schema()` at run time.

### `force` and `unchecked`

The one rule for the whole language: **`force` turns errors into warnings; `unchecked`
silences warnings.** Neither does the other's job, so a forced mismatch still warns
unless the table also says `unchecked`.

## `check_schema()` at run time

```rust
let c = qry::library::check_schema(&mut db);
if !c.success {
    for p in &c.problems {
        log(p); // what is missing or of another type
    }
}
```

`check_schema()` compares every described table with the database's own
(`PRAGMA table_info`), by affinity. It also checks that every `function` and `collation`
the Database names was registered on the connection. Every difference is listed in
`problems`, and the outcome's failure is `Failure::Schema`. Migrated tables are not
compared: their migrations describe them.

## Functions and collations

```qry fragment
function rank(2)            // two arguments
function fold(*)            // any number
collation natural_order
```

An app can register its own SQL functions and collations on its connection
(`rdil_sql::Database::create_function`, `create_collation`). rdilc's SQLite doesn't know them, so without these lines
every query that uses one would fail the build. rdilc registers a stub for each so those
queries prepare, and `check_schema()` verifies at run time that the app really registered
them.

A Database built for Android's own SQLite (`SQLITE system`) can't declare either: Android
takes no C callbacks into its engine, so it is a build error (chapter
[11](11-sqlite-and-android.md)).
