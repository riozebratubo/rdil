# 12. Tooling and debugging

## The build

```rust
// build.rs
rdilc::build::app(
    &["ui/main.dil"],
    &rdilc::build::Options {
        queries: vec!["library.qry".to_string(), "users.qry".to_string()],
        ..Default::default()
    },
);
```

- The `.qry` files need the `sql` feature (`sql = ["rdil/sql"]`, or `sqlite_system`).
  Each file is compiled with the others visible (rdilc's `--with`), and every `.dil` of
  the app sees them all.
- The generated `qry_<stem>.rs` land in the build's `OUT_DIR`, under the module
  `crate::qry`; cargo rebuilds them when a `.qry` changes.
- `sqlite_android: true` in the Options makes rdilc check against SQLite 3.22: say it
  beside the `sqlite_system` feature (chapter [11](11-sqlite-and-android.md)).
- `qry_native_root` puts the app's types (`entity: native "app::Post"`) under another
  root than `crate`.
- The preview (`tools\preview.ps1 -App`) compiles the queries its `build.rs` names too.

## `rdilc` on a `.qry`

```text
rdilc <input.qry> -o <outdir> [--with <other.qry>]... [--sqlite bundled|android]
rdilc --dump-qry <input.qry> [--with <other.qry>]...
rdilc --check <input.qry> [--with <other.qry>]...
rdilc --check-app --all <app dir>
```

| Flag | |
|---|---|
| `-o <dir>` | where `qry_<stem>.rs` goes |
| `--with <file.qry>` | another `.qry` of the app: its Databases are visible, its ids and enums must not collide |
| `--sqlite <engine>` | `bundled` (default) or `android` (3.22.0) |
| `--dump-qry` | print the resolved file instead of code (below) |
| `--check` | analyse and report, writing nothing. This is what the language server runs |

Diagnostics name the `.qry` file and line, and most give a "did you mean". A Rust error
in a mapping (an explicit `map` line naming a field the type lacks) lands in the
generated file, next to a comment that names the `map` line.

## `--dump-qry`: what rdilc made of a file

```text
rdilc --dump-qry tests/qry-core/qry_test.qry
```

prints every block with its `use`s applied, which is what rdilc compiles and what the
device's descriptors will say:

- the resolved settings, properties, `require` lines and `map` rules, each marked with the
  block it came from;
- **every form of the statement** its holes can write, as checked;
- the bind type rdilc decided for each `{x}` (int or text);
- how each column is read (by position or by name, into which member), each rule with
  its place in the set order (`set 3`); `boxed` after the entity;
- for a generated statement, the SQL of each form and the columns it writes.

Look here first when a query is refused or reads the wrong thing. The test suites read
`--dump-qry` output to pin decisions down.

## Formatter, linter, language server, Zed

- **Formatter**: `rdilc --format [--write|--check] file.qry` re-indents by bracket depth.
  Strings (the SQL), comments and `native` blocks are left untouched.
  `rdilc --check-app --all <app dir>` checks every `.dil`, `.req` and `.qry` the app
  lists, with the options its `build.rs` gives.
- **Language server**: `rdilc --lsp` serves `.qry` files: diagnostics from `--check` (with
  the app's other `.qry` files as `--with`), keyword completion, and the blocks as document
  symbols.
- **Zed**: the `tree-sitter-dilblocks` grammar highlights `.req` and `.qry`, with
  **SQL injected into `.qry` strings**. See `zed/README.md`.

## Test suites

Each is a crate under `tests/`, run by `tests\rdil-test.ps1` (`-Filter qry`) or by cargo:

| Suite | What it covers |
|---|---|
| `rdil-test-qry-core` `qry_unit` | the language: binds, holes, enums, lists, migrations, the registry (`qry_test.qry`, `qry_fk.qry`) |
| `rdil-test-qry-core` `qry_map` | row mapping (`qry_map.qry`, the entities in `lib.rs`) |
| `rdil-test-qry-core` `qry_gen` | generated statements (`qry_gen.qry`) |
| `rdil-test-qry-core` `qry_g2` | instances beside clauses, `as`, `returning`, the registry's `run_async` (`qry_g2.qry`) |
| `rdil-test-qry-core` `qry_async` | workers, `per_thread`, cancel, `into model` |
| `rdil-test-qry-element` | the `Query` element |
| `rdil-test-qry-entities`, `rdil-test-qry-legacy` | rows into the app's types; the legacy schema steps |
| `rdil-test-qry-sqlite-system` | the `.qry` suites on SQLite 3.22 (`--features e322`) |
| DIL's `tests/qry-core/qry-error-test.ps1 -DilcExe <rdilc.exe>` | what each bad `.qry` is told, and good files that must compile (400+ cases; `-Show` prints every message): rdilc's messages are dilc's |
| DIL's `tests/qry-core/qry-element-error-test.ps1 -DilcExe <rdilc.exe>` | what bad `Query` elements are told |

```powershell
cargo test -p rdil-test-qry-core
.\tests\rdil-test.ps1 -Filter qry
```

## Common errors, and what they mean

| Message (paraphrased) | Fix |
|---|---|
| `X does not say which Database it runs against, and there are N` | `database: id` on the block or its group |
| `the id "get" of ... is also the id of ...` | give one block an explicit `id:` or a more specific name |
| `X is not checked against the schema: the {{ }} on line N ...` | a hole writes free text. Make it an enum or a literal choice, or say `unchecked` |
| `X can be written N ways ... the most it will is 64` | fewer holes, or `unchecked` |
| `{x} binds an enum, and dilc cannot tell its column` | write `{x:int}` or `{x:text}` |
| `X returns rows, and an expression has no name` | `count(*) AS "n:int"` |
| `a generated update with no where changes every row` | add `where` lines, an instance (the key finds the row), or `where all` |
| `instance: takes an object of the app's own class` | add `entity: native "app::T"` |
| `X holds blocks, so it is a group, and a group carries defaults only` | move shared lines into a fragment and `use` it |
| `the source ... has no table / describes a column ... and the source has none` | fix the description, or `force` to make it a warning |
| `the source ... is at user_version N, which this Database's migrations do not account for` | `versions: table "..."` |
| `returning needs SQLite 3.35` | an `SQLITE system` app: read the row back with a select |
| Rust: `no field 'x' on type 'Post'`, beside a `map` line's comment | an explicit `map` line names a field the type lacks (or has private) |
| Rust: `the trait Entity is not implemented for Post` | a pairing by name needs `rdil_sql::entity!` on the type (or `Entity` by hand) |
| `the column `type` cannot be a member ...: it is a Rust keyword` | alias the column (`AS "kind:string"`), or `map` it to another member |
| `into model copies each row into a model, and boxed rows are boxes, which it does not copy` | take `boxed` off, or fill the model from Rust |
| `boxed goes after the class an entity names` | `entity: native "app::T" boxed`; a struct rdilc writes is never boxed |
| `entity: says what rows go into, and returns: list int gives the first column of each row` | `list T` / `map K -> V` take no entity (and no `map` lines, no `into model`) |
| `returns: map K -> V gives the first two columns of each row, and its statement returns 1 column` | select at least two columns (one for `list T`) |
| `a map's key cannot be optional` | `map K -> V?`: only the value may be `?` |
| `.dil`: `query 'x' returns a list of values ..., which only C++ reads` | no `result.values` on a `Query`; read `rowCount`, or run it from Rust (the message keeps DIL's words) |
