# dil2rdil report: ../dil/samples/pickprobe

Converted to `build/dil2rdil/pickprobe`.

| | count |
|---|---|
| native bodies translated whole | 0 of 4 |
| C++ items translated whole | 1 |
| C++ items translated in part | 0 |
| C++ items left out | 0 |
| statements left as `rdil::todo_cxx!` | 8 |

`rdil::todo_cxx!` compiles in a debug build (and panics if reached) and refuses a release
build: each one is a place to write the Rust by hand. The C++ it stands for is in a
comment above it.

## Native bodies

- `Pickprobe.writeSample`: 1 statement(s) to write
  - pickprobe.dil:28: if with a declaration
- `Pickprobe.takePhoto`: 3 statement(s) to write
  - pickprobe.dil:42: the variable `ui::Pickprobe::fn_takePhoto::(lambda at ..\dil\samples\pickprobe\pickprobe.dil:39:13)::operator()::p_`
  - pickprobe.dil:43: the variable `ui::Pickprobe::fn_takePhoto::(lambda at ..\dil\samples\pickprobe\pickprobe.dil:39:13)::operator()::p_`
  - pickprobe.dil:44: the variable `ui::Pickprobe::fn_takePhoto::(lambda at ..\dil\samples\pickprobe\pickprobe.dil:39:13)::operator()::p_`
- `Pickprobe.shareSample`: 1 statement(s) to write
  - pickprobe.dil:51: if with a declaration
- `Pickprobe.countEntries`: 3 statement(s) to write
  - pickprobe.dil:61: a /* std::error_code */ () made
  - pickprobe.dil:63: a /* std::filesystem::directory_iterator */ () made
  - pickprobe.dil:65: the variable `ui::Pickprobe::fn_countEntries::e_`

## C++ translated whole

- `dil_main`

## Copied as they are

- WindowsManifest.json
- AndroidManifest.xml
- LinuxManifest.json
- MacManifest.json
- IosManifest.json
