# rdil — Declarative Interface Library for Rust

rdil is a cross-platform UI framework for Rust. You write screens in `.dil`, a small
declarative language, and rdil's compiler turns them into plain Rust when the app is built.
The same app folder builds a native app for **Android, Windows, Linux and macOS**.

- **Compiled, not interpreted.** Bindings, layouts, states and animations become Rust.
  No interpreter, virtual machine or web view ships with the app.
- **Its own renderer.** rdil draws every control itself, on OpenGL ES, Direct3D 11, OpenGL,
  Vulkan or Metal, in the style you choose.
- **Nothing from crates.io.** The platform calls are rdil's own, and the few third-party
  sources it needs are in the repository or downloaded by the features that use them.
- **Small.** Each module is a Cargo feature, and an app links only what it uses.
- **Idle means idle.** A frame is drawn when something on the screen changes. An idle
  screen draws nothing.

| `material` | `fluent` | `cupertino` |
| --- | --- | --- |
| ![Buttons in the material style](docs/controls/images/buttons-material.png) | ![Buttons in the fluent style](docs/controls/images/buttons-fluent.png) | ![Buttons in the cupertino style](docs/controls/images/buttons-cupertino.png) |

rdil is the Rust sibling of **DIL**, which has the same language and controls for apps
written in C++. You don't need DIL to use rdil. If you know it, start with
[From DIL to rdil](docs/FROM_DIL_TO_RDIL.md).

## A first look

```dil
Counter : Item {
    id: app

    property int taps: 0

    ApplicationWindow {
        anchors.fill: parent

        header: ToolBar {
            Label { stretch: 1; text: "Counter" }
        }

        Button {
            anchors.centerIn: parent
            highlighted: true
            text: app.taps == 0 ? "Tap me" : "Tapped {app.taps} times"
            onClicked: { app.taps += 1 }
        }
    }
}
```

The Rust that runs it is the same on every platform:

```rust
// main.rs
include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));
include!(concat!(env!("OUT_DIR"), "/dil_host_app.rs"));

fn main() -> std::process::ExitCode {
    dil_start(|app| app.run::<counter::Counter>())
}
```

The build script compiles the `.dil` files:

```rust
// build.rs
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["counter.dil"], &rdilc::build::Options::default());
    rdilc::build::windows_app();
    rdilc::build::android_app();
    rdilc::build::linux_app();
    rdilc::build::macos_app();
}
```

`rdilc`, the compiler, works out what each binding depends on ahead of time. Writing a
property marks what it affects with one bitmask, and only that is computed again.

## Platforms

| | Android | Windows | Linux | macOS |
| --- | --- | --- | --- | --- |
| runs on | 7.0 (API 24) or later | 10 and 11, x64 | glibc 2.31 or later, x86_64 and aarch64 | 12 or later, Intel and Apple silicon |
| draws with | OpenGL ES 3 | Direct3D 11; OpenGL optional | OpenGL or OpenGL ES; Vulkan optional | Metal, else OpenGL |
| window | `NativeActivity` | Win32 | Wayland, else X11 | AppKit |
| you get | `.apk`, `.aab` | a folder with the `.exe` | a folder and an `.AppImage` | a universal `.app`, zipped |
| built on | Windows, Linux, macOS | Windows | Linux | macOS |
| state | runs on phones | tested | works; some desktop services need more testing | works; parts need more testing |

**iOS is not supported yet**: DIL has an iOS host, and rdil's is still to be written. Not
every service exists on every platform either: Windows and Linux have no push messages, for
example. [Targets](docs/TARGETS.md) explains how the platforms differ.

## Getting started

**1. Set up the machine.** One script installs what the builds need, including Rust. Add
`-DryRun` or `--dry-run` to see what it would do first.

| | |
| --- | --- |
| Windows | `.\install-deps-windows.ps1` |
| Linux (Debian, Ubuntu) | `./install-deps-linux.sh` |
| macOS (with Homebrew) | `./install-deps-macos.sh` |

rdil is built with a pinned nightly Rust, named in
[`rust-toolchain.toml`](rust-toolchain.toml), which rustup installs by itself. Release builds
need a nightly because they rebuild the standard library to make it smaller. To install
everything by hand, see [Setting up a build machine](docs/BUILD_ENVIRONMENT.md).

**2. Build and run a sample.** An app is always named by its folder.

On Windows, in PowerShell:

```powershell
.\build.ps1 samples\demo -Platform windows -Run     # a Windows program
.\build.ps1 samples\demo -Install                   # an APK, installed on the attached phone
```

On Linux and macOS:

```sh
./build.sh --platform linux --run samples/demo      # on Linux
./build.sh --platform macos --run samples/demo      # on a Mac
./build.sh --install samples/demo                   # an APK, installed on the attached phone
```

Android is the default platform, and results go to `out/`. `./build.sh --help` lists every
option, and so does `Get-Help .\build.ps1 -Detailed`.

**3. Try the desktop preview.** It shows an app's screens in a simulated phone on your
desktop and reloads them when you save a `.dil`.

```powershell
.\tools\preview.ps1 -App samples\demo               # Windows
```

```sh
tools/preview.sh --app samples/demo                 # Linux and macOS
```

## Your own app

The `rdil` command-line tool writes one, with a build script of its own for each platform. Build
the tool once, then create the app in any folder:

```powershell
.\update-rdil-cli.ps1                                # Windows; ./update-rdil-cli.sh on Linux and macOS
.\rdil.exe --create ..\myapp                         # --add-db for one with a database
..\myapp\build.ps1 -Platform windows -Run
```

`--from-skeleton` starts from a fuller app, [`samples/appskeleton`](samples/appskeleton), or from a
copy of one of yours. The tool also lists and installs rdil versions; [its page](tools/rdil-cli/README.md)
has the rest. By hand, copy [`templates/app`](templates/app), rename `blank.dil`, the component inside
it, and the name and id in each platform's manifest, and build it with this repository's `build.ps1`.

[Creating an app](docs/CREATING_AN_APP.md) goes from there to a finished app, one step at a
time. Two things to know about an app outside this repository:

- **Plain `cargo build` needs a config first.** rdil's crates are not on crates.io, so the
  build scripts tell Cargo where they are. To use Cargo or rust-analyzer directly in the
  app's folder, run `.\tools\cargo-config.ps1 ..\myapp` (or `tools/cargo-config.sh ../myapp`)
  once.
- **It can name its rdil version.** Write `"rdil": "1.0"`, for example, in the app's
  `Manifest.json`. A version is a git tag of this repository, installed the first time a
  build asks for it; see [rdil versions](RDIL_VERSIONS.md).

[`dil2rdil`](dil2rdil/README.md) converts an existing DIL app, including much of its C++, and
reports what is left to do by hand.

## What is in it

**Interface**

- Controls: buttons, text editing, sliders, pickers, dialogs, menus, navigation, lists,
  tables and more, in [eight styles](docs/controls/01-styles-and-theme.md): `material` (the
  default), `material2`, `materialp`, `materialyou`, `fluent`, `cupertino`, `neu` and `simple`
- Shapes, a canvas, layers, effects and shaders; animations, springs, states and gestures
- Models and views that create only the rows on screen
- Right-to-left text, shaping, emoji, hyphenation, translations and locale-aware dates
- Screen readers: TalkBack on Android, UI Automation on Windows, VoiceOver on macOS,
  AT-SPI (Orca) on Linux
- Several windows, menus and a system tray icon on the desktop

**Modules**, each a feature of the `rdil` crate unless noted

| feature | |
| --- | --- |
| `net` | HTTP, WebSocket, TCP and UDP. A `.req` file declares requests, and the compiler checks them |
| `sql` | SQLite. A `.qry` file declares queries, and the compiler checks them |
| `xml`, `zip` | reading XML; reading and writing ZIP archives. JSON is the `rdil-json` crate |
| `doc`, `pdfium` | HTML and CSS laid out in pages; PDF through PDFium |
| `audio`, `video` | playing, recording, mixing and encoding sound; playing video |
| `bluetooth` | Bluetooth Low Energy, and Classic serial where the platform allows it |
| `notifications`, `background_work`, `push`, `alarms` | notifications, background work, push messages and alarms |
| `crypto`, `secret` | hashing, encryption, and secrets sealed by the platform's keystore |
| `media_library`, `file_tools`, `process`, `system_tray` | the photo library, file tools, other programs, the system tray |
| `dynamic` | screens built at run time from JSON documents, for layouts a server sends |

The full list is in [`crates/rdil/Cargo.toml`](crates/rdil/Cargo.toml). Availability differs
by platform; the [reference](docs/REFERENCE.md) says where each module works. Unit tests,
screen tests and picture comparisons are in the `rdil-test` crate.

**Tools**

- `rdilc` also formats, lints and serves editors (`--format`, `--lint`, `--lsp`)
- [`rdbg` and `rdil-dap`](debugger/README.md), a debugger that steps through `.dil` files
- A [Zed extension](zed/README.md) with highlighting, completion and diagnostics
- `tools/size-report.ps1`, which shows where an app's bytes went

## How it compares with DIL

The two share a language, controls, version numbers and most modules. rdil's apps are
somewhat larger and spend more time per frame than DIL's. The measurements are in
[SIZES.md](SIZES.md) and [PERF.md](PERF.md), and
["What rdil does not have yet"](docs/REFERENCE.md#what-rdil-does-not-have-yet) lists the
main gaps.

## Documentation

| | |
| --- | --- |
| [rdil for beginners](docs/beginners/README.md) | short guides, one per topic, that assume no rdil and little programming |
| [Creating an app](docs/CREATING_AN_APP.md) | from an empty folder to a tested, translated app |
| [Controls](docs/controls/README.md) | every control and its options, with pictures in every style |
| [From DIL to rdil](docs/FROM_DIL_TO_RDIL.md) | the Rust an app needs, and where it meets rdil |
| [All the guides](docs/README.md) | state, graphics, animation, accessibility, testing, performance, release and more |
| [The reference](docs/REFERENCE.md) | the whole language, every element and every module |

## Samples

| | |
| --- | --- |
| [`blank`](samples/blank) | the smallest app |
| [`demo`](samples/demo) | a tour of the language and the controls |
| [`notes`](samples/notes) | a small notes app |
| [`appskeleton`](samples/appskeleton) | what `rdil --create --from-skeleton` copies: settings, themes, a database |
| [`habits`](samples/habits) | the app that Creating an app builds |
| [`controlsgallery`](samples/controlsgallery) | every control, in every style |
| [`fetch`](samples/fetch), [`api`](samples/api) | networking from Rust, and with `.req` files |
| [`sql`](samples/sql), [`qry`](samples/qry) | SQLite from Rust, and with `.qry` files |
| [`dashboard`](samples/dashboard) | screens built from JSON |
| [`targetsguide`](samples/targetsguide) | one app that uses what each platform offers |

There are more in [`samples/`](samples).

## The repository

```
crates/              the runtime, the renderer, the platform hosts and the modules
crates/rdil/         the crate an app depends on; its features turn modules on
rdilc/               the compiler, which an app's build script calls
controls/            the controls, written in .dil: common/ and a folder per style
preview/, debugger/  the desktop preview and the debugger
dil2rdil/            the converter from DIL apps
docs/                the guides and the reference
samples/, templates/ example apps, and the template for a new one
tests/               the test suites
tools/               the preview script, platform build scripts, checks
zed/                 the Zed extension and the tree-sitter grammars
build.ps1, build.sh  build an app (build.bat for cmd)
deploy.bat, .sh      build an app, install it on a phone and start it
```

To run the tests, use `.\tests\rdil-test.ps1` on Windows and `tests/rdil-test.sh` on Linux
and macOS. [DECISIONS.md](DECISIONS.md) records why rdil is built the way it is, and
[UNSAFE_LEDGER.md](UNSAFE_LEDGER.md) accounts for its `unsafe` code.

## Licence

rdil is released under the [MIT License](LICENSE): use it in any app, open or closed, and
change it as you like. Keep its copyright and licence notice with what you ship, for example
on the app's licences screen.

The third-party code and data that rdil carries or downloads keep their own licences.
[`third_party/NOTICE`](third_party/NOTICE) lists them, with what an app that uses each one
has to ship. Most ask only for their notice. These ask for more, as the notice explains:

- shine, the MP3 encoder (LGPL 2.0)
- FFmpeg, for video (LGPL 2.1, used as shared libraries)
- the Public Suffix List (MPL 2.0)
- the Hungarian and Latvian hyphenation patterns (MPL, LGPL or GPL)

The Zed extension and the grammars in `zed/` are also MIT, under their own manifests.
