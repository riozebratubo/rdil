# dil2rdil report: ../dil/samples/dashboard

Converted to `build/dil2rdil/dashboard`.

| | count |
|---|---|
| native bodies translated whole | 6 of 6 |
| C++ items translated whole | 4 |
| C++ items translated in part | 7 |
| C++ items left out | 0 |
| statements left as `rdil::todo_cxx!` | 29 |

`rdil::todo_cxx!` compiles in a debug build (and panics if reached) and refuses a release
build: each one is a place to write the Rust by hand. The C++ it stands for is in a
comment above it.

## Native bodies

- `Dashboard.startStore`: translated
- `Dashboard.tickStore`: translated
- `Dashboard.addPerson`: translated
- `Dashboard.removePerson`: translated
- `Dashboard.setAccent`: translated
- `Dashboard.measureBuild`: translated

## C++ translated in part

- `app::person`
  - dashboard_app.h:19: rdil_json::Value::new
  - dashboard_app.h:20: rdil_json::Value::new
  - dashboard_app.h:21: rdil_json::Value::new
- `app::start`
  - dashboard_app.h:48: rdil_json::Value::new
  - dashboard_app.h:49: rdil_json::Value::new
  - dashboard_app.h:50: rdil_json::Value::new
  - dashboard_app.h:51: rdil_json::Value::new
  - dashboard_app.h:52: rdil_json::Value::new
  - dashboard_app.h:53: rdil_json::Value::new
  - dashboard_app.h:54: &mut rdil_ui::dynamic::List where rdil_ui::model::AppRows<'_, rdil_json::Value> is wanted
  - dashboard_app.h:55: the variable `app::start::people`
- `app::tick`
  - dashboard_app.h:68: an expression libclang does not show
  - dashboard_app.h:70: an expression libclang does not show
  - dashboard_app.h:71: rdil_json::Value::new
  - dashboard_app.h:72: rdil_json::Value::new
  - dashboard_app.h:74: &mut rdil_ui::dynamic::List where rdil_ui::model::AppRows<'_, rdil_json::Value> is wanted
  - dashboard_app.h:75: the variable `app::tick::people`
- `app::add_person`
  - dashboard_app.h:86: the static `names` of the C++ type `const char *const[6]`
  - dashboard_app.h:87: &mut rdil_ui::dynamic::List where rdil_ui::model::AppRows<'_, rdil_json::Value> is wanted
  - dashboard_app.h:88: the variable `app::add_person::people`
- `app::remove_person`
  - dashboard_app.h:93: &mut rdil_ui::dynamic::List where rdil_ui::model::AppRows<'_, rdil_json::Value> is wanted
  - dashboard_app.h:94: the variable `app::remove_person::people`
- `app::set_accent`
  - dashboard_app.h:98: rdil_json::Value::new
- `app::measure_build`
  - dashboard_app.h:116: std::chrono::steady_clock::now with 0 arguments
  - dashboard_app.h:117: a /* dil::dyn::BuildReport */ () made
  - dashboard_app.h:118: dil::dyn::build (no rdil twin found)
  - dashboard_app.h:119: a cast to /* std::chrono::duration<double, std::ratio<1, 1000>> */ ()
  - dashboard_app.h:120: the variable `app::measure_build::t`
  - dashboard_app.h:121: the variable `app::measure_build::ms`

## C++ translated whole

- `app::seed`
- `app::roll`
- `app::money`
- `dil_main`

## CMakeLists.txt: not carried over

- dil_app() word `StatTile`
- dil_app() word `Button`

## Copied as they are

- WindowsManifest.json
- AndroidManifest.xml
- LinuxManifest.json
- MacManifest.json
- IosManifest.json
- layouts
