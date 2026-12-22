# dil2rdil report: ../dil/samples/testingguide

Converted to `build/dil2rdil/testingguide`.

| | count |
|---|---|
| native bodies translated whole | 3 of 3 |
| C++ items translated whole | 11 |
| C++ items translated in part | 7 |
| C++ items left out | 0 |
| statements left as `rdil::todo_cxx!` | 17 |

`rdil::todo_cxx!` compiles in a debug build (and panics if reached) and refuses a release
build: each one is a place to write the Rust by hand. The C++ it stands for is in a
comment above it.

## Native bodies

- `Splitter.shareText`: translated
- `Splitter.openDatabase`: translated
- `Splitter.saveBill`: translated

## C++ translated in part

- `app::::default_dir`
  - app_state.cpp:29: a call to `getenv` (1 arguments)
  - app_state.cpp:30: the variable `app::::default_dir::t`
  - app_state.cpp:32: the variable `app::::default_dir::t`
- `app::open`
  - app_state.cpp:42: an expression libclang does not show
  - app_state.cpp:47: a call to `qry::bills::migrate`
  - app_state.cpp:48: the variable `app::open::migrated`
- `app::save_bill`
  - app_state.cpp:77: a /* qry::Bills::AddBill */ () made
  - app_state.cpp:78: the variable `app::save_bill::r`
- `app::bill_count`
  - app_state.cpp:89: a /* qry::Bills::CountBills */ () made
  - app_state.cpp:90: the variable `app::bill_count::r`
- `app::total_cents`
  - app_state.cpp:95: a /* qry::Bills::TotalCents */ () made
  - app_state.cpp:96: the variable `app::total_cents::r`
- `split::compute`
  - split.cpp:75: std::vector::assign
- `split::share_text`
  - split.cpp:86: a cast to crate::split::Bill
  - split.cpp:87: the variable `split::share_text::s`
  - split.cpp:90: the variable `split::share_text::s`
  - split.cpp:92: the variable `split::share_text::s`

## C++ translated whole

- `app::::db`
- `app::::error_text`
- `app::dir`
- `app::ensure_open`
- `app::close`
- `app::last_error`
- `split::Bill`
- `split::Split`
- `split::parse_amount`
- `split::format_cents`
- `dil_main`

## CMakeLists.txt: not carried over

- PREVIEW_HARNESS ../dil/samples/testingguide/src/split.cpp
- PREVIEW_HARNESS ../dil/samples/testingguide/src/app_state.cpp
- `set_source_files_properties(../dil/samples/testingguide/src/app_state.cpp PROPERTIES OBJECT_DEPENDS ${CMAKE_BINARY_DIR}/gen/bills.qry.h)`

## Notes

- tests/splitter.test.dil: a .dil dil_app() does not name holds native code; copied unchanged

## Copied as they are

- tests/splitter.test.dil
- WindowsManifest.json
- AndroidManifest.xml
- LinuxManifest.json
- MacManifest.json
- IosManifest.json
- bills.qry
