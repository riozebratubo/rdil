# dil2rdil report: ../dil/samples/targetsguide

Converted to `build/dil2rdil/targetsguide`.

| | count |
|---|---|
| native bodies translated whole | 7 of 8 |
| C++ items translated whole | 6 |
| C++ items translated in part | 9 |
| C++ items left out | 0 |
| statements left as `rdil::todo_cxx!` | 20 |

`rdil::todo_cxx!` compiles in a debug build (and panics if reached) and refuses a release
build: each one is a place to write the Rust by hand. The C++ it stands for is in a
comment above it.

## Native bodies

- `NotesExporter.writeExport`: translated
- `NotesExporter.shareExport`: translated
- `NotesExporter.shareText`: translated
- `NotesExporter.readText`: translated
- `NotesExporter.secretsAvailable`: translated
- `NotesExporter.saveToken`: translated
- `NotesExporter.loadToken`: translated
- `NotesExporter.listenForFiles`: 2 statement(s) to write
  - targetsguide.dil:59: the variable `ui::NotesExporter::fn_listenForFiles::(lambda at ..\dil\samples\targetsguide\targetsguide.dil:58:32)::operator(...
  - targetsguide.dil:60: the variable `ui::NotesExporter::fn_listenForFiles::(lambda at ..\dil\samples\targetsguide\targetsguide.dil:58:32)::operator(...

## C++ translated in part

- `exporter::::write_all`
  - exporter.cpp:19: a call to `fopen` (2 arguments)
  - exporter.cpp:20: the variable `exporter::::write_all::f`
  - exporter.cpp:22: a call to `fwrite` (4 arguments)
  - exporter.cpp:23: a call to `fclose` (1 arguments)
- `exporter::::g_open`
  - exporter.cpp:28: its initial value: a Box<dyn FnMut(&str)> made
- `exporter::::open_hook`
  - exporter.cpp:32: Box<dyn FnMut(&str)>.operator bool()
- `exporter::write_export`
  - exporter.cpp:41: a /* std::error_code */ () made
  - exporter.cpp:42: std::filesystem::create_directories with 2 arguments
- `exporter::read_text`
  - exporter.cpp:50: a call to `fopen` (2 arguments)
  - exporter.cpp:51: the variable `exporter::read_text::f`
  - exporter.cpp:55: a call to `fread` (4 arguments)
  - exporter.cpp:57: a call to `fclose` (1 arguments)
- `exporter::share_text`
  - exporter.cpp:70: an expression libclang does not show
- `exporter::save_token`
  - exporter.cpp:76: a /* std::error_code */ () made
  - exporter.cpp:78: std::filesystem::remove with 2 arguments
  - exporter.cpp:80: &str where &Vec<u8> is wanted
- `exporter::load_token`
  - exporter.cpp:91: String where &Vec<u8> is wanted
- `exporter::on_open_file`
  - exporter.cpp:99: `exporter::::open_hook` used as a value

## C++ translated whole

- `exporter::::kTokenKey`
- `exporter::::token_path`
- `exporter::::g_open`
- `exporter::share_export`
- `exporter::secrets_available`
- `dil_main`

## CMakeLists.txt: not carried over

- dil_app() word `text/plain`

## Notes

- targetsguide.preview.cpp: the preview's stand-ins (rdil's preview builds the app's own code); not converted

## Copied as they are

- WindowsManifest.json
- AndroidManifest.xml
- LinuxManifest.json
- MacManifest.json
- IosManifest.json
