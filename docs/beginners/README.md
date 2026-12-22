# rdil for beginners

Short, step-by-step guides — one per rdil module or feature — for someone who
has never used rdil, and has written little or no code before. Each one
explains the idea in plain words, shows the smallest example that works, and
points to the full guide and the reference for the rest.

Every `.dil` example on these pages is compiled by rdilc (and those with Rust in them by
rustc) whenever `tests/guide-beginners/beginners-docs-test.ps1` runs, so what you copy
from here builds.

## Read these first, in order

| | guide | you learn |
| --- | --- | --- |
| 1 | [Your first app](01-your-first-app.md) | copy the template, run it on the computer and a phone |
| 2 | [The rdil language](02-the-language.md) | elements, properties, bindings, handlers, functions |
| 3 | [Layout and controls](03-layout-and-controls.md) | rows, columns, anchors, buttons, fields, styles |
| 4 | [Lists and models](04-lists-and-models.md) | structs, lists, `for`, `ListView` |
| 5 | [The platform](05-the-platform.md) | screen size, dark mode, saved settings, clipboard, files, links |
| 6 | [Talking to Rust](06-talking-to-cpp.md) | `bind`, native functions, globals, threads |

Guide 6 and the module guides use a little Rust. If you come from DIL, [From DIL to
rdil](../FROM_DIL_TO_RDIL.md) says what changes; [Native code in
Rust](../FROM_DIL_TO_RDIL.md#4-native-code-in-rust) is the part of Rust an rdil app uses.

## Then pick the modules you need

**Data and the network**

| | guide | module | switch on with |
| --- | --- | --- | --- |
| 7 | [Networking](07-networking.md) | `rdil_net` | — |
| 8 | [JSON](08-json.md) | `rdil_json` | — |
| 9 | [Declared requests](09-declared-requests.md) | `.req`, `Request` | `requests` in `build.rs` |
| 10 | [SQL databases](10-sql.md) | `rdil_sql`, `.qry`, `Query` | `sql` |
| 11 | [ZIP and XML](11-zip-and-xml.md) | `rdil::zip`, `rdil::xml` | `zip`, `xml` |
| 12 | [Documents](12-documents.md) | `rdil::doc`, `DocumentPage`, PDFium | `doc`; `pdfium` for PDFs |
| 13 | [Encryption and secrets](13-crypto-and-secrets.md) | `rdil::crypto`, `rdil::secret` | `crypto`, `secret` |

**Devices and the system**

| | guide | module | switch on with |
| --- | --- | --- | --- |
| 14 | [Bluetooth](14-bluetooth.md) | `rdil::bt` | `bluetooth` |
| 15 | [Audio](15-audio.md) | `rdil::audio`, `Audio`, `SoundEffect` | `audio` |
| 16 | [Notifications](16-notifications.md) | `rdil::notify`, `Notification` | `notifications` |
| 17 | [Background work and downloads](17-background-work.md) | `rdil::work`, `Work` | `background_work`, `downloads` |
| 18 | [Alarms](18-alarms.md) | `rdil::alarm` | `alarms` |
| 19 | [Push messages](19-push.md) | `rdil::push` | `push` |
| 20 | [Keeping an app alive](20-keep-alive.md) | `rdil::keepalive` | `keep_alive` |
| 21 | [The photo library](21-photo-library.md) | `rdil::media` | `media_library` |

**Desktop apps**

| | guide | module | switch on with |
| --- | --- | --- | --- |
| 22 | [More than one window](22-windows.md) | `Window`, `Windows`, `rdil_ui::window` | — |
| 23 | [The system tray](23-system-tray.md) | `SystemTrayIcon`, `rdil::tray` | `system_tray` |
| 24 | [Starting programs](24-processes.md) | `Process`, `rdil::process` | `process` |

**More**

| | guide | module | switch on with |
| --- | --- | --- | --- |
| 25 | [Layouts from data](25-layouts-from-data.md) | `rdil_ui::dynamic`, `Host` | `dynamic` |
| 26 | [Translations](26-translations.md) | `dTr`, catalogs | `translations` in `build.rs` |
| 27 | [Testing](27-testing.md) | `rdil-test` | a test crate |
| 28 | [Debugging](28-debugging.md) | `debugger`, rdbg, the preview | — |

"Switch on with" is the Cargo feature you add to your app's `Cargo.toml`
(`sql = ["rdil/sql"]` under `[features]`, listed in `default`). A dash means nothing is
needed beyond naming the crate: a module you do not use costs your app nothing either way.

## After these

- [Creating an app](../CREATING_AN_APP.md) — one complete app, built step by
  step, with the architecture that keeps it easy to change
- [All the guides](../README.md) — controls, graphics, animation,
  accessibility, performance, release
- [The reference](../REFERENCE.md) — everything, specified
