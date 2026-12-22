# dil2rdil report: ../dil/samples/links

Converted to `build\dil2rdil\links`.

| | count |
|---|---|
| native bodies translated whole | 0 of 0 |
| C++ items translated whole | 1 |
| C++ items translated in part | 0 |
| C++ items left out | 0 |
| statements left as `rdil::todo_cxx!` | 0 |

`rdil::todo_cxx!` compiles in a debug build (and panics if reached) and refuses a release
build: each one is a place to write the Rust by hand. The C++ it stands for is in a
comment above it.

## C++ translated whole

- `dil_main`

## CMakeLists.txt: not carried over

- dil_app() word `text/plain`
- dil_app() word `image/*`
- dil_app() word `*/*`

## Copied as they are

- WindowsManifest.json
- AndroidManifest.xml
- LinuxManifest.json
- MacManifest.json
- IosManifest.json
- links.nav
