# dil2rdil report: ../dil/samples/sql

Converted to `build/dil2rdil/sql`.

| | count |
|---|---|
| native bodies translated whole | 4 of 4 |
| C++ items translated whole | 5 |
| C++ items translated in part | 8 |
| C++ items left out | 0 |
| statements left as `rdil::todo_cxx!` | 28 |

`rdil::todo_cxx!` compiles in a debug build (and panics if reached) and refuses a release
build: each one is a place to write the Rust by hand. The C++ it stands for is in a
comment above it.

## Native bodies

- `Sql.showInfo`: translated
- `Sql.insertRows`: translated
- `Sql.summarize`: translated
- `Sql.clearRows`: translated

## C++ translated in part

- `app::::default_dir`
  - sql_app.cpp:24: a call to `getenv` (1 arguments)
  - sql_app.cpp:25: the variable `app::::default_dir::t`
  - sql_app.cpp:27: the variable `app::::default_dir::t`
- `app::::now_ms`
  - sql_app.cpp:38: a declaration that is not a variable
  - sql_app.cpp:39: a cast to /* std::chrono::duration<double, std::ratio<1, 1000>> */ ()
- `app::::format`
  - sql_app.cpp:45: snprintf with a format that is not a literal
- `app::::db (its start)`
  - sql_app.cpp:58: an expression libclang does not show
- `app::info`
  - sql_app.cpp:96: a &str made
  - sql_app.cpp:98: the variable `app::info::st`
  - sql_app.cpp:103: a &str made
  - sql_app.cpp:104: the variable `app::info::st`
- `app::insert_rows`
  - sql_app.cpp:126: &mut rdil_sql::Database where &/* 'd mut Database */ () is wanted
  - sql_app.cpp:127: a &str made
  - sql_app.cpp:132: the variable `app::insert_rows::st`
  - sql_app.cpp:133: the variable `app::insert_rows::st`
  - sql_app.cpp:134: the variable `app::insert_rows::st`
  - sql_app.cpp:136: the variable `app::insert_rows::st`
  - sql_app.cpp:138: the variable `app::insert_rows::tx`
- `app::summarize`
  - sql_app.cpp:157: a &str made
  - sql_app.cpp:159: the variable `app::summarize::st`
  - sql_app.cpp:162: the variable `app::summarize::st`
  - sql_app.cpp:171: a &str made
  - sql_app.cpp:174: the variable `app::summarize::st`
  - sql_app.cpp:177: the variable `app::summarize::st`
  - sql_app.cpp:186: a &str made
  - sql_app.cpp:189: the variable `app::summarize::st`
  - sql_app.cpp:196: an expression libclang does not show
- `app::clear_rows`
  - sql_app.cpp:208: an expression libclang does not show

## C++ translated whole

- `app::dir`
- `app::::db`
- `app::::scalar`
- `app::::failure`
- `dil_main`

## CMakeLists.txt: not carried over

- PREVIEW_HARNESS ../dil/samples/sql/sql_app.cpp

## Copied as they are

- WindowsManifest.json
- AndroidManifest.xml
- LinuxManifest.json
- MacManifest.json
- IosManifest.json
