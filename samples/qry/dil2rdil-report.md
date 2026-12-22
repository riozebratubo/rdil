# dil2rdil report: ../dil/samples/qry

Converted to `build/dil2rdil/qry`.

| | count |
|---|---|
| native bodies translated whole | 1 of 1 |
| C++ items translated whole | 2 |
| C++ items translated in part | 2 |
| C++ items left out | 0 |
| statements left as `rdil::todo_cxx!` | 7 |

`rdil::todo_cxx!` compiles in a debug build (and panics if reached) and refuses a release
build: each one is a place to write the Rust by hand. The C++ it stands for is in a
comment above it.

## Native bodies

- `Qry.openDatabase`: translated

## C++ translated in part

- `app::::default_dir`
  - qry_app.cpp:14: a call to `getenv` (1 arguments)
  - qry_app.cpp:15: the variable `app::::default_dir::t`
  - qry_app.cpp:17: the variable `app::::default_dir::t`
- `app::open_notes`
  - qry_app.cpp:26: a call to `qry::notes::open`
  - qry_app.cpp:27: the variable `app::open_notes::opened`
  - qry_app.cpp:29: a call to `qry::notes::migrate`
  - qry_app.cpp:30: the variable `app::open_notes::migrated`

## C++ translated whole

- `app::dir`
- `dil_main`

## CMakeLists.txt: not carried over

- PREVIEW_HARNESS ../dil/samples/qry/qry_app.cpp
- `set_source_files_properties(../dil/samples/qry/qry_app.cpp PROPERTIES OBJECT_DEPENDS ${CMAKE_BINARY_DIR}/gen/notes.qry.h)`

## Copied as they are

- WindowsManifest.json
- AndroidManifest.xml
- LinuxManifest.json
- MacManifest.json
- IosManifest.json
- notes.qry
