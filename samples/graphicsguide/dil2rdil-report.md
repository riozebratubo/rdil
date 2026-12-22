# dil2rdil report: ../dil/samples/graphicsguide

Converted to `build\dil2rdil\graphicsguide`.

| | count |
|---|---|
| native bodies translated whole | 0 of 0 |
| C++ items translated whole | 2 |
| C++ items translated in part | 1 |
| C++ items left out | 1 |
| statements left as `rdil::todo_cxx!` | 1 |

`rdil::todo_cxx!` compiles in a debug build (and panics if reached) and refuses a release
build: each one is a place to write the Rust by hand. The C++ it stands for is in a
comment above it.

## C++ translated in part

- `ChartView::setValues`
  - chartview.cpp:10: crate::cxx::ChartView::update (not translated)

## C++ left out (commented in the Rust)

- `ChartView::paint`: a method defined outside its class

## C++ translated whole

- `ChartView`
- `dil_main`

## CMakeLists.txt: not carried over

- PREVIEW_HARNESS ../dil/samples/graphicsguide/ui/chartview.cpp

## Copied as they are

- WindowsManifest.json
- AndroidManifest.xml
- LinuxManifest.json
- MacManifest.json
- IosManifest.json
- ui/icons/trend.svg
- ui/images/stripes.png
