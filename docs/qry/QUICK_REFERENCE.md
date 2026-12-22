# `.qry` quick reference

Every construct on one page. Chapter numbers point into [the full documentation](README.md).

## Two rules first

- **`{x}` binds a value** (`?N`, never spliced). **`{{ expr }}` writes text** into the SQL.
  In a `.dil` string, `{x}` writes text, so SQL is only ever written in a `.qry`. [5]
- **`force` turns errors into warnings; `unchecked` silences warnings.** [3, 5]

## File skeleton

```qry fragment
native {                                         // Rust for the generated module [2]
use crate::app::Post;
}

enum Order { ASC, DESC }                         // Low = 1, Mid, ... [2]

Database {                                       // [3]
    id: library                                  // required
    connection: per_thread                       // or app (default) [9]
    source: "schema/app.db"                      // default source for described tables
    versions: table "dil_schema"                 // default: PRAGMA user_version
    Migration { version: 1; sql: "CREATE TABLE posts(id INTEGER PRIMARY KEY, text TEXT NOT NULL, user_id INTEGER)" }
    table users {                                // an existing table, described
        source: "schema/users.db"; force; unchecked
        column int id key
        column string bio null                   // types: int real string bool bytes
        column string created default            // attrs: key null default readonly
    }
    function rank(2)                             // or (*)
    collation natural_order
}

ByUser {                                         // a fragment: no query, used by others [2]
    property int userId
    require userId >= 1 "userId must be positive"
}

Posts {                                          // a group: module + defaults [2]
    table:    "posts"                            // a group may only say table / database / entity
    database: library
    entity:   native "app::Post"

    PostsOfUser { use ByUser; kind: select; where "user_id = {userId}" }
}
```

## Block lines [2]

| Line | |
|---|---|
| `id: name` | registry / `Query` id. Default: the name with its leading acronym lower-cased (`GetPosts` → `getPosts`, `URLCache` → `urlCache`). Unique app-wide |
| `database: id` | which Database. Needed only when there are several |
| `table: "name"` | for `{{table}}` and generated statements |
| `query: "SQL"` | hand-written SQL [5] |
| `kind: select\|insert\|update\|upsert\|delete` | rdilc writes the SQL [7]. Not with `query:` |
| `returns: ...` | the result shape [6] |
| `entity: native "app::T"` | the app's class for rows / instances [6] |
| `use Block` / `use Group.Block` | take another block's lines. Precedence: group < each use, in order < own lines; max depth 8 |
| `property ...`, `require ...`, `map ...` | repeatable [4, 6] |
| `where`, `set`, `order:`, `limit:`, `offset:`, `instance(s):`, `returning`, `conflict:` | generated statements only [7] |
| `into model "expr" [key "member"]` | rows into a model [9] |
| `unchecked` | skip the build-time prepare and silence its warning [5] |

## Properties [4]

```qry fragment
property int          userId                    // required -> MissingField when unset
property int          count: 100                // default
property int          tag: null                 // optional: unset binds NULL
property real         price: 0.5
property bool         done: false
property string       search: ""
property Order        order: Order.ASC
property list<int>    ids                       // also list<real>, list<string>; default [1, 2]
```

Rust: `set_<name>(v)` (the property's own spelling), chainable. Not property names: `and or not true false null table`.

## Expressions (`require`, `when`, `{{ }}`) [4]

`12 -3 0.5 "s" 's' true false null` · `prop` · `table` · `Enum.Value` · `prop.length` ·
`row.member` · `! not -` · `* / %` · `+ -` (`+` joins strings) ·
`== != < <= > >=` (no chains) · `&& and` · `|| or` · `c ? a : b` · `( )`

- An optional property alone means "is set" (an optional `bool` is its value).
- `null` is only compared with `==` / `!=`, and only against a property or member.
- `require <cond> "<message>"`: checked in order, before touching the connection →
  `Failure::Require`.

## SQL templates [5]

| Write | Means |
|---|---|
| `{x}` | bind property `x` |
| `{x:int}` / `{x:text}` | bind as int / as text. Needed for an enum whose column rdilc can't tell |
| `{row.member}` | bind an instance member |
| `IN ({ids})` | one mark per list element. `IN ()` for an empty list (no row) |
| `{{table}}` | the `table:` text |
| `{{order}}` | an enum property's value name |
| `{{ c ? 'AND a = {a}' : '' }}` | a conditional fragment. Its binds count only when taken |
| `{{ c ? \"x = 'done'\" : '' }}` | a fragment holding SQL quotes (or `'x = \'done\''`) |
| `\{` `\}` | literal braces |

- Checkable holes (literals, enums, `table`, `? :` / `+` of those): **every combination
  is prepared**, at most **64**.
- A string or int property in a hole is free text: unchecked, with a warning. Write
  `unchecked` to accept it.
- Unchecked queries map rows **by name at run time** and use an LRU cache (32). Checked
  queries' statements are pinned.

## Results [6]

| `returns:` | Rust field |
|---|---|
| `list` | `rows: Vec<Row>` |
| `one` | `row: Option<Row>` |
| `exists` | `exists: bool` |
| `scalar int\|real\|string\|bool` | `scalar: Option<T>` (`None` for no row / NULL) |
| `list T` / `list T?` | `values: Vec<T>`: column 1 of each row (`T?`: `Option`) |
| `map K -> V` / `map K -> V?` | `values: BTreeMap<K, V>`: column 1 -> column 2, last duplicate wins |
| `changes`, `none` | the plain `Outcome` |

`T K V` are `int real string bool bytes`; a NULL is the zero (or `None` for `?`). `list T`
and `map` are Rust only: no entity, `map` line or `into model`; a `Query` has no
`result.values`.

Defaults: a generated select gives `list`. A `query:` with its own `entity:` gives
`list`. A `query:` with no entity gives nothing, so a hand-written SELECT says `returns:`.

**`Row` is the row type itself, not a wrapper.** With `entity: native "app::T"` it is
`crate::app::T`, so `rows` is `Vec<crate::app::T>`. With no entity, it is the struct
rdilc writes, `<Query>Row` beside the query (`qry::Group::QueryRow`). Rows come in a
`Vec`, as in `.req`.

**Row type**: `entity: native "app::T"`, or a struct rdilc writes from the columns. An
explicit `map` line reads and writes the app type's public field; a pairing by name goes
through `rdil_sql::qry::Entity`, which `rdil_sql::entity!` implements on a struct (a
missing field is skipped). `entity: native "app::T" boxed`: `rows` is `Vec<Box<T>>`,
`row` an `Option<Box<T>>`, `instances:` a `Vec` of them; not with `into model`. Nullable
columns become `Option`, and
every column of a LEFT/RIGHT/FULL JOIN is optional. Name an expression's type with
`AS "n:int"` (`int real string bool bytes`, `?` = may be NULL).

## `map` [6]

```qry fragment
map natural                          // the default when there is no map line
map natural camel                    // user_id -> userId (instead of the exact name)
map title -> heading
map user_id -> owner on null -1      // both ways: owner == -1 is written as NULL
map tags -> tags via "app::TagsCodec"   // static from_db(In) / to_db(Member)
map "odd name" -> member
map { a -> x; b -> y }
```

The later line wins for a member. **Set order**: everything `natural` pairs, by column,
then the explicit lines as written (so a setter that resets another member goes first).
With explicit lines and no `natural`, only those lines apply. Enums read from an integer or a name (`from_name`), and
are written as an int (INTEGER column) or a name (TEXT column).

## Generated statements [7]

```qry fragment
All      { kind: select }                                       // every column, by name
Find     { kind: select; property int id; where "id = {id}"; returns: one }    // + LIMIT 1
Page     { kind: select; property int o: null; property int n: 20; property int skip: 0
           where "owner = {o}" when o; order: "id DESC"; limit: n; offset: skip }
Add      { kind: insert; instance: post }                       // run(db, post); key written back
AddAll   { kind: insert; instances: posts }                     // one transaction, all or nothing
Save     { kind: upsert; instance: post; conflict: "slug" }     // default target: the key
Rename   { kind: update; property int id; property string text; set "text = {text}"; where "id = {id}" }
Touch    { kind: update; instance: post; set "seen = 1" }       // instance + no where: key finds row
Drop     { kind: delete; instance: post }                       // WHERE key
Trim     { kind: delete; instances: posts as p; where "owner = {p.owner}"; order: "id"; limit: 1 }
Wipe     { kind: delete; where all }                            // required for "every row"
AddBack  { kind: insert; instance: post; returning "id, created"; returns: one }  // not on SQLite 3.22
```

- **Fragment statement** (every select, and an update/delete with `set`/`where`/
  `where all`/`limit:`/`order:`): an ordinary template. `limit:` on update/delete becomes
  `rowid IN (SELECT rowid ... LIMIT ?)`.
- **Column statement** (insert, upsert, a bare update/delete): written at run time from
  the paired members. A `default` column or the rowid key is left out while its member
  holds its default. Update: key → WHERE, the rest → SET. Delete: the key.
- Warns when an insert leaves out a NOT NULL column with no default.

## Rust [8, 9]

```rust
use crate::qry;

let mut db = rdil_sql::Database::new();  db.open(path, rdil_sql::Options::default());
qry::library::migrate(&mut db);            // FK-safe, versioned; changes = migrations run
qry::library::check_schema(&mut db);       // described tables vs the real file

let r = qry::Posts::Find::new().set_id(7).run(&mut db);
if !r.success { log(&r.summary()); }       // "require: ...", "constraint: ...", ...
else if let Some(row) = &r.row { show(row); }

qry::Posts::Add::new().run(&mut db, &mut post); // post.id now holds the new rowid
let h = qry::Posts::All::new().run_async(cx, &db, |cx, r| { /* ... */ });
h.cancel();

let boxed = qry::Profiles::List::new().run(&mut db); // entity ... boxed
let list: Vec<Box<Profile>> = boxed.rows;
qry::Profiles::List::new().run_async(cx, &db, |_, r| { let rows = std::mem::take(&mut r.rows); /* ... */ });

let s = qry::Settings::All::new().run(&mut db);   // returns: map string -> string
show(&s.values["theme"]);

// connection: per_thread
qry::library::open(path, rdil_sql::Options::default());  qry::library::migrate_here();
qry::Posts::All::new().run_here();

// hand the app's connection to .dil Query elements
qry::library::use_db(&db);  /* ... */  qry::library::unuse();

// by id, untyped
rdil_sql::qry::run(&mut db, "find", &vec![("id".into(), "7".into())]);
rdil_sql::qry::run_async(cx, &db, "find", params, done);
```

**Outcome**: `success failure sqlite_code message changes last_rowid elapsed_us row_count summary()`.

**Failure**: `None MissingField Require UnknownField BadField NoQuery Instance NotOpen
Busy Constraint Sql BadColumn Migration Schema`.

Workers: one per database file, with its own connection. `done` runs on the frame thread.
`:memory:` → `NotOpen`. Use `release_connections(path)` before replacing a file.

## `.dil` `Query` element [10]

```dil fragment
Query {
    id: save
    query: "saveSetting"                  // the block's id
    name: "theme"                         // its properties
    onFinished: { status = "saved {changes} row(s)" }
    onFailed:   { status = "{failure}: {message}" }
}
Button { onClicked: { save.run() } }      // run(), cancel()
```

Polled: `busy success failure(QryFailure) code message changes lastRowid rowCount
elapsed`. In handlers: `result.value`, `result.found`, `result.exists`, and
`result.<member>` (a `returns: one` row of a struct rdilc wrote); no `result.values` for a
`list T` / `map K -> V` query (read `rowCount`). The query needs a
`per_thread` Database or a handed-in connection, and can't take an instance.

## Build and tools [11, 12]

```rust
// build.rs
rdilc::build::app(&["ui/main.dil"], &rdilc::build::Options {
    queries: vec!["app.qry".to_string()],
    sqlite_android: false,                 // true: checked against Android 9's SQLite 3.22
    ..Default::default()
});
// Cargo.toml: the `sql` feature (or `sqlite_system`), and rdil-sql
```

`rdilc x.qry -o out [--with y.qry] [--sqlite android]` · `rdilc --dump-qry x.qry` (the
resolved blocks, every checked form, bind types, column reads) · `rdilc --check x.qry` ·
`rdilc --format --write x.qry`.

**SQLite 3.22** (`sqlite_system`): upserts are rewritten. `RETURNING`, window functions,
`iif`, `UPDATE FROM`, JSON, `DROP COLUMN`, and `function` / `collation` lines are build
errors.
