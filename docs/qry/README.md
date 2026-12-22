# The `.qry` language

`.qry` is rdil's declarative SQL language. A `.qry` file declares an app's database (its
migrations and the tables it describes) and every statement the app runs against it.
`rdilc` compiles each file into typed Rust: one struct per query, with setters for its
parameters, a `run()`, and a result whose shape the file declares. A `.qry` is the same
file for DIL and for rdil.

`.qry` is the third rdil front end, beside `.dil` (screens) and `.req` (HTTP requests). It
uses the same lexer and the same conventions, and it is built the same way.

> **Quick reference:** [QUICK_REFERENCE.md](QUICK_REFERENCE.md) lists every construct on
> one page. Use the chapters for the detail.

## Chapters

1. [Overview](01-overview.md): what `.qry` is for, what `rdilc` does with a file, a first
   example end to end, and the build wiring.
2. [File structure](02-file-structure.md): lexical rules, `native { }`, `enum`, blocks,
   groups, ids, `use`, settings and keyword lines, reserved words.
3. [Database and schema](03-database-and-schema.md): the `Database` block, `Migration`,
   versions, `table` descriptions, `source:`, `force` / `unchecked`, functions and
   collations, `migrate()` and `check_schema()`.
4. [Properties, expressions and `require`](04-properties-and-require.md): typed
   parameters, defaults, optional values, the expression language and `require` lines.
5. [SQL templates: binds and holes](05-sql-templates.md): `query:`, `{x}` binds,
   `{x:int}` / `{x:text}`, lists, `{{ }}` holes, build-time checking, variants, quoting.
6. [Results and mapping](06-results-and-mapping.md): `returns:`, `entity:`, the struct
   rdilc writes, `map` lines, `on null`, `via` codecs, enums, how rows are read.
7. [Generated statements](07-generated-statements.md): `kind:`, `where` / `when`,
   `set`, `order:`, `limit:` / `offset:`, `instance:` / `instances:`, `returning`,
   `conflict:`, and what rdilc writes for each.
8. [The Rust API](08-cpp-api.md): the generated modules and structs, `Outcome`,
   `Failure`, result shapes, batches, the string-keyed registry.
9. [Threads, workers and models](09-threads-and-models.md): `connection:`,
   `per_thread`, `run_async()`, cancelling, `into model`, a connection handed in.
10. [The `Query` element in `.dil`](10-query-element.md): running declared queries from a
    screen.
11. [SQLite engines and Android](11-sqlite-and-android.md): the bundled engine, Android's
    own (`sqlite_system`, 3.22), the upsert rewrite, what is not available.
12. [Tooling and debugging](12-tooling-and-debugging.md): the build, `rdilc` flags,
    `--dump-qry`, `--check`, the formatter, the language server, Zed, the test suites.
13. [Grammar](13-grammar.md): the whole syntax in one place.

## Where else `.qry` is written about

- `docs/REFERENCE.md`, section "Declared queries: `.qry`": the short overview in the main
  rdil reference.
- rdil's own choices are in
  `DECISIONS.md` (D74: rows into the app's types by field and by trait; the Rust
  spellings of the generated API).

## Worked examples in the repository

| File | What it shows |
|---|---|
| `samples/qry/notes.qry` + `qry.dil` | A small app: a `per_thread` Database and `Query` elements on a screen |
| `samples/habits/src/habits.qry` | A `per_thread` Database used from the app's Rust (`src/habit_store.rs`) |
| `tests/qry-core/qry_test.qry`, `qry_fk.qry` | The language's stage 1 tests: binds, holes, enums, migrations |
| `tests/qry-core/qry_map.qry` + the entities in `lib.rs` | Row mapping: entities, `map`, `on null`, `via` |
| `tests/qry-core/qry_gen.qry` + the entities in `lib.rs` | Generated statements of all five kinds |
| `tests/qry-core/qry_g2.qry` | Instances beside clauses, `as`, `returning`, `into model`, the registry's `run_async` |
| `tests/qry-core/qry_async.qry`, `tests/qry-element/qry_element.qry` | Workers and the `Query` element |
