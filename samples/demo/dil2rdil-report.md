# dil2rdil report: ../dil/samples/demo

Converted to `build/dil2rdil/demo`.

| | count |
|---|---|
| native bodies translated whole | 7 of 16 |
| C++ items translated whole | 18 |
| C++ items translated in part | 14 |
| C++ items left out | 6 |
| statements left as `rdil::todo_cxx!` | 75 |

`rdil::todo_cxx!` compiles in a debug build (and panics if reached) and refuses a release
build: each one is a place to write the Rust by hand. The C++ it stands for is in a
comment above it.

## Native bodies

- `MainScreen.contactsAdd`: translated
- `MainScreen.contactsRemove`: translated
- `MainScreen.contactsRename`: translated
- `MainScreen.contactsRotate`: translated
- `MainScreen.contactsReset`: translated
- `MainScreen.contactsStar`: translated
- `MainScreen.titleHash`: translated
- `MainScreen.h3_`: 2 statement(s) to write
  - main_screen.dil:415: dil::pool_of (no rdil twin found)
  - main_screen.dil:416: the variable `ui::MainScreen::h3_::pool`
- `MainScreen.h8_`: 1 statement(s) to write
  - main_screen.dil:494: the variable `ui::MainScreen::h8_::list`
- `MainScreen.h31_`: 1 statement(s) to write
  - main_screen.dil:934: the enumerator ui::Mood::Calm
- `MainScreen.h109_`: 2 statement(s) to write
  - main_screen.dil:3848: the variable `ui::MainScreen::h109_::cityList`
  - main_screen.dil:3849: the variable `ui::MainScreen::h109_::cityList`
- `MainScreen.h112_`: 4 statement(s) to write
  - main_screen.dil:3971: the variable `ui::MainScreen::h112_::cityTable`
  - main_screen.dil:3972: the variable `ui::MainScreen::h112_::cityTable`
  - main_screen.dil:3975: the variable `ui::MainScreen::h112_::first`
  - main_screen.dil:3977: the variable `ui::MainScreen::h112_::carousel`
- `MainScreen.h113_`: 1 statement(s) to write
  - main_screen.dil:3999: the variable `ui::MainScreen::h113_::scaleList`
- `MainScreen.h114_`: 1 statement(s) to write
  - main_screen.dil:4006: the variable `ui::MainScreen::h114_::scaleList`
- `MainScreen.h116_`: 1 statement(s) to write
  - main_screen.dil:4087: the variable `ui::MainScreen::h116_::scaleList`
- `MainScreen.h117_`: 1 statement(s) to write
  - main_screen.dil:4097: the variable `ui::MainScreen::h117_::scaleList`

## C++ translated in part

- `app::contacts`
  - contacts.cpp:72: a call to `app::::book`
- `app::contacts_add`
  - contacts.cpp:77: a call to `app::::book`
  - contacts.cpp:80: the variable `app::contacts_add::b`
  - contacts.cpp:81: the variable `app::contacts_add::b`
  - contacts.cpp:82: the variable `app::contacts_add::b`
  - contacts.cpp:83: the variable `app::contacts_add::b`
  - contacts.cpp:84: the variable `app::contacts_add::b`
- `app::contacts_remove`
  - contacts.cpp:89: a call to `app::::book`
  - contacts.cpp:90: the variable `app::contacts_remove::b`
  - contacts.cpp:92: the variable `app::contacts_remove::b`
  - contacts.cpp:93: the variable `app::contacts_remove::b`
- `app::contacts_rename`
  - contacts.cpp:98: a call to `app::::book`
  - contacts.cpp:99: the variable `app::contacts_rename::b`
  - contacts.cpp:101: the variable `app::contacts_rename::b`
  - contacts.cpp:102: the variable `app::contacts_rename::c`
  - contacts.cpp:104: the variable `app::contacts_rename::b`
- `app::contacts_rotate`
  - contacts.cpp:109: a call to `app::::book`
  - contacts.cpp:110: the variable `app::contacts_rotate::b`
  - contacts.cpp:112: the variable `app::contacts_rotate::b`
  - contacts.cpp:113: the variable `app::contacts_rotate::b`
  - contacts.cpp:114: the variable `app::contacts_rotate::b`
  - contacts.cpp:115: the variable `app::contacts_rotate::b`
  - contacts.cpp:116: the variable `app::contacts_rotate::b`
- `app::contacts_star`
  - contacts.cpp:121: a call to `app::::book`
  - contacts.cpp:122: the variable `app::contacts_star::b`
  - contacts.cpp:124: the variable `app::contacts_star::b`
  - contacts.cpp:125: the variable `app::contacts_star::b`
- `app::contacts_reset`
  - contacts.cpp:130: a call to `app::::book`
  - contacts.cpp:131: the variable `app::contacts_reset::b`
  - contacts.cpp:132: a call to `app::::seed`
  - contacts.cpp:133: the variable `app::contacts_reset::b`
- `app::cities`
  - contacts.cpp:167: the static `a` of the C++ type `app::(anonymous namespace)::Atlas`
  - contacts.cpp:168: the variable `app::cities::a`
- `app::scale_contacts`
  - contacts.cpp:229: a call to `app::::crowd`
- `app::scale_insert`
  - contacts.cpp:234: a call to `app::::crowd`
  - contacts.cpp:235: the variable `app::scale_insert::c`
  - contacts.cpp:237: the variable `app::scale_insert::c`
  - contacts.cpp:238: the variable `app::scale_insert::c`
  - contacts.cpp:239: the variable `app::scale_insert::n`
  - contacts.cpp:240: the variable `app::scale_insert::n`
  - contacts.cpp:241: the variable `app::scale_insert::c`
  - contacts.cpp:242: the variable `app::scale_insert::c`
  - contacts.cpp:243: the variable `app::scale_insert::c`
- `app::scale_remove`
  - contacts.cpp:248: a call to `app::::crowd`
  - contacts.cpp:249: the variable `app::scale_remove::c`
  - contacts.cpp:251: the variable `app::scale_remove::c`
  - contacts.cpp:252: the variable `app::scale_remove::c`
  - contacts.cpp:253: the variable `app::scale_remove::c`
  - contacts.cpp:254: the variable `app::scale_remove::c`
- `app::scale_step`
  - contacts.cpp:260: a call to `app::::crowd`
  - contacts.cpp:261: the variable `app::scale_step::phase`
  - contacts.cpp:262: the variable `app::scale_step::times`
- `swatch_provider`
  - demo.cpp:29: a lambda where no callback is wanted
  - demo.cpp:36: a braced list
  - demo.cpp:37: &str where bool is wanted
  - demo.cpp:48: std::vector::assign
  - demo.cpp:52: &mut i32 where usize is wanted
  - demo.cpp:56: the variable `::swatch_provider::rgb`
  - demo.cpp:57: the variable `::swatch_provider::p`
  - demo.cpp:59: the variable `::swatch_provider::p`
- `demo::install_image_providers`
  - demo.cpp:70: `::swatch_provider` used as a value

## C++ left out (commented in the Rust)

- `app::::Book::row`: its signature
- `app::::seed`: its signature has a type dil2rdil has no Rust for
- `app::::book`: its signature has a type dil2rdil has no Rust for
- `app::::Atlas::row`: its signature
- `app::::Crowd::row`: its signature
- `app::::crowd`: its signature has a type dil2rdil has no Rust for

## C++ translated whole

- `app::State`
- `app::state`
- `app::::Book`
- `app::::Book::count`
- `app::::person`
- `app::::Atlas`
- `app::::Atlas::count`
- `app::::Crowd`
- `app::::Crowd::count`
- `app::scale_counted`
- `app::stage5_counted`
- `app::views_counted`
- `app::notes_counted`
- `bind at main_screen.dil:135`
- `bind at main_screen.dil:391`
- `bind at main_screen.dil:392`
- `bind at main_screen.dil:395`
- `dil_main`

## Notes

- main_screen.preview.cpp: the preview's stand-ins (rdil's preview builds the app's own code); not converted

## Copied as they are

- WindowsManifest.json
- AndroidManifest.xml
- LinuxManifest.json
- MacManifest.json
- IosManifest.json
- README.md
- images
