# From DIL to rdil

rdil is DIL re-created in Rust. An rdil app is written in the same DIL language, in the
same `.dil`, `.req`, `.qry` and `.nav` files, with the same controls and styles. What
changes is everything around those files: the code inside `native { }` blocks is Rust,
the project is a Cargo crate instead of a CMake one, the opt-in modules are Cargo
features, and the scripts, tests and tools are rdil's own.

This guide is for someone who knows DIL and wants to know what is different. It covers:

1. [What stays the same](#1-what-stays-the-same)
2. [The project: Cargo instead of CMake](#2-the-project-cargo-instead-of-cmake)
3. [The entry point](#3-the-entry-point)
4. [Native code in Rust](#4-native-code-in-rust)
5. [The runtime's calls, side by side](#5-the-runtimes-calls-side-by-side)
6. [Opt-in modules: features](#6-opt-in-modules-features)
7. [Building and running](#7-building-and-running)
8. [Tests](#8-tests)
9. [Tools](#9-tools)
10. [Versions](#10-versions)
11. [Converting an app: dil2rdil](#11-converting-an-app-dil2rdil)

The reference is [../REFERENCE.md](REFERENCE.md). The guides in this folder are the same
guides DIL has, written for rdil.

---

## 1. What stays the same

- **The language.** Components, properties, bindings, handlers, states, animations,
  `for` blocks, imports, structs and enums, globals, `persist`, `settings` and
  `native { }` blocks all mean what they mean in DIL. rdilc reads a `.dil` file the
  same way dilc does and reports the same errors in the same words.
- **The data files.** `.req` (HTTP requests), `.qry` (SQL) and `.nav` (navigation) keep
  their languages. rdilc checks them at build time as dilc does: a misspelled column
  in a `.qry` is a build error.
- **The controls and the styles.** `controls` is a copy of DIL's `dil/controls` (simple,
  material, fluent, cupertino, materialyou, material2) with the native bodies in Rust.
  A screen draws the same pixels in both. The sample checks compare them pixel by pixel.
- **The behaviour.** Layout, text, painting, input, animation timing, focus, keys and
  accessibility follow DIL's rules and numbers. Where rdil differs, the place says so.
- **The principles.** You pay only for what you use. There is no script engine: a
  binding is straight-line code. The binaries are small.

## 2. The project: Cargo instead of CMake

A DIL app is a folder with `CMakeLists.txt` and a `dil_app(...)` call. An rdil app is a
folder with `Cargo.toml` and `build.rs`. The manifests (`AndroidManifest.xml`,
`WindowsManifest.json`, `LinuxManifest.json`, `MacManifest.json`, `IosManifest.json`) are
the same files, read the same way.

DIL:

```cmake
cmake_minimum_required(VERSION 3.22)
project(notes CXX C)
include(${CMAKE_CURRENT_SOURCE_DIR}/../../dil/CMakeLists.txt)
dil_app(
    SOURCES main.cpp src/store.cpp
    DIL     notes.dil card.dil
    QUERIES src/notes.qry
    STYLE   material
    SQL
    ACCESSIBILITY)
```

rdil, `Cargo.toml`:

```toml
[package]
name = "notes"
version = "1.0.0"
edition = "2024"
publish = false

# its own workspace: rdil's crates are reached through rdil-install's patches
[workspace]

[[bin]]
name = "notes"
path = "main.rs"

# the same app on Android: libmain.so, which build.ps1 builds
[[example]]
name = "main"
path = "android.rs"
crate-type = ["cdylib"]
required-features = ["android"]

[features]
default = ["accessibility", "sql"]
android = []
accessibility = ["rdil/accessibility"]
sql = ["rdil/sql"]

[dependencies]
rdil = "1"
rdil-ui = "1"
rdil-core = "1"
rdil-render = "1"
rdil-sql = "1"

[build-dependencies]
rdilc = "1"

[package.metadata.rdil]
version_name = "1.0"
version_code = 1
```

and `build.rs`:

```rust
// The app's .dil files compiled into OUT_DIR (with every control they reach), and its
// identity on each platform from its manifests.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(
        &["notes.dil", "card.dil"],
        &rdilc::build::Options {
            queries: vec!["src/notes.qry".to_string()],
            style: "material".to_string(),
            accessibility: true,
            ..Default::default()
        },
    );
    rdilc::build::windows_app();
    rdilc::build::android_app();
    rdilc::build::linux_app();
    rdilc::build::macos_app();
}
```

How `dil_app()`'s words map:

| DIL `dil_app(...)` | rdil |
|---|---|
| `SOURCES a.cpp b.cpp` | Rust modules: `mod a;` in `main.rs` (or `#[path]` for a file in a subfolder) |
| `DIL a.dil b.dil` | the list `rdilc::build::app` takes |
| `REQUESTS`, `QUERIES`, `ROUTES` | `Options { requests, queries, routes, .. }` |
| `STYLE fluent` | `Options { style: "fluent".into(), .. }` |
| `NAMESPACE` | not needed: each `.dil` file is a module named after it (`crate::notes`) |
| `REGEX`, `SQLITE system` (compile-time checks) | `Options { regex: true, sqlite_android: true, .. }` with the features |
| `ACCESSIBILITY` | `Options { accessibility: true, .. }` and the `accessibility` feature |
| `ASSETS`, `ICONS`, `FONTS` | `[package.metadata.rdil] assets = [..]`, `icons = [..]`, `fonts = [..]` |
| `VERSION_NAME`, `VERSION_CODE`, `TARGET_SDK` | `[package.metadata.rdil] version_name`, `version_code`, `target_sdk` |
| `SQL`, `REGEX`, `NOTIFICATIONS`, ... (switches) | Cargo features of the `rdil` crate (section 6) |
| `DYNAMIC A B` | the `dynamic` feature, and `Options { dyn_components: vec!["A".into(), "B".into()], .. }` |
| `INCLUDES ../other` | `#[path = "../other/x.rs"] mod x;` |
| `TRANSLATIONS`, `LOCALES` | `Options { translations, .. }` and the `locales` feature |
| `DIL_APP_VARIANTS` | `[package.metadata.rdil] variants = [..]` |
| `COLORS argb`, `FONT_SIZES em` | `Options { argb_colors: true, em_font_sizes: true, .. }` |
| `MAX_LAYOUT_PASSES n` | `Options { max_layout_passes: n, .. }` |
| `LINKS ...`, `SHARE_IN ...` | `Options { links: vec![..], share_in: vec![..], .. }` with the `links` and `share_in` features |
| `LINT` | `Options { lint: true, .. }`, or `[package.metadata.rdil] lint = true` |
| `GLYPH_SMOOTHING UNHINTED\|GASP` | the `glyph_smoothing_unhinted` or `glyph_smoothing_gasp` feature |
| `KEY_DEBOUNCE [ms]` | the `key_debounce` feature, and `[package.metadata.rdil] key_debounce_ms = <ms>` (40 when not given) |
| `FONTS a.otf GLYPHS`, `GLYPHS LIGATURES` | the same words after the path: `[package.metadata.rdil] fonts = ["a.otf GLYPHS"]` |
| `dil_ship()` | not in rdil yet (the reference's "What rdil does not have yet") |

An app is its own Cargo workspace. It names rdil's crates by version (`rdil = "1"`), and
the build scripts patch them to the installed rdil tree that version resolves to (section 10).

## 3. The entry point

DIL's `main.cpp`:

```cpp
#include "dil/app/dil_app.h"
#include "notes.dil.h"

int dil_main(dil::Application& app)
{
    store::open();
    return app.run<ui::Notes>();
}
```

rdil's `main.rs`:

```rust
include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));
include!(concat!(env!("OUT_DIR"), "/dil_host_app.rs"));

mod store;

fn main() -> std::process::ExitCode {
    dil_start(|app| {
        app.with_cx(|cx| store::open(cx));
        app.run::<notes::Notes>()
    })
}
```

- `dil_app.rs` declares one module per `.dil` file (named after the file: `notes.dil` is
  `crate::notes`), and `dil_host_app.rs` brings in the platform's host.
- `dil_start` brings the platform up and calls the closure, as DIL's host calls
  `dil_main()`. `app.run::<T>()` builds the screen and returns when the app is closed.
- `app.with_cx(|cx| ...)` runs code with the context before the first frame. Most runtime
  calls take the context (section 4).
- `android.rs` is the same app as an Android `cdylib`. dil2rdil and the samples write it.

## 4. Native code in Rust

### 4.1 Native bodies

A `native { }` function or handler is Rust. `self` is the component's native view. It
reads and writes properties the way DIL's C++ does, with snake_case names:

| DIL (C++) | rdil (Rust) |
|---|---|
| `self.title()` | `self.title()` |
| `self.set_title("x")` | `self.set_title("x".to_string())` |
| `self.set_count(self.count() + 1)` | `self.set_count(self.count() + 1)` |
| `self.justEvaluated()` | `self.just_evaluated()` |
| `emit_saved(n)` | `self.emit_saved(n)` |
| an element by id: `list.set_offset(0)` | `let id = self.list_item(); self.cx().tree.set_scroll_offset(id, 0.0);` |
| a held component by id: `card.set_text(t)` | `self.card_with(\|k, cx, c\| k.set_text(cx, c, t))` |

```dil
Counter : Rectangle {
    property int count: 0
    property string label: ""

    function bump(by: int) native {
        self.set_count(self.count() + by);
        self.set_label(format!("{} taps", self.count()));
    }
}
```

The types are Rust's: `int` is `i32`, `real` is `f64`, `bool` is `bool`, `string` is
`String` (read as `&str` or `String`), `color` is `Color`, `list<T>` is `Vec<T>`, a
struct is the struct rdilc writes, an enum is the enum rdilc writes
(`crate::notes::Mood::Calm`).

### 4.2 The context

DIL keeps the runtime in globals the C++ reaches from anywhere. rdil keeps it in a
context, `rdil_ui::Cx`, which every call that touches the screen, the models, the timers
or the settings takes. In a native body it is `self.cx()`. In a `bind "..."` string and a
global's native function it is `cx`. In a callback the runtime calls, it is the first
argument:

```rust
rdil_core::timer::after(cx, 500.0, |cx| {
    crate::app::Status::set_text(cx, "saved".to_string());
});
```

**Read first, then call.** `self.cx()` borrows the component, so a value read from it has to
be taken before the call that passes the context, not inside its arguments:

```rust
let url = self.url().to_string();          // read
rdil_net::get(self.cx(), &url, |cx, r| {}); // then call
```

### 4.3 Reaching the screen later

A C++ lambda can keep `&s` (the screen) and write it from a callback. In Rust, a callback
keeps a handle instead, `self.me()`, and writes the screen through it. The write runs on
the next frame with the screen's native view, and does nothing if the screen is gone:

```dil
Fetch : Column {
    property string result: ""

    function load() native {
        // (Fetch is written later through self.me())
        let me = self.me();
        rdil_net::get(self.cx(), "https://example.com/n.json", move |cx, r| {
            let body = r.text();
            me.with(cx, move |s| s.set_result(body));
        });
    }

    Text { text: result }
}
```

A component whose native code names `me()` gets the handle type (`<Name>Me`).

### 4.4 Globals

A global's properties are read and written with the context:

| DIL | rdil |
|---|---|
| `ui::Ble::set_bpm(72)` | `crate::pulse::Ble::set_bpm(cx, 72)` |
| `ui::Ble::beats()` | `crate::pulse::Ble::beats(cx)` |
| `ui::Tracker::exported(path)` (a signal) | `crate::globals::Tracker::exported(cx, path)` |

The module is the `.dil` file the global is declared in.

### 4.5 The app's own models

DIL's `static dil::VecModel<ui::Row> rows;` returned from a function becomes a row model
in the context, reached through a thread-local slot:

```rust
use crate::app_ui::Row;
use rdil_ui::model::{AppModelSlot, ModelId, app_model};

thread_local! {
    static ROWS: AppModelSlot<Row> = const { std::cell::Cell::new(None) };
}

/// What the screen binds: `property model<Row> rows bind "(crate::store::rows(cx))"`.
pub fn rows(cx: &mut rdil_ui::Cx) -> Option<ModelId<Row>> {
    app_model(cx, &ROWS).id()
}

pub fn add(cx: &mut rdil_ui::Cx, title: &str) {
    app_model(cx, &ROWS).append(Row { title: title.to_string(), ..Row::default() });
}
```

`AppRows` has DIL's `VecModel` calls: `count`, `row`, `rows`, `assign`, `append`,
`insert`, `remove(at, n)`, `set`, `edit_row(i, fields, |r| ..)` (the change said for
those fields: `Row::F_title | Row::F_done`), `move_rows(from, to, n)` and `clear`.

### 4.6 State the C++ kept in statics

A C++ `static` or a namespace-scope global is a `thread_local!` in Rust, borrowed for one
statement at a time. The frame thread is the only one that touches the screen and its
models, so a thread-local is the same thing a DIL global was:

```rust
thread_local! {
    pub static STATE: std::cell::RefCell<State> = std::cell::RefCell::new(State::default());
}

STATE.with_borrow_mut(|s| s.frames += 1);
```

Keep each borrow short: do not call back into code that borrows the same state while you
hold it.

### 4.7 Threads

Work off the frame thread posts its result back, as `dil::post` does:

```rust
let poster = rdil_core::PostHost::posted(cx).poster();
std::thread::spawn(move || {
    let n = count_words(&path); // anything slow, off the frame thread
    poster.post(move |cx: &mut rdil_ui::Cx| crate::app::Stats::set_words(cx, n));
});
```

`rdil_core::worker::SerialWorker` is DIL's `SerialWorker`: one thread, jobs in order.

### 4.8 Errors and panics

A native body cannot throw. Return a value, or write an error property. A release build
aborts on a panic (D5). The `panic_messages` feature keeps readable messages in release,
as DIL's `DEMANGLER` does.

## 5. The runtime's calls, side by side

The crates mirror DIL's namespaces: `dil::net` is `rdil_net`, `dil::bt` is `rdil_bt`,
`dil::audio` is `rdil_audio`, `dil::sql` is `rdil_sql`. A function keeps its name. Most
take the context first, and a callback is handed the context first.

| DIL | rdil |
|---|---|
| `dil::after(ms, f)` | `rdil_core::timer::after(cx, ms as f64, \|cx\| ..)` -> `TimerHandle` |
| `dil::every(ms, f)` | `rdil_core::timer::every(cx, ms as f64, \|cx\| ..)` |
| `handle.cancel()` | `cx.timers().cancel(h)` (with `use rdil_core::timer::TimerHost`) |
| `dil::post(f)` | `poster.post(move \|cx\| ..)`, poster from `rdil_core::PostHost::posted(cx).poster()` |
| `dil::log_info(tag, "%d", n)` | `rdil_core::log::info(tag, &format!("{n}"))` (also `warning`, `error`, `debug`) |
| `dil::settings::get_string(k, d)` | `rdil_ui::settings::get_string(cx, k, d)` |
| `dil::settings::set_bool(k, v)` | `rdil_ui::settings::set_bool(cx, k, v)` |
| `dil::platform::files_dir()` | `rdil_ui::screen::platform::files_dir(cx)` |
| `dil::platform::share_text(t, title)` | `rdil_ui::screen::platform::share_text(cx, t, title)` |
| `dil::platform::share_file(rel, mime)` | `rdil_ui::screen::platform::share_file(cx, rel, mime, "")` |
| `dil::toast::show(text)` | `rdil_ui::toast::show(cx, text, 0)` |
| `dil::date_now()`, `dil::date_year(d)` | `rdil_text::date::now()`, `d.year()` (`month()` is 0..11, as DIL's) |
| `dil::i18n::tr(..)` | `rdil_text::i18n::tr(..)` |
| `dil::add_image_provider(name, f)` | `rdil_ui::pictures::add_image_provider(name, f)`, `f: fn(&str) -> Option<(Vec<u8>, i32, i32)>` |
| `dil::dyn::store()` | `rdil_ui::dynamic::store()` |
| `dil::net::get(url, f)` | `rdil_net::get(cx, url, \|cx, r\| ..)` |
| `dil::bt::Scan::start(o, found, stopped)` | `rdil_bt::start_scan(cx, o, Box::new(\|cx, a\| ..), Box::new(\|cx, why\| ..))` |
| `dil::bt::Gatt::connect(addr, o, ev)` | `rdil_bt::connect_gatt(cx, addr, o, ev)` -> `Rc<dyn Gatt>` |
| `dil::audio::mixer::play(v, gain, done)` | `rdil_audio::mixer::play(Box::new(v), gain, Some(Box::new(..)))` |
| `qry::Notes::Add().set_title(t).run()` | `crate::qry::Notes::Add::new().set_title(t).run(db)` |
| `qry::notesdb::open(path)` | `crate::qry::notesdb::open(path, rdil_sql::Options::default())` |

Strings are UTF-8 in both. A C++ `std::string` of bytes is a `Vec<u8>` in Rust (a
Bluetooth value, a file's contents). `printf` formats become `format!` strings. When the
exact digits matter (a calculator's `%g`), write the C rule out: Rust's `{}` prints the
shortest round-trip form, not C's six significant digits.

## 6. Opt-in modules: features

DIL's `dil_app()` switches are features of the `rdil` crate, named after the keywords in
lower case: `sql`, `regex`, `regex_unicode`, `pdfium`, `notifications`,
`background_work`, `downloads`, `push`, `alarms`, `dynamic`, `bluetooth`, `audio`,
`system_tray`, `taskbar_progress`, `image_webp`, `image_avif`, `image_heic`, `camera`,
`share`, `ocr`, `video`, `accessibility` and the rest. DIL's `DEMANGLER` has no work to do
in rdil (no C++ exceptions are carried); a release build's panic message, file and line
are in the log anyway.

```toml
[features]
default = ["accessibility", "sql", "regex"]
accessibility = ["rdil/accessibility"]
sql = ["rdil/sql"]
regex = ["rdil/regex"]
```

An app without a feature links none of its code, as in DIL. The values that are not
switches go in build.rs's `Options` or in `[package.metadata.rdil]` (section 2).

## 7. Building and running

From the repository's root:

| DIL | rdil |
|---|---|
| `.\build.ps1 samples\notes` (APK) | `.\build.ps1 samples\notes` |
| `.\build.ps1 samples\notes -Platform windows` | `.\build.ps1 samples\notes -Platform windows` |
| `./build.sh` (Linux, macOS) | `./build.sh` |
| `.\build.ps1 -Project D:\work\app` | `.\build.ps1 -Project D:\work\app` |
| `-Variant pro`, `-Variant all` | the same |
| `-Debug`, `-Install`, `-Serial`, `-Armv7`, `-Aab` | the same |
| `.\tools\preview.ps1` (DIL's preview) | `.\tools\preview.ps1 -App samples\notes` |

The outputs are where DIL puts them: `out\<app>.apk`, `out\<app>-win64\<id>.exe`. An
Android build needs no Gradle: cargo with the NDK's clang, aapt2, zipalign and apksigner.
`deploy.bat` and `deploy.sh` install a built app.

A plain `cargo build` in the app's folder also works for a desktop debug build once the
app's cargo configuration points at an rdil tree (`.\build.ps1` writes it).

## 8. Tests

DIL Test is rdil Test (`rdil-test`), with the same names in Rust's form:

| DIL Test | rdil Test |
|---|---|
| `DIL_TEST(Suite, name) { .. }` | `rdil_test!(Suite, name, { .. });` |
| `DIL_TEST_F(Fixture, name) { .. }` | `rdil_test_f!(Fixture, name, \|f\| { .. });` |
| `DIL_TEST_ROWS(..)` | `rdil_test_rows!(..)` |
| `DIL_BENCH(..)` | `rdil_bench!(..)` |
| `COMPARE(a, b)`, `VERIFY(x)` | `compare!(a, b)`, `verify!(x)` |
| `EXPECT_COMPARE(a, b)` | `expect_compare!(a, b)` |
| `struct F : dil::test::Fixture` | `#[derive(Default)] struct F; impl rdil_test::Fixture for F { fn init(&mut self) {..} }` |
| `dil::test::Screen<ui::Card> s;` | `let mut s: Screen<card::Card> = Screen::new();` |
| `s->set_name("x")` | `s.call_with(\|k, cx, c\| k.set_name(cx, c, "x".into()))` |
| `s->name()` | `s.name()` |
| `s.tap("#save")`, `s.settle()` | `s.tap("#save")`, `s.settle(2000)` |
| a TestCase in a `.dil` | the same file, compiled with the screen (`hooks: true`) |

A test program is a Cargo test target with `harness = false` that ends with
`rdil_test_main!();`:

```toml
[[test]]
name = "store_test"
path = "store_test.rs"
harness = false
```

```rust
use rdil_test::{compare, rdil_test, rdil_test_main, verify};

rdil_test!(Store, starts_empty, {
    compare!(my_app::store::count(), 0);
});

rdil_test_main!();
```

Run them with `cargo test --manifest-path <app>/tests/Cargo.toml`. The samples
`testingguide`, `btguide`, `habits` and `animationguide` have suites to copy.
[TESTING.md](TESTING.md) is the whole guide.

## 9. Tools

| DIL | rdil |
|---|---|
| `dilc` | `rdilc` (rdilc): the same checks and errors |
| `dilc --format`, `--lint` | `rdilc --format`, `rdilc --lint` |
| `dilc --lsp` and the Zed extension | `rdilc --lsp` and `zed` |
| the debugger (DAP) | `debugger`: `rdil-dap` and `rdbg`, with the `.dil` lines in the binary |
| `tools\size-report.ps1` | `tools\size-report.ps1` |
| The DIL converter | none: convert to DIL first, then use dil2rdil |
| the preview | `tools\preview.ps1` (hot reload, the layout editor) |

## 10. Versions

rdil's version follows DIL's (`rdil_version.txt` mirrors `dil/dil_version.h`), and
an app picks one in its `Manifest.json` with the same selectors:

```json
{ "id": "com.example.notes", "name": "Notes", "rdil": "1.0" }
```

`rdil-install.ps1` (or `rdil-install.sh`) installs a version under `RDIL_HOME`
(`list`, `install`, `use`, `remove`), and `build.ps1` resolves the app's selector, installs
what is missing and patches the app's crates to that tree. `"rdil": "local"`, or
`-LocalRdil`, builds against the working tree. [../RDIL_VERSIONS.md](../RDIL_VERSIONS.md)
has the rules.

## 11. Converting an app: dil2rdil

`dil2rdil` converts a DIL app folder into an rdil app folder: the Cargo project, the
`.dil` files with their native bodies in Rust, and the app's C++ in Rust as far as it can
go.

```powershell
dil2rdil\fetch-libclang.ps1                       # once
cargo run -p dil2rdil -- samples\notes D:\work\notes-rdil
build.ps1 -Project D:\work\notes-rdil -Platform windows
```

It reads the C++ with libclang and translates what has a counterpart in rdil. What it cannot
translate stays as a `rdil::todo_cxx!("...")` with the C++ above it as a comment, and
`dil2rdil-report.md` lists each one. A `todo_cxx!` compiles in a debug build and refuses a
release build, so a converted app runs at once and cannot ship half-converted.

What typically needs a person:

- classes the screen holds by reference (`Parser(const Tokens&)`), and anything else
  whose ownership C++ leaves implicit: write a struct with a lifetime, or share it with
  `Rc`;
- a callback that captures `this` and outlives the call: an `Rc` of the object with each
  callback holding a `Weak` (see `samples/btguide/src/pulse_link.rs`), or `self.me()`
  for the screen;
- C's formatting where the digits matter (`%g`, `%e`);
- platform calls DIL makes through its own headers that rdil names differently (section 5).

Each sample in `samples` keeps `dil2rdil.diff`, the difference between dil2rdil's
output and the finished sample. It is a record of what a person changed, and a test
fails when the converter's output changes (`python tests/dil2rdil/sample_diffs.py`).
