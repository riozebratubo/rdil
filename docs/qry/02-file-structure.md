# 2. File structure

## Lexical rules

A `.qry` uses rdil's lexer, with one difference: **a string may run over several lines**,
because SQL is written that way.

- Comments: `// to the end of the line` and `/* ... */`.
- Strings: `"..."`. Escapes are `\n`, `\t`, `\r`, `\0`, `\\`, `\"`, and `\{` / `\}` for
  a literal brace inside SQL (chapter [5](05-sql-templates.md)). Any other `\c` stands for
  `c`.
- Numbers: whole numbers and decimals. A number in a `.qry` never has a unit (`10px` is
  an error).
- Names: identifiers (`[A-Za-z_][A-Za-z0-9_]*`). Where a name is not an identifier (a
  table or column with a space in it), it is written as a string.
- A `;` separates items on one line, as in `.dil`:
  `Migration { version: 1; sql: "..." }`. A line break works just as well.

## What a file holds

A `.qry` is a flat list of top-level items, in any order:

```qry fragment
native { ... }                  // Rust the generated module needs
enum Order { ASC, DESC }        // an enum properties can have
Database { ... }                // a schema: migrations, table descriptions
ByUser { ... }                  // a block: a query, or a fragment other blocks `use`
Posts { GetPost { ... } ... }   // a group: blocks inside a module
```

### `native { }`

```qry fragment
native {
use crate::app::Post;
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Asset { pub hash: String, pub bytes: Vec<u8> }
}
```

The body is Rust, copied into the generated module as it stands, ahead of the structs.
An `entity:`'s type and a `via` codec are named by path (`"app::Post"` is
`crate::app::Post`), so a native block is for small declarations the generated code
names, and `use` lines. A file may have several `native` blocks; they are joined in
order.

### `enum`

```qry
enum Order { ASC, DESC }
enum Level { Low = 1, Mid, High = 10 }
```

Values are numbered from 0, or from the last explicit `= n` (which may be negative).
rdilc writes an `enum qry::Order` that implements `rdil_sql::qry::SqlEnum`, with
`name_of()` and `from_name(text)`. Those two are what bind an enum to a TEXT column and
read one back.

An enum is used as a property type (`property Order order: Order.ASC`) and written as
`Order.ASC` in expressions. A hole `{{order}}` writes its value's name, and a bind
`{level}` binds its integer or its name, depending on the column (chapter
[5](05-sql-templates.md)).

An enum needs at least one value, and its names must be unique. An enum name may be
declared in only one `.qry` of the app: both files would otherwise define `qry::Order`.

## Blocks

A **block** is a name and a body in braces:

```qry fragment
GetPost {
    property int postId
    query: "SELECT id, text FROM posts WHERE id = {postId}"
    returns: one
}
```

The name is the Rust struct (`qry::GetPost`, or `qry::Group::GetPost` in a group), so it
must be an identifier. What a block can say:

| Line | Repeats? | Chapter |
|---|---|---|
| `id: name` | once | below |
| `database: id` | once | [3](03-database-and-schema.md) |
| `table: "name"` | once | [5](05-sql-templates.md), [7](07-generated-statements.md) |
| `query: "SQL"` | once | [5](05-sql-templates.md) |
| `kind: select\|insert\|update\|upsert\|delete` | once | [7](07-generated-statements.md) |
| `returns: ...` | once | [6](06-results-and-mapping.md) |
| `entity: native "Cxx::Type"` | once | [6](06-results-and-mapping.md) |
| `property <type> <name> [: default \| : null]` | yes | [4](04-properties-and-require.md) |
| `require <condition> "message"` | yes | [4](04-properties-and-require.md) |
| `map ...` | yes | [6](06-results-and-mapping.md) |
| `where "..." [when cond]`, `where all` | yes | [7](07-generated-statements.md) |
| `set "..."` | yes | [7](07-generated-statements.md) |
| `order: "..."`, `limit: n\|prop`, `offset: n\|prop` | once each | [7](07-generated-statements.md) |
| `instance: name`, `instances: name [as row]` | once | [7](07-generated-statements.md) |
| `returning "a, b"` | once | [7](07-generated-statements.md) |
| `conflict: "a, b"` | once | [7](07-generated-statements.md) |
| `into model "expr" [key "member"]` | once | [9](09-threads-and-models.md) |
| `unchecked` | once | [5](05-sql-templates.md) |
| `use Block` / `use Group.Block` | yes | below |

**Settings and keyword lines.** A setting that appears once is written `name: value`, and
saying it twice in one block is an error. A clause that can repeat is a keyword line with
no colon (`property`, `require`, `map`, `where`, `set`, `use`). Repeated keyword lines run
in the order they're written. This is how `.dil` keeps its rule against assigning the same
`name:` twice.

### Queries and fragments

A block with a `query:` or a `kind:` (its own or one it `use`s) is a **query**. It becomes
a struct with an id, a descriptor and a `run()`.

A block with neither is a **fragment**: settings, properties, `require` and `map` lines
that other blocks take with `use`. A fragment has no struct and no id.

```qry fragment
ByUser {                                  // a fragment
    property int userId
    require userId >= 1 "userId must be positive"
}

PostsOfUser {
    use ByUser                            // userId and its require
    kind: select
    table: "posts"
    where "user_id = {userId}"
}
```

## Groups

A top-level block that holds blocks is a **group**:

```qry fragment
PostsRepository {
    table:  "posts"                       // a default for every block inside
    entity: native "app::Post"            // ...and this
    database: library                     // ...and this

    GetPosts { kind: select }
    GetPost  { kind: select; property int postId; where "id = {postId}"; returns: one }
}
```

- A group is a Rust module: `qry::PostsRepository::GetPost`.
- A group carries **defaults only**: `table:`, `database:` and `entity:`. Anything else
  on a group is an error. Put what its queries share in a fragment and `use` it.
- Blocks nest **one level**. A group holds blocks, and a block holds no blocks.
- A group's `entity:` is a default. It does not make a block return rows. A block with no
  `returns:` returns rows into it only if its statement returns columns
  (chapter [6](06-results-and-mapping.md)).

## `use`

`use Name` takes another block's settings, properties, `require` lines, `map` lines and
generated-statement clauses. The name can be a top-level block or `Group.Block`. An
unqualified name found in two groups is ambiguous, and the error says so.

**Precedence, lowest first:**

1. the group's defaults (`table:`, `database:`, `entity:`);
2. each `use`, in the order written (a later one overrides an earlier one);
3. the block's own lines.

**A group's defaults stay its own.** A block of group G that is `use`d from outside G
(`use G.P`) brings its own lines, not G's `table:`, `database:` or `entity:`; a block of
the same group has those anyway. A group's `entity:` that reaches a block through a
sibling's `use` is still a default (a block that returns no rows ignores it).

A property the block declares replaces a used property of the same name. Two of the
block's own properties with one name is an error, and so are two used blocks that declare
one property with **different types** (declare it in the block to say which). A line
reached by two paths (Q uses Base and Mid, and Mid uses Base) is taken once. `require`, `map`, `where` and `set`
lines accumulate: used ones first, then the block's own. A cycle of `use` is an error, and
a chain may be at most 8 deep.

A block with no `query:` or `kind:` that no block uses is warned about: its lines are
checked only where it is used.

**An id is never inherited.** A block that gets its `query:` only through `use` is still
a query of its own, with its own id.

## Ids

Every query has an **id**, which is what a `.dil` `Query { query: "getPosts" }` and the
string-keyed registry (`rdil_sql::qry::run(&mut db, "getPosts", &params)`) find it by.
The Rust struct's name is the block's name.

- **Inferred** from the block name by lower-casing a whole leading acronym: `GetPosts` →
  `getPosts`, `URLCache` → `urlCache`, `ID` → `id`. `.req` uses the same rule.
- **Explicit** with `id: name`, which overrides the inferred one.
- **Unique across every `.qry` the app compiles.** `Posts { Get {} }` and
  `Users { Get {} }` both infer `get`. That is an error naming both, fixed by an explicit
  `id:` or a more specific block name (an app uses `SaveSetting`, `SaveConfig` rather
  than three `Save` blocks).

Renaming a block renames its inferred id. A `.dil` that used the old id then fails to
build, which is the safe outcome.

## One module

Enums, groups, top-level blocks and Database ids all become names in the module `qry`, so
they share one set of names. A block named like an enum is
an error inside the enum's own group, where it would hide the enum.

## Reserved words

`and`, `or` and `not` are operators in `.qry` expressions (beside `&&`, `||`, `!`).
`true`, `false`, `null` and `table` have fixed meanings. **None of these can be a
property's name.** They are reserved only in `.qry`: `AND` inside SQL text is untouched,
and `.dil` / `.req` are unaffected.

A row's name (`instance: x`) can't be one of the generated `run()`'s own locals: `db`,
`r`, `clk`, `a`, `run`, `st`, `e`, `q`, `cols`, `batch`, `back`, `i`, `Q`, `this`, or the
reserved words above.

## Several files

An app may compile several `.qry` files (`queries: vec!["a.qry".into(), "b.qry".into()]`). Each is compiled on its
own, with the others visible to it (rdilc's `--with`):

- every file sees every file's `Database` blocks, so `users.qry` can query a table that
  `library.qry`'s Database migrates;
- ids and enum names must not collide across files.
