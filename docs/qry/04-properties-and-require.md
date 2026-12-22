# 4. Properties, expressions and `require`

## Properties

A query's parameters are its **properties**. Each has a type, and a default makes it
optional.

```qry fragment
property int          userId              // required: run() fails MissingField until it is set
property int          count: 100          // a default
property string       search: ""
property Order        order: Order.ASC    // an enum of this file
property int          tag: null           // optional: unset until set; binds NULL when unset
property list<int>    ids                 // for IN ({ids})
property list<string> names: ["a", "b"]
property bool         pinned: false
property real         minPrice: 0.5
```

| Type | Rust setter takes | Notes |
|---|---|---|
| `int` | `i64` | |
| `real` | `f64` | |
| `bool` | `bool` | binds 1 / 0 |
| `string` | `impl Into<String>` | |
| `list<int>`, `list<real>`, `list<string>` | `Vec<...>` | one mark per element in `IN ({x})` |
| an enum of the file | `qry::Enum` | binds its integer or its name, by the column |

`bytes` is a column type but **not** a property type. A blob reaches a statement through
an instance's `Vec<u8>` member (chapter [7](07-generated-statements.md)).

**Required, defaulted, optional:**

- **No default**: required. A run that never set it fails with `Failure::MissingField`
  before the connection is touched.
- **`: value`**: it has that value until set. Defaults are literals: a number (with a
  sign), a string, `true` / `false`, `Enum.Value`, or a list `[1, 2]`.
- **`: null`**: optional. It is *unset* until set. An unset optional **binds NULL**,
  writes nothing in a hole that tests it, and reads as its type's zero in arithmetic. Ask
  `x != null` first.

Each property becomes a chainable setter, `set_<name>(v)` (the property's own spelling:
`set_userId`), on the generated struct:

```rust
qry::Posts::SearchPosts::new().set_userId(7).set_order(qry::Order::DESC).run(&mut db);
```

A property can't be named `and`, `or`, `not`, `true`, `false`, `null` or `table`.

## Expressions

`require` conditions, `when` conditions and `{{ }}` holes are written in a small
expression language of `.qry`'s own. It looks like rdil's, but it isn't the `.dil`
expression language.

| Form | Meaning |
|---|---|
| `12`, `-3`, `0.5` | numbers (no units) |
| `"text"`, `'text'` | strings. In a hole, a string is an SQL fragment (chapter [5](05-sql-templates.md)) |
| `true`, `false`, `null` | |
| `name` | a property; `table` is the block's `table:` |
| `Enum.Value` | an enum value |
| `name.length` | the length of a string or list property |
| `row.member` | a member of the instance (`instance: row`) |
| `!a`, `not a`, `-a` | unary |
| `a * b`, `a / b`, `a % b` | `%` takes two ints; division by zero answers 0 |
| `a + b`, `a - b` | `+` also joins two strings |
| `==`, `!=`, `<`, `<=`, `>`, `>=` | compare two numbers or two strings. `==` / `!=` also compare enums, bools and `null`. No chains |
| `a && b`, `a and b` | |
| `a \|\| b`, `a or b` | |
| `c ? a : b` | both sides of the same kind |
| `( ... )` | grouping |

Precedence, loosest first: `? :`, then `||` / `or`, then `&&` / `and`, then the
comparisons, then `+ -`, then `* / %`, then the unary operators. `not` binds as tightly as
`!`, so `not a == b` reads as `(not a) == b`. That is a type error, and the message says so.
Write `not (a == b)` or `a != b`.

**Conditions.** A condition is a `bool`. An **optional property alone means "is set"**
(`when userId`), except an optional `bool`, which is its own value. Anything else must be
compared: `count > 0`, `search != ""`.

**`null`** can only be compared with `==` / `!=`, and only with a property or a member
(`tag != null`). `null == null` is an error.

**The instance.** In a query that takes an object (`instance: post`), `post.userId`
reads that member as a field (`post.userId`; a type that implements `Entity` answers by
name). rdilc has no type for it, so it is accepted wherever a value fits and the Rust
compiler has the last word. A `{{ }}` hole may not read an instance member: each row would write
different text.

## `require`

```qry fragment
require userId >= 1          "userId must be positive"
require userId <= 1000000    "userId out of range"
require title != "" and title.length <= 200 "a title is 1 to 200 characters"
require post.userId >= 1     "a post needs a user"           // a member of the instance
```

- `require <condition> "<message>"`: the condition must be true to pass.
- Lines are checked **in the order written**, before a connection is touched. The first
  one that fails ends the run with `Failure::Require`, and its message becomes the
  outcome's `message` (`summary()` reads `require: userId must be positive`).
- Lines taken with `use` come first, then the block's own.
- With `instances:` (a batch), every `require` is checked for **every row before anything
  is written**, and a failure says which row: `(row N)`.
