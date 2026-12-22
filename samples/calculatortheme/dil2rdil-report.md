# dil2rdil report: ../dil/samples/calculatortheme

Converted to `build/dil2rdil/calculatortheme`.

| | count |
|---|---|
| native bodies translated whole | 0 of 8 |
| C++ items translated whole | 0 |
| C++ items translated in part | 1 |
| C++ items left out | 0 |
| statements left as `rdil::todo_cxx!` | 31 |

`rdil::todo_cxx!` compiles in a debug build (and panics if reached) and refuses a release
build: each one is a place to write the Rust by hand. The C++ it stands for is in a
comment above it.

## Native bodies

- `CalculatorTheme.glyphsOf`: 1 statement(s) to write
  - calculatortheme.dil:68: a call to `calc::glyphs`
- `CalculatorTheme.suffixesOf`: 1 statement(s) to write
  - calculatortheme.dil:69: a call to `calc::suffixes`
- `CalculatorTheme.prettyOf`: 1 statement(s) to write
  - calculatortheme.dil:70: a call to `calc::pretty`
- `CalculatorTheme.formatRaw`: 1 statement(s) to write
  - calculatortheme.dil:71: a call to `calc::format`
- `CalculatorTheme.previewOf`: 4 statement(s) to write
  - calculatortheme.dil:74: a call to `calc::has_operation`
  - calculatortheme.dil:76: a call to `calc::preview`
  - calculatortheme.dil:77: the variable `ui::CalculatorTheme::fn_previewOf::r`
  - calculatortheme.dil:79: a call to `calc::format`
- `CalculatorTheme.apply`: 15 statement(s) to write
  - calculatortheme.dil:85: a /* calc::State */ () made
  - calculatortheme.dil:86: the variable `ui::CalculatorTheme::fn_apply::s`
  - calculatortheme.dil:87: the variable `ui::CalculatorTheme::fn_apply::s`
  - calculatortheme.dil:88: the variable `ui::CalculatorTheme::fn_apply::s`
  - calculatortheme.dil:89: the variable `ui::CalculatorTheme::fn_apply::s`
  - calculatortheme.dil:90: the variable `ui::CalculatorTheme::fn_apply::s`
  - calculatortheme.dil:91: a call to `calc::press`
  - calculatortheme.dil:92: the variable `ui::CalculatorTheme::fn_apply::s`
  - calculatortheme.dil:93: the variable `ui::CalculatorTheme::fn_apply::s`
  - calculatortheme.dil:94: the variable `ui::CalculatorTheme::fn_apply::s`
  - calculatortheme.dil:95: the variable `ui::CalculatorTheme::fn_apply::s`
  - calculatortheme.dil:96: the variable `ui::CalculatorTheme::fn_apply::s`
  - calculatortheme.dil:97: the variable `ui::CalculatorTheme::fn_apply::r`
  - calculatortheme.dil:98: the variable `ui::CalculatorTheme::fn_apply::r`
  - calculatortheme.dil:103: the variable `ui::CalculatorTheme::fn_apply::r`
- `CalculatorTheme.setExpr`: 1 statement(s) to write
  - calculatortheme.dil:108: a call to `calc::split`
- `CalculatorTheme.pasteText`: 6 statement(s) to write
  - calculatortheme.dil:114: a /* calc::State */ () made
  - calculatortheme.dil:115: the variable `ui::CalculatorTheme::fn_pasteText::s`
  - calculatortheme.dil:116: the variable `ui::CalculatorTheme::fn_pasteText::s`
  - calculatortheme.dil:117: a call to `calc::paste`
  - calculatortheme.dil:119: the variable `ui::CalculatorTheme::fn_pasteText::s`
  - calculatortheme.dil:120: the variable `ui::CalculatorTheme::fn_pasteText::s`

## C++ translated in part

- `dil_main`
  - main.cpp:13: a call to `srand` (1 arguments)

## Copied as they are

- WindowsManifest.json
- AndroidManifest.xml
- LinuxManifest.json
- MacManifest.json
- IosManifest.json
- README.md
- icons
