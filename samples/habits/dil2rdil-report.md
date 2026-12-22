# dil2rdil report: ../dil/samples/habits

Converted to `build/dil2rdil/habits`.

| | count |
|---|---|
| native bodies translated whole | 11 of 11 |
| C++ items translated whole | 29 |
| C++ items translated in part | 16 |
| C++ items left out | 4 |
| statements left as `rdil::todo_cxx!` | 51 |

`rdil::todo_cxx!` compiles in a debug build (and panics if reached) and refuses a release
build: each one is a place to write the Rust by hand. The C++ it stands for is in a
comment above it.

## Native bodies

- `Tracker.start`: translated
- `Tracker.add`: translated
- `Tracker.rename`: translated
- `Tracker.remove`: translated
- `Tracker.toggleToday`: translated
- `Tracker.setDone`: translated
- `Tracker.select`: translated
- `Tracker.activated`: translated
- `Tracker.exportCsv`: translated
- `Tracker.shareProgress`: translated
- `Tracker.setLanguage`: translated

## C++ translated in part

- `habits::days_from_civil`
  - days.cpp:13: bool where i32 is wanted
- `habits::civil`
  - days.cpp:31: a braced list
- `habits::streak`
  - days.cpp:59: std::vector::rbegin
- `habits::done_on`
  - habit_store.cpp:36: std::binary_search with 3 arguments
- `habits::Store::open`
  - habit_store.cpp:47: a call to `qry::habitsdb::open`
  - habit_store.cpp:48: the variable `habits::Store::open::opened`
  - habit_store.cpp:50: a call to `qry::habitsdb::migrate`
  - habit_store.cpp:51: the variable `habits::Store::open::migrated`
  - habit_store.cpp:55: a /* qry::Habits::AllHabits */ () made
  - habit_store.cpp:56: the variable `habits::Store::open::all`
  - habit_store.cpp:58: the variable `habits::Store::open::all`
  - habit_store.cpp:66: a /* qry::Checkins::AllCheckins */ () made
  - habit_store.cpp:67: the variable `habits::Store::open::days`
  - habit_store.cpp:69: the variable `habits::Store::open::days`
- `habits::Store::add`
  - habit_store.cpp:90: a /* qry::Habits::AddHabit */ () made
  - habit_store.cpp:91: the variable `habits::Store::add::r`
  - habit_store.cpp:94: the variable `habits::Store::add::r`
- `habits::Store::rename`
  - habit_store.cpp:107: a /* qry::Habits::RenameHabit */ () made
- `habits::Store::remove`
  - habit_store.cpp:116: std::find_if with 3 arguments
  - habit_store.cpp:117: the variable `habits::Store::remove::it`
  - habit_store.cpp:121: a call to `qry::habitsdb::connection`
  - habit_store.cpp:122: the variable `habits::Store::remove::db`
  - habit_store.cpp:124: the variable `habits::Store::remove::db`
  - habit_store.cpp:125: the variable `habits::Store::remove::tx`
  - habit_store.cpp:128: the variable `habits::Store::remove::tx`
  - habit_store.cpp:129: std::vector::erase
- `habits::Store::set_done`
  - habit_store.cpp:139: std::lower_bound with 3 arguments
  - habit_store.cpp:140: the variable `habits::Store::set_done::at`
  - habit_store.cpp:141: bool where i32 is wanted
  - habit_store.cpp:143: a /* qry::Checkins::MarkDone */ () made
  - habit_store.cpp:145: the variable `habits::Store::set_done::r`
  - habit_store.cpp:148: std::vector::insert
  - habit_store.cpp:150: std::vector::erase
- `habits::Store::toggle_today`
  - habit_store.cpp:158: if with a declaration
- `habits::Store::notify`
  - habit_store.cpp:164: Box<dyn FnMut()>.operator bool()
- `habits::bridge::::refresh_selected`
  - bridge.cpp:87: crate::habits_cxx::Store::find (not translated)
  - bridge.cpp:88: the variable `habits::bridge::::refresh_selected::h`
  - bridge.cpp:94: the variable `habits::bridge::::refresh_selected::h`
  - bridge.cpp:95: the variable `habits::bridge::::refresh_selected::h`
  - bridge.cpp:96: the variable `habits::bridge::::refresh_selected::h`
  - bridge.cpp:97: the variable `habits::bridge::::refresh_selected::h`
  - bridge.cpp:98: the variable `habits::bridge::::refresh_selected::h`
  - bridge.cpp:110: the variable `habits::bridge::::refresh_selected::h`
  - bridge.cpp:115: a call to `habits::bridge::::sync_rows`
- `habits::bridge::::refresh`
  - bridge.cpp:124: crate::habits_cxx::Store::all (not translated)
  - bridge.cpp:129: a call to `habits::bridge::::sync_rows`
- `habits::bridge::ensure`
  - bridge.cpp:158: `habits::bridge::::refresh` used as a value
  - bridge.cpp:168: i32 where &mut /* C */ () is wanted
- `habits::bridge::export_csv`
  - bridge.cpp:181: a Vec<crate::habits_cxx::Habit> made
  - bridge.cpp:185: a call to `habits::bridge::::io`
- `habits::bridge::share_progress`
  - bridge.cpp:209: crate::habits_cxx::Store::all (not translated)

## C++ left out (commented in the Rust)

- `habits::Store::all`: its signature
- `habits::Store::find`: a method defined outside its class
- `habits::bridge::::io`: its signature has a type dil2rdil has no Rust for
- `habits::bridge::::sync_rows`: a template no component calls (or not over the screen)

## C++ translated whole

- `habits::Civil`
- `habits::Habit`
- `habits::Store`
- `habits::Store::empty`
- `habits::Store::on_changed`
- `habits::iso_date`
- `habits::weekday`
- `habits::today`
- `habits::best_streak`
- `habits::::trimmed`
- `habits::::ok`
- `habits::Store::get`
- `habits::bridge::::g_rows`
- `habits::bridge::::g_days`
- `habits::bridge::::g_selected`
- `habits::bridge::::g_ensured`
- `habits::bridge::::g_today`
- `habits::bridge::::g_midnight`
- `habits::bridge::::kWeeks`
- `habits::bridge::::row_of`
- `habits::bridge::::day_of_month`
- `habits::bridge::::seed`
- `habits::bridge::activated`
- `habits::bridge::rows`
- `habits::bridge::days`
- `habits::bridge::select`
- `bind at habits.dil:22`
- `bind at habit_page.dil:31`
- `dil_main`

## CMakeLists.txt: not carried over

- PREVIEW_HARNESS ../dil/samples/habits/src/days.cpp
- PREVIEW_HARNESS ../dil/samples/habits/src/habit_store.cpp
- PREVIEW_HARNESS ../dil/samples/habits/src/bridge.cpp
- `set_source_files_properties(../dil/samples/habits/src/habit_store.cpp PROPERTIES OBJECT_DEPENDS ${CMAKE_BINARY_DIR}/gen/habits.qry.h)`

## Copied as they are

- tests/habit_row.test.dil
- WindowsManifest.json
- AndroidManifest.xml
- LinuxManifest.json
- MacManifest.json
- IosManifest.json
- README.md
- src/quotes.req
- src/habits.qry
- ui/routes.nav
- i18n/pt_BR.po
