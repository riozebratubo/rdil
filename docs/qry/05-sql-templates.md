# 5. SQL templates: binds and holes

A block with `query:` carries SQL written by hand. The SQL is a **template**: plain text,
`{x}` **binds**, and `{{ }}` **holes**. (A block with `kind:` has its SQL written by rdilc
from clauses that use the same pieces. See chapter [7](07-generated-statements.md).)

```qry fragment
SearchPosts {
    table: "posts"
    property int    userId: null
    property string pattern: ""
    property Order  order: Order.ASC
    query: "SELECT id, text, user_id FROM {{table}} WHERE 1
            {{ userId != null ? 'AND user_id = {userId}' : '' }}
            {{ pattern != ''  ? 'AND text LIKE {pattern}' : '' }}
            ORDER BY id {{order}}"
    returns: list
}
```

## `{x}` binds

`{name}` is a **parameter mark**. It becomes `?N` in the statement, and the property's
value is bound to it. **A bound value is never spliced into the SQL**, so it can't change
the statement, whatever it holds.

- Marks are numbered in the order they land in the assembled text.
- An unset optional (`: null`) binds **NULL**.
- `{name}` must name a property of the block (or one it `use`s). A typo gets a "did you
  mean".
- A literal brace in SQL is written `\{` and `\}`. A lone `{` or `}` is an error.

### Lists: `IN ({ids})`

```qry fragment
property list<int> ids
query: "SELECT * FROM posts WHERE id IN ({ids})"
```

A `list<...>` bind writes **one mark per element** (`IN (?1, ?2, ?3)`). An **empty list**
writes `IN ()`, which SQLite reads as false for every row (and `NOT IN ()` as true for
every row), so no special case is needed. An unset optional list binds a single NULL.

### Enums: integer or name

An enum bind is written as **its integer for an INTEGER (or NUMERIC) column and its name
for a TEXT column**, and read back the same way. Getting it wrong would be silent: an
integer compared with a TEXT column matches no row and raises no error. So rdilc works out
the column from the statement:

- `column = {x}` (and `!=`, `<>`, `<`, `>`, `<=`, `>=`), `column IN ({x})`, `BETWEEN`;
- `SET column = {x}`;
- `INSERT INTO t (a, b) VALUES ({x}, {y})`, by position;

through table aliases and qualifiers, in every form of the query. Where it can't tell
(inside a function call, a `CASE`, a sub-select's expression, against an untyped column),
or where the forms disagree, it is a build error asking you to say:

```qry fragment
query: "SELECT id FROM tasks WHERE coalesce(state, 0) = {state:int}"
```

`{x:int}` and `{x:text}` are accepted anywhere as an explicit override:

- `:int` on an `int`, `bool` or enum property;
- `:text` on a `string`, enum, `int` or `real` property (a number bound as its text).

### Instance members: `{row.member}`

In a query that takes an object (`instance: note`, chapter [7](07-generated-statements.md)),
`{note.owner}` binds that member. It is bound by its Rust type (`ToBind`): a bool, an
integer or an enum as an int, a floating-point value as a real, a `String` as text, a
`Vec<u8>` as a blob, and an `Option` as its value or NULL.
`{note.kind:text}` binds an enum by its name, or a number as text.

## `{{ }}` holes

`{{ expr }}` **writes text into the statement**. The expression (chapter
[4](04-properties-and-require.md)) can be:

- `table`: the block's `table:` (`{{table}}`);
- an **enum property**: its value's name (`ORDER BY id {{order}}` writes `ASC` or `DESC`);
- an **SQL fragment**, written as a string: `'AND user_id = {userId}'`;
- a **choice** between those: `{{ c ? 'A' : 'B' }}`;
- a **join** of strings with `+`: `{{ 'FROM ' + table }}`;
- an integer or real literal;
- a string or int property, or **arithmetic** (`{{ n + 1 }}`, `{{ -n }}`,
  `{{ ids.length }}`, `{{ n / 2 }}`): the hole writes the **number it comes to**, worked
  out at run time as `require` works it out (an int `/` and `%` truncate). These are
  allowed, but the text is not known at build time, so the query becomes unchecked
  (below). `+` joins only strings; between numbers it adds.

**An optional property (`: null`) on its own in a hole is an error**: unset, it would
write its type's zero (an enum's value numbered 0, `""`, `0`). Say what an unset one
writes with a `? :` that asks first: `{{ dir != null ? dir : Order.ASC }}`,
`{{ w != null ? 'WHERE ' + w : '' }}`. `dir ? ... : ...` asks the same thing.

**A fragment can carry binds.** The `{x}` marks inside a hole's string are binds,
assembled only when that branch is taken and numbered in the order they land. A fragment
can't hold a `{{ }}` of its own. The hole it sits in is the place to branch.

> **This is where `.qry` differs from `.dil`.** In a `.dil` string, `{x}` writes the
> value as text (interpolation), and a string inside a hole is plain text. In a `.qry`,
> `{x}` *binds*, and a string inside `{{ }}` is SQL. That's why SQL is only ever written in
> a `.qry`, never as a `.dil` string.

A hole must write text. A `bool` alone in a hole is an error (write the `? :` that says
which text), and so are `null` and a list.

### Quotes inside a fragment

rdil writes a fragment with single quotes, and so does SQL for its string literals. Two
ways out:

```qry fragment
{{ done ? \"AND state = 'done'\" : '' }}       // the fragment in \"...\"
{{ done ? 'AND state = \'done\'' : '' }}       // an SQL quote inside '...' is \'
```

Usually the value belongs in a bind anyway: `'AND state = {state}'`. SQL's own doubled
quote (`'it''s'`) reads as two fragments side by side in a hole, and is refused with that
said.

### Backslashes

In a `.qry` string the escapes are `\n`, `\t`, `\r`, `\0`, `\\`, `\"`, `\'`, `\{` and `\}`.
**Any other backslash is the SQL's own and stays**: `LIKE '%\_%'` and `'C:\Users'` reach
SQLite as written. A backslash right before a quote is still that quote's escape, so
`ESCAPE '\'` has to be written `ESCAPE '\\'`.

A query, `where`, `set` or `order:` is written in `"..."` or `'...'`; a `` `...` `` string
reads its `{x}` as literal braces, so it is refused there.

### How deep an expression goes

`? :` nests 64 deep at most, and an expression 128 operators deep: every level is a level
of the code rdilc writes. The limits are DIL's (no C++ compiler takes its code past 256
brackets), kept so a `.qry` builds the same for both.

## Checked and unchecked queries

A hole is **checkable** when every text it can produce is known at build time: string
literals (every branch of a ternary), an enum's names, `table`, integer literals, and `+`
or `? :` of those. rdilc then **prepares every combination** of the checkable holes
against the schema. The example above has 2 × 2 × 2 = 8 forms, and all 8 are checked.

- **The cap is 64 forms**, whatever the number of holes. Over it is a build error naming
  the holes that made it grow.
- **Impossible combinations.** Two holes whose conditions exclude each other at run time
  may still be combined at build time. If that pairing is not valid SQL, it is a false
  error, silenced with `unchecked`.
- **Every form must return the same columns** if the query fills rows (chapter
  [6](06-results-and-mapping.md)). Otherwise it is an error naming the difference.

A hole that can write **text nobody knows at build time** makes the query **unchecked**.
That means a string or int property in a hole (`{{ sortColumn }}`, `LIMIT {{count}}`).
It compiles **with a warning**, and writing `unchecked` in the block says that is meant
and silences it. `LIMIT {count}` binds and stays checked.

```qry fragment
SortedPosts {
    property string sortColumn: "id"
    query: "SELECT id, text FROM posts ORDER BY {{sortColumn}}"
    unchecked                         // free text, on purpose
    returns: list
    map id -> id
    map text -> text
}
```

**A free hole is the one way to put SQL text from the app into a statement.** It is
allowed on purpose. Never feed it text a user typed.

What changes for an unchecked query:

- `unchecked` **skips the build-time prepare** altogether. Errors in the SQL show up at
  run time as `Failure::Sql`.
- Its rows are **mapped by column name at run time**, once per prepared statement,
  through a table of every column the Database knows plus the left side of every `map`
  line in the block. An alias such as `count(*) AS n` is mapped by writing `map n -> count`.
- A generated struct needs a checked query (its members come from the columns), so an
  unchecked query that returns rows needs an `entity:`.

## Running a template

The generated `run()` evaluates the holes, then appends text and binds in one pass. It
looks the resulting text up in a **statement cache** on the connection:

- a checked query's forms are **pinned**: it has at most a few dozen and keeps them all;
- an unchecked query's statements go through a **least-recently-used list of 32**.

Every path out resets the statement, so a cached statement holds no lock and no binding.
A statement already mid-run (a codec that runs the same query) gets a private copy.

Before each statement, `last_insert_rowid` is zeroed, so `last_rowid` is 0 for a
statement that inserted nothing. `changes` counts only when the statement actually
changed something.
