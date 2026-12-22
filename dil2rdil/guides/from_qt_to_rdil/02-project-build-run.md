# 2. A project: build, run, preview

## The smallest app

Qt's `main.cpp` creates a `QGuiApplication`, a `QQmlApplicationEngine` and loads
a `qrc:/main.qml`. rdil's `main.rs` is:

```rust
include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));      // the .dil files, compiled by rdilc
include!(concat!(env!("OUT_DIR"), "/dil_host_app.rs")); // the platform's host

fn main() -> std::process::ExitCode {
    dil_start(|app| app.run::<blank::Blank>()) // builds the screen; returns when the window is closed
}
```

`main` is the same on every platform: on Android the host's `ANativeActivity_onCreate`
calls it on the activity's frame thread (`android.rs` includes `main.rs`), on the desktop
it is the program's entry.

The `app` handed to the closure owns what `QGuiApplication` + the platform plugin + the
Quick window own in Qt: the surface, the render-on-demand loop, the lifecycle, input,
configuration changes and the debug switches (Direct3D 11 on Windows, OpenGL ES on Android,
OpenGL or Vulkan on Linux, Metal on macOS). The screen is a type argument (not an object
you make) because *when* it is built matters: building it reads back `persist property`
values, and that needs the settings store the host opens before it calls the closure.

Where app Rust goes:

```rust
fn main() -> std::process::ExitCode {
    dil_start(|app| {
        rdil_ui::pictures::add_image_provider("swatch", swatch); // once-only work: platform is live, no screen yet
        app.run_with::<main_screen::MainScreen>(|_cx| {
            app::STATE.with_borrow_mut(|s| s.frames += 1);         // per-frame work, only on frames that are drawn
        })
    })
}
```

| Qt | rdil |
| --- | --- |
| `QGuiApplication::instance()` | the `app` of `dil_start` (`scale()`, `request_frame()`, `quit()`, `with_cx(..)`) |
| `engine.rootContext()->setContextProperty(...)` | a `global` in a `.dil`, or `bind "..."` on a property (chapter 8) |
| `qmlRegisterType<T>()` | `native element` / `native object` / `native type` declarations (chapter 8) |
| `QQuickWindow::update()` / `requestUpdate()` | `app.request_frame()`, or `rdil::host::request_frame_from_anywhere()` from any thread |
| `QTimer::singleShot(0, ...)` | `rdil_core::timer::after(cx, 0.0, ..)`, or a poster from another thread |

## Cargo

There is **no root project** — each app is a folder with its own `Cargo.toml` (its own
workspace) and a `build.rs` that runs rdilc:

```toml
[package]
name = "blank"
version = "1.0.0"
edition = "2024"
publish = false

[workspace]

[[bin]]
name = "blank"
path = "main.rs"

[[example]]                     # the same app as Android's libmain.so
name = "main"
path = "android.rs"
crate-type = ["cdylib"]
required-features = ["android"]

[features]
default = []
android = []

[dependencies]
rdil = "1"
rdil-ui = "1"
rdil-core = "1"
rdil-render = "1"

[build-dependencies]
rdilc = "1"
```

```rust
// build.rs
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["blank.dil"], &rdilc::build::Options::default());
    rdilc::build::windows_app();   // the exe's manifest, version resource, link arguments
    rdilc::build::android_app();   // what the APK needs
    rdilc::build::linux_app();
    rdilc::build::macos_app();
}
```

`rdilc::build::app()` replaces `qt_add_executable` + `qt_add_qml_module` +
`androiddeployqt` + the deployment JSON. It runs rdilc on every `.dil` and on every control
they reach, writes the modules into the build's output folder, and the platform functions
write what each platform's package needs. The preview uses the same files.

The settings you will use, with the Qt thing they replace:

| rdil | what it is | Qt equivalent |
| --- | --- | --- |
| `mod x;` in `main.rs` | the app's own Rust | `target_sources` |
| `app(&[...])` | the `.dil` files | `qt_add_qml_module(... QML_FILES ...)` |
| `Options { style }` | `material` (default), `simple`, `material2`, `fluent`, `cupertino`, `materialyou` | `QT_QUICK_CONTROLS_STYLE` |
| `Options { qml_colors }` | read `"#aarrggbb"` as QML does | — (see below) |
| `Options { max_layout_passes }` | how many layout passes a component may need (3) | — |
| `[package.metadata.rdil] assets` | folders packed into the app whole | `.qrc` for run-time-named files |
| `[package.metadata.rdil] icons` | folders of `.svg` compiled to paths | `.qrc` of icons |
| `[package.metadata.rdil] fonts` | TTF/OTF registered before the first frame | `QFontDatabase::addApplicationFont` |
| `Options { requests }` | `.req` files (chapter 10) | — |
| `Options { queries }` | `.qry` files (chapter 11) | — |
| the `sql`, `pdfium`, `regex` features | opt in to SQLite / PDFium / the run-time regex engine | `QT += sql pdf` |
| the `file_provider`, `result_activity` features | tiny dex classes for sharing files / the picker | Qt's Java glue |
| the `bluetooth`, `system_toast` features | `rdil::bt`'s / `SystemToast`'s Android side | `QT += bluetooth`, Qt's Java glue |
| `[dependencies]` | another crate of your own, or a C library through a `-sys` crate of yours | `add_subdirectory`, `target_link_libraries` |

A real, large example: `samples/demo` (and every converted app's `Cargo.toml`).

### `.qrc` → nothing, mostly

rdil has no resource system to register. A picture named by a **literal**
`source: "images/dot.png"` is read by rdilc at build time, embedded, and packed with the
app. Names built at run time (`"icons/{name}.svg"`) need the build told where to look
(`assets`, `icons`). Fonts go through `fonts`. There is no `qrc:/` prefix.

### Colours: the alpha trap

CSS puts alpha last (`#rrggbbaa`); QML puts it first (`#aarrggbb`). rdil's own controls
use CSS order. A port whose QML writes `"#80ffffff"` for semi-transparent white says
`qml_colors: true` in `build.rs`'s `Options` (DIL's `COLORS qml`), which switches the app's
own files (never the shipped controls) to QML's order.

## Manifest

The `AndroidManifest.xml` is the app's own; rdil never rewrites it. `build.ps1` reads the
package, label and permissions from it. Notes:

- An rdil app uses `NativeActivity` with `android:hasCode="false"` unless you ask
  for a dex feature (`file_provider`, `result_activity`, Bluetooth).
- List `orientation|screenSize|...|uiMode|fontScale|density...` in
  `configChanges`, so rotation, dark mode and font-size changes reach the screen
  without restarting the activity.
- Permissions are the usual ones (`INTERNET`, `ACCESS_NETWORK_STATE`,
  `VIBRATE`, Bluetooth). Runtime requests: `Platform.requestPermission(...)`.
- Versions: `version_name` / `version_code` in `[package.metadata.rdil]`.

The desktop platforms read `WindowsManifest.json`, `LinuxManifest.json` and
`MacManifest.json` beside it: the app's id, name and window sizes.

## Build, install, preview

rdil's scripts wrap cargo, the NDK and the Android SDK tools (no Gradle, no
`androiddeployqt`):

```powershell
.\build.ps1 samples\blank                    # -> out\blank.apk
.\build.ps1 samples\blank -Install           # + adb install
.\build.ps1 samples\blank -Platform windows  # -> out\blank-win64\
.\build.ps1 -Project D:\work\myapp -Install

.\tools\preview.ps1 -App samples\blank       # the same app on the desktop
```

Cargo's target folder holds the builds; the generated modules land in the build script's
output folder (`target\...\build\<app>-*\out\`). To read what the compiler emitted for one
file:

```
rdilc main_screen.dil --emit-rust scratch\main_screen.rs
```

The dependency chain is what you would hope:

```
edit rdilc's sources  ->  rdilc rebuilds  ->  every .dil regenerates  ->  app relinks
edit an app's *.dil   ->  the build script runs again                 ->  app relinks
```

## The preview replaces `qmlscene` — and goes further

`.\tools\preview.ps1` runs a screen in a window laid out for a *simulated phone*: the
same generated Rust, the same runtime and the same font the device uses. So what it draws
is what the phone draws.

- Pick a component or device preset (`--list`, `--device`), rotate (`--landscape`), zoom
  (`--zoom 0.4`).
- **Hot reload**: save a `.dil`, the preview's shell rebuilds the world (a DLL) and swaps
  it in, keeping every settable property and the scroll offsets. A compile error shows
  over the last good screen.
- An **inspector** in the side panel (the screen's properties, editable, the globals, and
  the element you pick), and a **layout editor** (`--edit-layout`).
- `--shot file.bmp` for screenshots, `--tap x,y`, `--swipe ...` for scripted input,
  `--dark`, `--font-scale`, `--settings file` (persist between runs).
- `Screen.*` is the *simulated device*, not your monitor.
- The network is the desktop's own (WinHTTP on Windows), so a screen that fetches
  previews with real data; Bluetooth is the desktop's.

Because your `native { }` blocks and Rust back end compile into the preview too, a screen
that calls your Rust previews with real logic — often the fastest way to develop.

## Multi-file apps

```dil fragment
import "stat_card.dil"          // path relative to the importing file

MainScreen : VerticalLayout {
    StatCard { label: "taps"; value: "{taps}" }
}
```

- An import brings the file's components, enums, structs and globals.
- Every `.dil` must *still* be listed in `build.rs` — the import tells rdilc what a
  component costs; the component is compiled by its own run.
- A component can hold another only if it is imported or declared **earlier** in
  the same file. (This also rules out cycles.)
- A component the app declares or imports **wins** over a shipped control of the
  same name; the shipped one is then left out of the build.
