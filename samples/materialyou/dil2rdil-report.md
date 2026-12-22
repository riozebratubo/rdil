# dil2rdil report: ../dil/samples/materialyou

Converted to `build\dil2rdil\materialyou`.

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

## Notes

- ../dil/samples/demo/controls_gallery.dil is outside the app's folder: copied in as controls_gallery.dil

## Copied as they are

- WindowsManifest.json
- AndroidManifest.xml
- LinuxManifest.json
- MacManifest.json
- IosManifest.json
