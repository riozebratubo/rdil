# dil2rdil report: ../dil/samples/docpage

Converted to `build\dil2rdil\docpage`.

| | count |
|---|---|
| native bodies translated whole | 1 of 1 |
| C++ items translated whole | 2 |
| C++ items translated in part | 0 |
| C++ items left out | 0 |
| statements left as `rdil::todo_cxx!` | 0 |

`rdil::todo_cxx!` compiles in a debug build (and panics if reached) and refuses a release
build: each one is a place to write the Rust by hand. The C++ it stands for is in a
comment above it.

## Native bodies

- `DocPage.h0_`: translated

## C++ translated whole

- `app::kChapterHtml`
- `dil_main`

## Notes

- docpage.preview.cpp: the preview's stand-ins (rdil's preview builds the app's own code); not converted

## Copied as they are

- WindowsManifest.json
- AndroidManifest.xml
- LinuxManifest.json
- MacManifest.json
- IosManifest.json
- README.md
