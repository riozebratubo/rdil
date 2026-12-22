# dil2rdil report: ../dil/samples/perfguide

Converted to `build/dil2rdil/perfguide`.

| | count |
|---|---|
| native bodies translated whole | 2 of 2 |
| C++ items translated whole | 2 |
| C++ items translated in part | 2 |
| C++ items left out | 1 |
| statements left as `rdil::todo_cxx!` | 3 |

`rdil::todo_cxx!` compiles in a debug build (and panics if reached) and refuses a release
build: each one is a place to write the Rust by hand. The C++ it stands for is in a
comment above it.

## Native bodies

- `PerfGuide.rankOnFrameThread`: translated
- `PerfGuide.rankOnThread`: translated

## C++ translated in part

- `work::rank_blocking`
  - work.cpp:44: std::chrono::steady_clock::now with 0 arguments
  - work.cpp:47: a call to `ms_since` (1 arguments)
- `work::rank_async`
  - work.cpp:55: a cast to /* std::thread */ ()

## C++ left out (commented in the Rust)

- `::ms_since`: its signature has a type dil2rdil has no Rust for

## C++ translated whole

- `score_all`
- `dil_main`

## CMakeLists.txt: not carried over

- PREVIEW_HARNESS ../dil/samples/perfguide/src/work.cpp
- PREVIEW_HARNESS ../dil/samples/perfguide/src/frame_stats.cpp

## Copied as they are

- WindowsManifest.json
- AndroidManifest.xml
- LinuxManifest.json
- MacManifest.json
- IosManifest.json
