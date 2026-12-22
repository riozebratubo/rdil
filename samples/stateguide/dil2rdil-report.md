# dil2rdil report: ../dil/samples/stateguide

Converted to `build/dil2rdil/stateguide`.

| | count |
|---|---|
| native bodies translated whole | 13 of 13 |
| C++ items translated whole | 20 |
| C++ items translated in part | 6 |
| C++ items left out | 0 |
| statements left as `rdil::todo_cxx!` | 14 |

`rdil::todo_cxx!` compiles in a debug build (and panics if reached) and refuses a release
build: each one is a place to write the Rust by hand. The C++ it stands for is in a
comment above it.

## Native bodies

- `Pantry.start`: translated
- `Pantry.add`: translated
- `Pantry.save`: translated
- `Pantry.toggle`: translated
- `Pantry.remove`: translated
- `Pantry.restore`: translated
- `Pantry.importSlowly`: translated
- `Pantry.loadName`: translated
- `Pantry.loadQty`: translated
- `Pantry.nameOf`: translated
- `Pantry.qtyOf`: translated
- `Pantry.doneOf`: translated
- `Pantry.exists`: translated

## C++ translated in part

- `app::pantry::add`
  - pantry.cpp:73: ++/-- inside an expression
- `app::pantry::save`
  - pantry.cpp:88: dil::VecModel::edit
  - pantry.cpp:89: the variable `app::pantry::save::g`
  - pantry.cpp:90: the variable `app::pantry::save::g`
  - pantry.cpp:92: dil::VecModel::changed
- `app::pantry::toggle`
  - pantry.cpp:104: dil::VecModel::edit
  - pantry.cpp:105: the variable `app::pantry::toggle::g`
  - pantry.cpp:106: the variable `app::pantry::toggle::g`
  - pantry.cpp:107: the variable `app::pantry::toggle::g`
  - pantry.cpp:108: dil::VecModel::changed
  - pantry.cpp:112: i32 where &mut /* C */ () is wanted
- `app::pantry::remove`
  - pantry.cpp:134: dil::VecModel::remove
- `app::pantry::restore_last_removed`
  - pantry.cpp:143: dil::VecModel::insert
- `app::pantry::import_slowly`
  - pantry.cpp:177: a cast to /* std::thread */ ()

## C++ translated whole

- `app::Todo`
- `app::todos`
- `app::todo_rows`
- `app::pantry::::g_rows`
- `app::pantry::::g_next_id`
- `app::pantry::::g_started`
- `app::pantry::::g_removed`
- `app::pantry::::g_removed_at`
- `app::pantry::::index_of`
- `app::pantry::::publish`
- `app::pantry::::changed`
- `app::pantry::start`
- `app::pantry::rows`
- `app::pantry::name_of`
- `app::pantry::qty_of`
- `app::pantry::done_of`
- `app::pantry::exists`
- `bind at lists_page.dil:45`
- `bind at loading_page.dil:16`
- `dil_main`

## CMakeLists.txt: not carried over

- PREVIEW_HARNESS src/pantry.cpp
- `list(TRANSFORM _sg_cpp_abs PREPEND ../dil/samples/stateguide/)`

## Copied as they are

- WindowsManifest.json
- AndroidManifest.xml
- LinuxManifest.json
- MacManifest.json
- IosManifest.json
- stateguide.req
- ui/stateguide.nav
