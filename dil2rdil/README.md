# dil2rdil

A DIL app folder converted to an rdil app folder (R17, DECISIONS D77/D78).

    dil2rdil\fetch-libclang.ps1                       # once: libclang 21.1.8
    cargo run -p dil2rdil -- <dil app folder> <out folder> [-v] [--keep-gen]
    build.ps1 -Project <out folder>                   # the converted app, as any rdil app

It needs DIL's compiler (`build\dilc\bin\dilc.exe`, or `--dilc` / `DILC`) and libclang
(`third_party\libclang`, which `fetch-libclang.ps1` fills, or `--libclang` / `RDIL_LIBCLANG`).

## What it does

1. **Reads the app**: `CMakeLists.txt`'s `project()` and `dil_app(...)` (its words, `set()`
   variables expanded, `DIL_APP_VARIANTS`), the manifests and files.
2. **Generates the C++** with `dilc --debug-lines` over the app's .dil files and every control
   they reach, so each native body sits in its component's method with `#line`s back to the
   .dil, and every type it names is declared.
3. **Reads the C++ with libclang** (loaded at run time, hand-written FFI, `src/clang.rs`): the
   generated units and the app's own `SOURCES`, copied into an owned tree (`src/ast.rs`) with
   each node's type, place (after `#line`) and what a reference names.
4. **Indexes rdil** (`src/index.rs`): the public functions, structs, fields, methods and
   derives of every crate under `crates`, by module path. rdil mirrors DIL's names, so
   `dil::net::get` is found as `rdil_net::get`, and its signature says where the context goes
   and what a callback is handed. A DIL name with no twin is not guessed at.
5. **Translates** (`src/xlate`): types, expressions, statements, functions, templates over
   the screen (one copy per component, D77), structs (with `Default` from their initialisers),
   enums, globals (thread-locals borrowed one full expression at a time), app models (D78),
   lambdas (closures; a captured screen is reached later through `self.me()`, D77), the
   `bind "<C++>"` strings, `dil_main()`.
6. **Writes the rdil app** (`src/write.rs`, `src/convert.rs`): the .dil files with their
   `native { }` bodies in Rust, the app's namespaces as Rust modules, `Cargo.toml`
   (dil_app()'s keywords as features, `[package.metadata.rdil]`), `build.rs`, `main.rs` /
   `android.rs`, the manifests (`"dil"` -> `"rdil"`) and every other file copied.

## What it does not translate

The rule that keeps the output compiling: only what dil2rdil knows the Rust of is written.

- A **statement** it cannot translate is kept as its C++ in a comment, with
  `rdil::todo_cxx!("<file>:<line>: <why>")` in its place: a debug build compiles (and panics
  if it is reached), a release build refuses until it is written by hand.
- A **function** whose signature has a type with no Rust here is left out, commented; a call
  to it is then a statement it cannot translate.
- A function that turns out to want the context is given a `cx` parameter, and the whole app
  is translated again with it (passes, `convert.rs`).

`<out>/dil2rdil-report.md` lists all of it: native bodies, items translated whole and in part
with each statement left, items left out and why, the CMake that has no Cargo counterpart
(LIBS, DEFINES, PREVIEW_HARNESS...), and what libclang reported.

Not converted at all: `*.preview.cpp` (rdil's preview builds the app's own code),
Objective-C / Java sources, a `dil_app()` inside a CMake loop.

## Checks

    cargo test -p dil2rdil                                   # unit tests + the fixture
    .\tests\dil2rdil\convert-samples.ps1                     # every DIL sample: converted, type-checked
    .\tests\dil2rdil\convert-samples.ps1 -Apps dil2rdil\tests\fixtures\mini

`tests/fixtures/mini` holds one of each translated pattern; `tests/convert.rs` asserts the Rust
written for each. `--dump <app>` (with `DUMP_FILE=<file suffix>`) prints what libclang read.
