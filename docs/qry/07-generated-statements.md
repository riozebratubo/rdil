# 7. Generated statements

A block with `kind:` and **no `query:`** has its SQL written by rdilc from the table's
columns, its clauses, and the members of the app's object or the block's own properties.
Saying both `kind:` and `query:` is an error. A generated statement needs a `table:`, on
the block or its group.

```qry fragment
Posts {
    table:  "posts"
    entity: native "app::Post"

    AllPosts    { kind: select }                                 // SELECT every column FROM posts
    PostsOfUser { kind: select; property int userId; where "user_id = {userId}"; order: "id" }
    InsertPost  { kind: insert; instance: post }                 // run(db, post); new id written back
    SavePosts   { kind: upsert; instances: posts }               // a batch, all or nothing
    RenamePost  { kind: update; property int id; property string text
                  set "text = {text}"; where "id = {id}" }
    DeletePost  { kind: delete; instance: post }                 // finds the row by its key
}
```

`kind:` is one of `select`, `insert`, `update`, `upsert`, `delete`.

## The clauses

| Clause | Form | Allowed on |
|---|---|---|
| `where "cond"` | an SQL condition with binds; lines are AND-joined, each in parentheses | select, update, delete |
| `where "cond" when expr` | the line applies only when `expr` is true | select, update, delete |
| `where all` | no condition, on purpose | update, delete |
| `set "col = expr"` | an assignment with binds; one line per assignment | update |
| `order: "id DESC"` | what follows `ORDER BY` (may hold a `{{ }}` and binds) | select; update and delete with `limit:` |
| `limit: 20` / `limit: count` | a whole number, or an `int` property | select, update, delete |
| `offset: 40` / `offset: skip` | a whole number, or an `int` property | select |
| `instance: post` | one object of the `entity:` type | all five |
| `instances: posts [as post]` | a `Vec` of them: a batch | insert, upsert, update, delete |
| `returning "id, created"` | the columns a write hands back | insert, upsert, update, delete |
| `conflict: "a, b"` | the upsert's conflict target | upsert |

A clause on a block that has no `kind:` is an error saying it belongs to a generated
statement. A clause a kind doesn't take is an error saying why (an insert has no `where`;
`offset:` is a select's; `order:` on an update or delete needs a `limit:`).

`where`, `set` and `when` fragments are SQL text with `{x}` binds, as in chapter
[5](05-sql-templates.md). A fragment can't hold a `{{ }}`. `when` takes the expression
language of chapter [4](04-properties-and-require.md):

```qry fragment
SearchPosts {
    kind: select
    property int    userId: null
    property string pattern: ""
    property int    count: 50
    where "user_id = {userId}"      when userId               // only when set
    where "text LIKE {pattern}"     when pattern != ""
    order: "id DESC"
    limit: count
}
```

## Two kinds of generated statement

What rdilc writes depends on the lines the block has, not on `kind:` alone.

### Fragment statements

**Every select**, and **an update or delete that says `set`, `where`, `where all`,
`limit:` or `order:`**. rdilc writes the SQL around the lines into an ordinary template,
and it runs exactly as a hand-written one does: holes, variants, binds, the statement
cache.

- The `where` lines that always apply come first (`WHERE (a) AND (b)`). Each `when` line
  sits behind its own `{{ }}`. With only conditional lines, the clause is `WHERE 1`.
- A select names every column (no `*`), `readonly` columns included.
- `returns: one` and `exists` add `LIMIT 1` when there is no `limit:`.
- An optional (`: null`) `limit:` or `offset:` property that is unset leaves its clause
  out. An `offset:` with no limit writes `LIMIT -1`.
- **`limit:` on an update or delete** uses the form the stock SQLite amalgamation runs
  (its grammar has no `DELETE ... LIMIT`):

  ```sql
  DELETE FROM posts WHERE rowid IN (SELECT rowid FROM posts WHERE user_id = ? ORDER BY id LIMIT ?)
  ```

  A `WITHOUT ROWID` table uses its key column instead of `rowid`. A composite key is an
  error.
- An update written with `where` or `limit:` needs its `set` lines. An update or delete
  with no `where` and no instance changes every row, so it must say `where all`.

### Column statements

**Insert, upsert, and an update or delete with none of those lines.** These are written
**at run time** from the columns the `map` rules pair with the members of an instance, or
with the block's own properties. Which columns are written depends on the values. The
text comes from one module, `rdil_sqlite::sql_gen`, that both rdilc and the runtime use,
so the form rdilc prepared at build time is the text the phone runs. Identifiers
are always quoted.

How columns pair with members:

- by `map natural` (the default when the block has no `map` line), or `natural camel`,
  plus the explicit `map col -> member` lines, as for reads (chapter
  [6](06-results-and-mapping.md));
- **for an instance**, a pairing by name asks the type for the member through
  `rdil_sql::qry::map::Entity` (`get(name, ..)`; `rdil_sql::entity!` answers from the
  field of that name). A column whose member the type does not have is left out of the
  statement, just as a read ignores a column with no member. An explicit `map` line, and
  the key of an update or delete, read the public field: a missing one is a compile
  error. The same reads serve `{row.member}` binds and `require row.member` (DIL looks
  for getters `x()`, `isX()`, `getX()` before the field; rdil takes the field: DECISIONS
  D74);
- **for properties**, a column with no property of that name is not written;
- a column named by two explicit lines with different members is an error, and a
  `readonly` column can't be written at all.

What each kind writes:

| Kind | Statement |
|---|---|
| insert | `INSERT INTO t (cols) VALUES (...)`. With no column at all, `DEFAULT VALUES` |
| upsert | `INSERT ... ON CONFLICT (target) DO UPDATE SET c = excluded.c` for every written column except the target's and the table's key (a row found by another unique index keeps its key). Nothing left to set gives `DO NOTHING` |
| update | the key columns form the `WHERE` (each needs a member or property), and every other paired column is `SET` |
| delete | only the key, as the `WHERE` |

A table with no key says so, and asks for `where` lines.

**Columns the database fills are left out.** A `default` column, or the table's single
INTEGER PRIMARY KEY (the rowid alias; a described single-column `int key` counts), is left
out of an insert or upsert **while its member holds its default**: 0, `""`, `false`,
`None`, or an empty `Vec`. When the key was left out, **the new rowid is written back into
the instance**, but only when the insert really inserted a row. An upsert that took the
update branch leaves the member alone, and so does each row of an `instances:` batch whose
upsert took it (every row gets its own new key, never another row's). A write with
`returning` writes the key back too.

A property that isn't `: null` is passed as its plain value, so `property string kind: ""`
"holds its default" the same way an empty `String` member does.

**Other columns write what the member holds.** A `None` is NULL. An empty `String` or
`Vec<u8>` is an empty string or blob, not NULL (use an `Option` for NULL). An enum is
written as its integer to an INTEGER column, and as its name (`SqlEnum::name_of`) to a
TEXT column. `on null` and `via` work in the write direction (chapter
[6](06-results-and-mapping.md)).

**The NOT NULL warning.** rdilc warns when a generated insert leaves out a `NOT NULL`
column that has no default because no member was mapped to it. SQLite would refuse every
row at run time.

**What the build checks** of a column statement: the fullest form, the barest (every
column that may be left out, left out), and each such column left out on its own. That is
linear in the number of columns, so there is no cap and no `unchecked` is needed for a
table with many defaults.

## Instances

```qry fragment
InsertPost { kind: insert; instance: post }
```

`instance: name` makes the generated `run()` take an object of the block's `entity:`
type (an `entity:` is required):

- insert or upsert: `run(&mut db, &mut post)`, so the new key can go back into it;
- update or delete: `run(&mut db, &post)`;
- select: `run(&mut db, &probe)`, rows like the one given.

The name is how `require` lines and binds refer to the row: `require post.userId >= 1`,
`where "owner = {post.owner}"`. It can't also be a property's name.

### Beside clauses

An instance can sit beside `where`, `set`, `order:` and `limit:`. Their SQL reads the
object's members as `{row.member}` binds. **An update or delete with an instance and no
`where` finds its row by the key.**

```qry fragment
StarOwners { kind: update; instance: note; set "stars = stars + 1"; where "owner = {note.owner}" }
PinIt      { kind: update; instance: note; set "pinned = {note.pinned}" }       // the key finds the row
SameOwner  { kind: select; instance: probe; where "owner = {probe.owner}"; where "id <> {probe.id}"; order: "id" }
```

### Batches: `instances:`

```qry fragment
SavePosts  { kind: upsert; instances: posts }
DropOldest { kind: delete; instances: notes as note; where "owner = {note.owner}"; order: "id"; limit: 1 }
```

`instances:` makes `run()` take a `Vec<Entity>` (`&mut` for an insert or upsert, so new
keys go back into the rows; `&` otherwise). The statement runs once per row,
**in one transaction** (a savepoint when the caller is already in one), all or nothing:

- every `require` is checked for every row before anything is written. A failure says
  `(row N)`, and a failing statement says `row N: ...`;
- `changes` is summed, and `last_rowid` is the last row's;
- `as row` names one row for `require` lines and binds, separately from the parameter.
  Without it, the word after `instances:` names the row;
- a `{{ }}` can't read an instance member, because a batch is one statement.

With a `boxed` entity (chapter [6](06-results-and-mapping.md)), `instances:` takes
`Vec<Box<Entity>>`, `&mut` or `&` as above. (A box is never null, so DIL's
`Failure::Instance` "row 2 is null" cannot happen.) `instance:` keeps taking `&mut Entity`
/ `&Entity`, and `returning` on a boxed entity gives boxed rows.

The string-keyed registry can't pass an object, so a query that takes an instance answers
it with `Failure::Instance` (chapter [8](08-cpp-api.md)).

## `returning`

```qry fragment
AddReturning  { kind: insert; instance: note; returning "id, created"; returns: one }
BumpReturning { kind: update; property int owner; set "stars = stars + 10"
                where "owner = {owner}"; returning "id, stars" }
```

`returning "cols"` gives an insert, upsert, update or delete the rows it wrote, read like
a select's rows: `returns: list` (the default) or `one`, into the `entity:` or a struct
rdilc writes. It works one row at a time, so it can't be combined with `instances:`.
`RETURNING` needs SQLite 3.35: in an app built `SQLITE system` it is a build error
(chapter [11](11-sqlite-and-android.md)).

## Upsert targets: `conflict:`

```qry fragment
SaveAsset { kind: upsert; instance: asset; conflict: "hash" }
```

The target defaults to the table's key. `conflict: "a, b"` names other columns. rdilc
checks at build time that a primary key or unique index covers exactly those columns
(SQLite itself refuses any other), and the message says how to name one.
