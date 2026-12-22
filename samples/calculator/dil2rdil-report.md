# dil2rdil report: ../dil/samples/calculator

Converted to `build/dil2rdil/calculator`.

| | count |
|---|---|
| native bodies translated whole | 8 of 8 |
| C++ items translated whole | 26 |
| C++ items translated in part | 13 |
| C++ items left out | 0 |
| statements left as `rdil::todo_cxx!` | 52 |

`rdil::todo_cxx!` compiles in a debug build (and panics if reached) and refuses a release
build: each one is a place to write the Rust by hand. The C++ it stands for is in a
comment above it.

## Native bodies

- `Calculator.glyphsOf`: translated
- `Calculator.suffixesOf`: translated
- `Calculator.prettyOf`: translated
- `Calculator.formatRaw`: translated
- `Calculator.previewOf`: translated
- `Calculator.apply`: translated
- `Calculator.setExpr`: translated
- `Calculator.pasteText`: translated

## C++ translated in part

- `calc::is_func_tok`
  - calc_engine.h:49: std::string::back
- `calc::evaluate`
  - calc_engine.h:408: a /* calc::Parser */ () made
  - calc_engine.h:409: the variable `calc::evaluate::p`
  - calc_engine.h:410: the variable `calc::evaluate::p`
  - calc_engine.h:412: the variable `calc::evaluate::p`
- `calc::has_operation`
  - calc_engine.h:436: continue in a for (its step would be skipped)
- `calc::separators`
  - calc_engine.h:462: std::string::rfind
  - calc_engine.h:463: the variable `calc::separators::d`
  - calc_engine.h:465: std::string::find
  - calc_engine.h:466: the variable `calc::separators::z`
  - calc_engine.h:468: the variable `calc::separators::z`
  - calc_engine.h:469: the variable `calc::separators::z`
- `calc::tokens_of`
  - calc_engine.h:490: the printf conversion %e (no Rust twin)
  - calc_engine.h:493: std::string::find
  - calc_engine.h:494: the variable `calc::tokens_of::ep`
  - calc_engine.h:495: the variable `calc::tokens_of::ep`
  - calc_engine.h:496: the variable `calc::tokens_of::man`
  - calc_engine.h:503: the variable `calc::tokens_of::ex`
  - calc_engine.h:504: the variable `calc::tokens_of::man`
  - calc_engine.h:507: the variable `calc::tokens_of::e`
  - calc_engine.h:508: the variable `calc::tokens_of::es`
  - calc_engine.h:512: the printf conversion %g (no Rust twin)
  - calc_engine.h:514: std::string::find
  - calc_engine.h:530: std::string(...) with several arguments
- `calc::suffixes`
  - calc_engine.h:575: a Vec<String> made
  - calc_engine.h:599: the variable `calc::suffixes::out`
  - calc_engine.h:611: a Vec<String> made
- `calc::split`
  - calc_engine.h:668: i8 where &str is wanted
- `calc::is_fun`
  - calc_engine.h:678: the static `fun` of the C++ type `const double[5]`
  - calc_engine.h:679: the variable `calc::is_fun::fun`
- `calc::raw_of`
  - calc_engine.h:711: the printf conversion %g (no Rust twin)
- `calc::append_all`
  - calc_engine.h:755: std::vector::insert
- `calc::paste`
  - calc_engine.h:765: a lambda where no callback is wanted
  - calc_engine.h:769: std::string(...) with several arguments
  - calc_engine.h:769: operator() with 2 operands
- `calc::press`
  - calc_engine.h:802: a lambda where no callback is wanted
  - calc_engine.h:831: operator() with 1 operands
  - calc_engine.h:832: the variable `calc::press::v`
  - calc_engine.h:838: the variable `calc::press::v`
  - calc_engine.h:839: the variable `calc::press::m`
  - calc_engine.h:878: binary operator 33
  - calc_engine.h:887: binary operator 33
  - calc_engine.h:902: binary operator 33
  - calc_engine.h:906: a call to `rand` (0 arguments)
  - calc_engine.h:967: binary operator 33
  - calc_engine.h:982: binary operator 33
  - calc_engine.h:989: binary operator 33
  - calc_engine.h:1010: std::vector::erase
  - calc_engine.h:1020: std::vector::insert
  - calc_engine.h:1026: binary operator 33
  - calc_engine.h:1030: binary operator 33
- `dil_main`
  - main.cpp:13: a call to `srand` (1 arguments)

## C++ translated whole

- `calc::kPi`
- `calc::kE`
- `calc::Err`
- `calc::Result`
- `calc::is_digit_tok`
- `calc::is_num_tok`
- `calc::is_postfix_tok`
- `calc::is_const_tok`
- `calc::is_infix_tok`
- `calc::ends_value`
- `calc::starts_value`
- `calc::preview`
- `calc::Separators`
- `calc::glyph`
- `calc::glyphs`
- `calc::pretty`
- `calc::format`
- `calc::error_text`
- `calc::join`
- `calc::State`
- `calc::Outcome`
- `calc::Report`
- `calc::value_of`
- `calc::literal_start`
- `calc::literal_has`
- `calc::open_parens`

## Copied as they are

- WindowsManifest.json
- AndroidManifest.xml
- LinuxManifest.json
- MacManifest.json
- IosManifest.json
- README.md
