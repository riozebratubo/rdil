# dil2rdil report: ../dil/samples/audioguide

Converted to `build/dil2rdil/audioguide`.

| | count |
|---|---|
| native bodies translated whole | 8 of 8 |
| C++ items translated whole | 10 |
| C++ items translated in part | 11 |
| C++ items left out | 2 |
| statements left as `rdil::todo_cxx!` | 32 |

`rdil::todo_cxx!` compiles in a debug build (and panics if reached) and refuses a release
build: each one is a place to write the Rust by hand. The C++ it stands for is in a
comment above it.

## Native bodies

- `Studio.keepTake`: translated
- `Studio.deleteMemo`: translated
- `Studio.shareMemo`: translated
- `Studio.toneStart`: translated
- `Studio.toneStop`: translated
- `Studio.toneSet`: translated
- `Studio.setLowLatency`: translated
- `Studio.deviceLine`: translated

## C++ translated in part

- `tapes::::write_bytes`
  - studio.cpp:37: a /* std::error_code */ () made
  - studio.cpp:38: std::filesystem::create_directories with 2 arguments
  - studio.cpp:39: a /* std::basic_ofstream<char> */ () made
  - studio.cpp:40: the variable `tapes::::write_bytes::f`
  - studio.cpp:41: the variable `tapes::::write_bytes::f`
- `tapes::::length_ms`
  - studio.cpp:64: more arguments than rdil's function takes (2 for 1)
  - studio.cpp:65: the variable `tapes::::length_ms::src`
  - studio.cpp:67: a pointer made
  - studio.cpp:68: the variable `tapes::::length_ms::dec`
  - studio.cpp:70: the variable `tapes::::length_ms::dec`
  - studio.cpp:72: a Vec<f32> made
  - studio.cpp:74: a for without all of init; condition; step
  - studio.cpp:76: the variable `tapes::::length_ms::dec`
- `tapes::::refresh`
  - studio.cpp:97: the variable `tapes::::g_worker`
- `tapes::::new_memo_path`
  - studio.cpp:119: a call to `strftime` (4 arguments)
- `tapes::ensure`
  - studio.cpp:175: a /* std::error_code */ () made
  - studio.cpp:176: std::filesystem::create_directories with 2 arguments
- `tapes::keep_take`
  - studio.cpp:193: a /* std::error_code */ () made
  - studio.cpp:194: std::filesystem::rename with 3 arguments
  - studio.cpp:195: the variable `tapes::keep_take::ec`
  - studio.cpp:199: the variable `tapes::::g_worker`
- `tapes::delete_memo`
  - studio.cpp:227: a /* std::error_code */ () made
  - studio.cpp:228: std::filesystem::remove with 2 arguments
- `tapes::share_memo`
  - studio.cpp:234: the variable `tapes::::g_worker`
- `tapes::tone_start`
  - studio.cpp:256: &mut u32 where bool is wanted
  - studio.cpp:258: the variable `tapes::::g_tone`
  - studio.cpp:260: a pointer made
  - studio.cpp:267: &mut u32 where bool is wanted
- `tapes::tone_stop`
  - studio.cpp:273: &mut u32 where bool is wanted
- `tapes::tone_set`
  - studio.cpp:279: the variable `tapes::::g_tone`
  - studio.cpp:281: the variable `tapes::::g_tone`
  - studio.cpp:282: the variable `tapes::::g_tone`

## C++ left out (commented in the Rust)

- `tapes::::fs_path`: its signature has a type dil2rdil has no Rust for
- `tapes::::row_for`: its signature has a type dil2rdil has no Rust for

## C++ translated whole

- `tapes::::memo_dir`
- `tapes::::share_dir`
- `tapes::::clock_text`
- `tapes::::g_memos`
- `tapes::::g_tone_id`
- `tapes::memos`
- `tapes::set_low_latency`
- `tapes::device_line`
- `bind at memos_page.dil:14`
- `dil_main`

## CMakeLists.txt: not carried over

- PREVIEW_HARNESS src/studio.cpp
- `list(TRANSFORM _tapes_cpp_abs PREPEND ../dil/samples/audioguide/)`

## What libclang reported

```
../dil/samples/audioguide/src/studio.cpp:82:14: error: no viable overloaded '='
../dil/samples/audioguide/src/studio.cpp:86:23: error: no viable conversion from 'basic_string<typename char_traits<char8_t>::char_type, char_traits<char8_t>, allocator<char8_t>>' to 'const basic_string<char, char_traits<char>, allocator<char>>'
../dil/samples/audioguide/src/studio.cpp:243:51: error: invalid operands to binary expression ('basic_string<char, std::char_traits<char>, std::allocator<char>>' and 'basic_string<typename char_traits<char8_t>::char_type, std::char_traits<char8_t>, std::allocator<char8_t>>' (aka 'basic_string<char8_t, std::char_traits<char8_t>, std::allocator<char8_t>>'))
```

## Copied as they are

- WindowsManifest.json
- AndroidManifest.xml
- LinuxManifest.json
- MacManifest.json
- IosManifest.json
- ui/sounds
