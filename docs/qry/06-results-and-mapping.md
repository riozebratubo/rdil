# 6. Results and mapping

## `returns:`: the shape of the answer

| `returns:` | Payload on the result | Notes |
|---|---|---|
| `list` | `rows: Vec<Row>` | every row |
| `one` | `row: Option<Row>` | the first row, or `None` |
| `exists` | `exists: bool` | whether the statement returned a row (its values are not read) |
| `scalar int` | `scalar: Option<i64>` | the first column of the first row. `None` for no row or a NULL, which is not a failure |
| `scalar real` | `scalar: Option<f64>` | |
| `scalar string` | `scalar: Option<String>` | |
| `scalar bool` | `scalar: Option<bool>` | |
| `changes` | (the plain `Outcome`) | says outright that only `changes` matters |
| `none` | (the plain `Outcome`) | the statement runs, and the facts are the outcome |
| `list T` | `values: Vec<T>` | the first column of each row. `T` is `int`, `real`, `string`, `bool` or `bytes`; a NULL reads as `T`'s zero |
| `list T?` | `values: Vec<Option<T>>` | a NULL is `None` |
| `map K -> V` | `values: BTreeMap<K, V>` | the first column is the key, the second the value. A key that comes back twice keeps the last row's value; a NULL key reads as `K`'s zero |
| `map K -> V?` | `values: BTreeMap<K, Option<V>>` | |

`list` alone is still rows. `list T` and `map K -> V` are values for Rust only: see
[Values, not rows](#values-not-rows-list-t-and-map-k---v) below.

**`Row` above is the row type itself, not a wrapper**, whichever type the rows are:

- with `entity: native "app::Note"`, it is the app's `crate::app::Note`, so `rows` is
  literally `Vec<crate::app::Note>` and `row` is `Option<crate::app::Note>`;
- with no `entity:`, it is the struct rdilc writes from the columns, named after the
  query and beside it in its group's module (`qry::Notes::NewestRow`).

`into model`'s key and `land()` are written against it too. Rows come in a `Vec`, as
`.req`'s do, which is also what the shared `merge_model` / `fill_model` take.

Every result also carries the `Outcome` fields (it derefs to one; chapter [8](08-cpp-api.md)): `success`,
`failure`, `message`, `changes`, `last_rowid`, `elapsed_us`, `row_count`.

**When `returns:` is left out:**

- a hand-written `query:` with an `entity:` of its own (or one from a `use`d block)
  returns a **`list`**;
- a hand-written `query:` whose only `entity:` is its group's default returns a `list` if
  its checked statement returns columns, and nothing otherwise. So a group of `Post`
  queries can hold an `UPDATE` without saying `returns: none`;
- a hand-written `query:` with no entity returns **nothing** (the plain outcome). A
  `SELECT` that should give rows says `returns: list` or `one`;
- a generated `kind: select` returns a **`list`**;
- a generated write returns the plain outcome. It may only say `changes` or `none`,
  unless it has `returning` (chapter [7](07-generated-statements.md)).

`changes` and `none` behave the same today. Both exist so that a group's default entity
can be said not to apply.

A generated select with `returns: one` or `exists` and no `limit:` gets `LIMIT 1`. A
hand-written query writes its own.

## What a row goes into

### The app's own type: `entity: native`

```qry fragment
GetPosts {
    entity: native "app::Post"
    query: "SELECT id, text, user_id FROM posts"
}
```

`"app::Post"` is a path under the app's crate: `crate::app::Post` (another root with
`qry_native_root` in `rdilc::build::Options`). How a column reaches a member depends on
how the pairing was made:

1. **An explicit `map col -> member` line** writes the public field `member`, by name.
   A field the type lacks is a compile error, next to a comment in the generated Rust
   saying which `.qry` line it was.
2. **A pairing by name** (`map natural`, and no `map` lines at all) goes through the
   trait `rdil_sql::qry::map::Entity`: the generated reader hands it each column by name,
   and the type puts it in the member of that name. `rdil_sql::entity!` implements it on
   a struct, comparing names without regard to case:

```rust file=app.rs
rdil_sql::entity! {
    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Post { pub id: i64, pub text: String, pub user_id: i64 }
}
```

- `entity!` skips a field whose type is not one a column reads into, as it would a
  column the type has no field for: under `map natural` that column is left out
  quietly.
- A type that wants behaviour when a column arrives (a setter that resets other
  members, as an app's `Profile::setProfile()` resets the time) implements `Entity`
  itself: `put(name, cell)` and `get(name, text_enum)`, each answering whether it knew
  the name. Explicit `map` lines still write fields.
- DIL looks for `set_x()`, then `setX()`, then the field. Rust cannot ask a type which
  of those it has, so rdil takes fields and the trait (DECISIONS D74).

The `entity:` can be on the block, on a block it `use`s, or on its group as a default.

### `boxed`: rows on the heap

```qry fragment
ListProfiles {
    entity: native "Profile" boxed
    query: "SELECT ... FROM profile"
}
```

`boxed` after the type makes each row a `Box<T>`: `rows` is `Vec<Box<T>>` and `row` is
`Option<Box<T>>`. Each row is made with `Box::default()` and filled in place, never
copied. It is for an interface that hands out owned boxes, or a type that is large to
move:

```rust
let r = qry::Profiles::ListProfiles::new().run(&mut db);
let list: ProfileList = r.rows; // Vec<Box<Profile>>
```

`boxed` also changes `instances:` (chapter [7](07-generated-statements.md)) and
`run_async()` (chapter [8](08-cpp-api.md)). It can't go with `into model`, which copies
rows into a model, and a query with no `entity:` fills a struct rdilc writes, which is
always a plain value.

### A struct rdilc writes

With no `entity:`, rdilc writes a struct named `<Query>Row` beside the query, from the
columns the checked statement returns:

```qry fragment
Newest {
    query: "SELECT id, title, stars FROM note ORDER BY id DESC LIMIT 1"
    returns: one              // r.row: Option<NewestRow { id, title, stars }>
}
```

- Member types come from the columns: `i64`, `f64`, `String`, `bool`, `Vec<u8>` for
  `int`, `real`, `string`, `bool`, `bytes`. The struct derives `Default`, `Clone`,
  `Debug` and `PartialEq`.
- A column that may be NULL becomes **`Option<T>`**. That is a column the table
  says is `null` (a described table), or one that lacks `NOT NULL` and is not a primary
  key (a migrated table). In a query with a `LEFT`, `RIGHT` or `FULL JOIN`, **every column
  is optional**. An `on null` line makes a member plain again.
- **An expression has no type or name of its own.** Name it with an alias that carries
  the type: `count(*) AS "n:int"`, `max(price) AS "top:real?"` (`?` for one that may be
  NULL). The types are `int`, `real`, `string`, `bool` and `bytes`. The suffix is taken
  off the member's name (`n`, `top`). Without it, the build error shows the alias to write.
- A column whose name is a Rust keyword (`type`, `match`, ...) needs an alias too.
- **A compound SELECT** (`UNION`, `EXCEPT`, `INTERSECT` outside parentheses) that returns
  rows says every column's type with an alias: SQLite reports each column from the first
  SELECT only, so a type or a NULL another arm brings is invisible
  (`SELECT n AS "v:string?" FROM a UNION SELECT name FROM b`). `list T` and `map K -> V`
  name their types already.
- A column read through a **view with an outer join** in it is optional, whatever its
  base column says.
- An `on null` value has to be one the member's type takes (a whole number for a `real`
  is fine; a string for an `int` is an error).
- Member names are the *targets* of the `map` rules, so `map user_id -> owner` names the
  member `owner`, and `map natural camel` gives `userId`.
- A generated struct needs a **checked** query (the columns come from preparing it), and
  `via` is refused on one, since rdilc would be guessing the member's type.

## `map` lines

```qry fragment
map natural                                  // a column into the member of its own name
map natural camel                            // ... of its camelCase name: user_id -> userId
map title -> heading                         // this column into that member
map user_id -> owner on null -1              // a NULL reads as -1
map note -> note on null "none"
map tags -> tags via "app::TagsCodec"        // converted by a type
map "the title" -> heading                   // a column whose name is not an identifier
map {                                        // several at once
    a -> x
    b -> y; c -> z
}
```

- **No `map` line at all means `map natural`.** With `map` lines and none of them
  `natural`, only those lines apply.
- `map natural` pairs a column with the member of exactly its name. A column with no such
  member is ignored, and a member with no column is left as it was.
- `map natural camel` matches the camelCase name **instead of** the exact one (`user_id`
  → `userId`, `text` → `text`). Rust fields are snake_case, so it matters for a type
  that implements `Entity` by hand with camelCase names.
- An explicit line overrides what `natural` did for the same column: the column is taken
  out of the natural pairing. When two rules target one member, the later line wins. One
  column may feed two members.
- **The set order** is a guarantee: first everything `map natural` (or `natural camel`)
  pairs, in column order, then the explicit lines **in the order they are written**,
  wherever the `natural` line stands. Both readers keep it (below). It matters when a
  member's arrival changes another (an `Entity` written by hand: an app's
  `Profile::setProfile()` resets the time), so the time is an explicit line, set after
  the profile text:

  ```qry fragment
  map natural camel
  map time_stop -> timeStop      // set after every natural pairing, profile included
  map energy -> energy           // an explicit line naming its own column: same, later
  ```
- An explicit line is checked against the columns the statement returns, with a "did you
  mean". A member it names that the type doesn't have is a compile error, next to a
  comment in the generated Rust saying which `.qry` line it was.
- `map` on a block that returns no rows is an error.
- **The arrow pairs a column with a name, whichever way the data flows.** The same lines
  serve a generated write (chapter [7](07-generated-statements.md)), where members are
  read and columns written.

### `on null <value>`

`on null` says what a NULL column becomes: a number, a string, `true` / `false`, or
`Enum.Value`. **It works in both directions**: on a write, a member equal to that value is
written as NULL (`map user_id -> owner on null 0` writes owner 0 as NULL).

### `via "Codec"`: conversions

`via` names a type with associated functions that convert between what the column holds
and what the member holds:

```rust
pub struct TagsCodec;
impl TagsCodec {
    pub fn from_db(s: String) -> Vec<String> {      // column -> member
        if s.is_empty() { Vec::new() } else { s.split(',').map(str::to_string).collect() }
    }
    pub fn to_db(tags: &[String]) -> String {       // member -> column (writes)
        tags.join(",")
    }
}
```

- The column is read as `from_db`'s parameter type, then converted.
- On a NULL, `from_db` gets the default value of its parameter type (`""`, `0`), or
  `None` if the parameter is an `Option`. With `on null`, that value is supplied before
  the codec runs.
- `to_db` is only needed when the line serves a write.

## How a value is read

A column goes into a member **by the member's own type** and the value's storage class,
not by the column's declared type:

| Member type | Read as |
|---|---|
| `bool` | integer `!= 0` |
| an integer type | `int64`, cast |
| a floating-point type | `real` |
| an enum | its integer. A TEXT value is looked up by name through `SqlEnum::from_name` (rdilc writes it for a `.qry` enum; an app's enum declares itself with `rdil_sql::sql_enum!`). An unknown name reads as the enum's default, without a failure |
| `String` | text |
| `Vec<u8>` | a blob |
| `Option<T>` | `None` for NULL, else as `T` |

These are the types with `FromCell` (reading) and `ToBind` (writing); any other type is a
compile error. Convert it with `via`.

## By position, or by name

rdilc writes one of two readers:

- **By position**, a straight-line assignment per column with no lookup at run time. This
  is used when the statement was checked, has no `*` in its select list, and every form
  returns the same columns. Before reading, it checks the column count. A described table
  that drifted fails with `Failure::BadColumn` rather than reading the wrong columns.
- **By name**, used when the query is unchecked or has a `*` (`SELECT *`, `p.*`,
  `RETURNING *`, even one inside a sub-select, and a generated write's `returning "*"`). The statement's column names are matched
  against a table of rules once per cached statement. So a real table with more columns
  than were described, in any order, still reads correctly.

Both set the members in the set order above, whatever order the columns come in.
`rdilc --dump-qry` prints each rule with its place in that order (`set 3`).

### What `map natural` can see

For a checked query, `map natural` knows the result columns and every column of the
tables its SQL reads. For an unchecked one, it knows every column of the whole Database
plus the left side of every `map` line in the block. A natural rule for a column that the
query may not return is a *guess*: a member the reader can't fill, or doesn't exist, is
left out quietly. A rule that met a real column at build time is not a guess, and a member
that can't be read is then an error.

## Values, not rows: `list T` and `map K -> V`

A query whose answer is a list of single values, or a lookup table, needs no row type at
all:

```qry fragment
Settings {
    query: "SELECT name, value FROM setting"
    returns: map string -> string        // r.values["theme"]
}
Ids {
    query: "SELECT id FROM note WHERE stars > {min}"
    property int min: 0
    returns: list int                    // r.values: Vec<i64>
}
```

- `list T` reads the **first column** of each row into `values: Vec<T>`;
  `map K -> V` reads the **first two** into `values: BTreeMap<K, V>`. Further columns are
  ignored (an `ORDER BY` column, say). `T`, `K` and `V` are `int`, `real`, `string`,
  `bool` and `bytes`, as Rust `i64`, `f64`, `String`, `bool` and `Vec<u8>`.
- A NULL reads as the type's zero. `T?` and `V?` make it `Option` instead, `None` for a
  NULL. A key cannot be optional: a NULL key reads as `K`'s zero.
- A key that comes back twice keeps **the last row's value**. `row_count` counts the rows
  the statement returned, not the keys.
- A checked query must return enough columns: `list T` at least one, `map K -> V` at
  least two, or the build says how many it has. An unchecked one is counted when it runs,
  and too few is `Failure::BadColumn`.
- They take no `entity:` of their own and no `map` lines (a group's default `entity:` is
  ignored, as for a scalar), and no `into model`.
- **Rust only.** A `Query` element runs them and reports `rowCount`, but has no
  `result.values` (chapter [10](10-query-element.md)); the registry gives the facts only
  (chapter [8](08-cpp-api.md)).
- A generated `kind: select` returns rows; these shapes are for a `query:`.
