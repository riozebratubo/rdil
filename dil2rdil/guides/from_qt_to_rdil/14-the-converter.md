# 14. The converters: `qt2dil`, then `dil2rdil`

rdil has no converter from Qt of its own. The path from a Qt app to an rdil app is two
steps, each a tool:

1. **`qt2dil`** (DIL's, `dil\convert\dev` in the DIL tree) reads the Qt 6 / CMake / QML
   project and writes a **DIL** project: `.dil` files, CMake, and the app's C++ rewritten
   off Qt. Everything below this section until "Then: `dil2rdil`" is DIL's own
   description of it, so its paths, file names and commands are DIL's: C++, CMake, `dilc`.
2. **`dil2rdil`** (rdil's, `dil2rdil`) reads that DIL project and writes the **rdil**
   project: a Cargo crate, the same `.dil` files with their native bodies in Rust, and the
   C++ in Rust as far as it can go.

Work the first tool's TODO list in the DIL project (it builds and previews there, with
DIL), then convert. A TODO left in the DIL project's C++ comes across as a
`rdil::todo_cxx!` of its own.

## `qt2dil`

Chapter 13 describes the loop the five hand ports followed. `qt2dil` is that loop made repeatable: it
reads a Qt 6 / CMake / QML project, writes a DIL project next to it, and tells you precisely what it could
not do. It is a tool for the *mechanical majority* of a port. It does not make an arbitrary Qt app build
untouched, and it never builds or runs the Qt app it reads (so `an app's files`-class projects are safe
inputs).

```
qt2dil <qt-project-dir> <out-dir>
       --cpp rewrite|report      default rewrite (report: copy the C++ as written and only audit it)
       --style <name>            the style written into the skeleton, default material2 (with COLORS qml)
       --report md,json          default both
       --controls <dir>          where DIL's controls live (default: the ones this build came from)
       --dil-root <dir>          the dil/ tree the generated CMakeLists.txt includes
       --no-gate                 skip the must-compile gate (debugging the converter)
       --dump-surface            print the C++ class surfaces it read, and stop
       --list-rules              print the QML transform catalog (name, tier, what it does)
       --quiet                   print only the summary line
       -v, --verbose             name each file as the gate takes it
       --help                    the usage text
```

Build it with `dil\convert\dev\build-qt2dil.ps1` (it comes out as `build\qt2dil\bin\qt2dil.exe`, with a
`dilc` linked from the same `dilc_core` library in `build\qt2dil\Release\`). The output directory must not be
inside the Qt project.
Convention: converted apps go to `autoconv\<name>-auto\` — not `samples\` or `out\`, nor a hand
port's folder — and the leaf name ends in `-auto` so `build\<abi>-<leaf>` never meets a hand
port's build directory.

## What comes out

```
<out>/
  CMakeLists.txt, main.cpp, AndroidManifest.xml, Windows/Linux/MacManifest.json, res/   the skeleton
  ui/*.dil              one file per QML file (a singleton is a `global`), plus globals.dil (the C++ the QML reaches)
  ui/<assets>           pictures and fonts the QML names, copied beside the .dil
  src/, ...             the app's C++, rewritten, at the paths it had
  src/qt2dil_compat.h   the Qt vocabulary the C++ still uses, as plain C++ (generated; same for every app)
  src/qt2dil_bridge.*   the glue that publishes C++ values into the globals
  src/qt2dil_models.h   row containers for list models (when there were any)
  i18n/<lang>.po        from the .ts files, and <lang>.catalog.cpp from `dilc --compile-catalog`
  CONVERSION.md         the report for people
  conversion.json       the same, for tools
```

**The contract.** Every `.dil` that is written has been through dilc's own loader, parser and sema, in
the converter's process (the gate, `qt2dil_qml.cpp`). Anything dilc refuses is replaced by a marker:

```
// TODO(qt2dil:17): 'Connections' needs `target:` naming an element or a global by its name
// | Connections { target: Qt.application ... }
```

— the original, commented out, under a number that is the same in `CONVERSION.md`. So the converted
screens preview at once; the remaining work *is* the TODO list.

## The three tiers

| tier | what | fate |
| --- | --- | --- |
| A | the skeleton, assets, QML inside DIL's parity envelope, `.ts` → `.po`, the bridge declarations | converted, compiles, no flag |
| B | C++ bodies, `property var` typing, singleton functions, list models, StackView pages | converted best effort; every doubtful site is numbered |
| C | Qt modules DIL does not have (video, WebEngine, 3D, Charts...), chapter 13's "not there", DIL gaps | placeholder + report entry |

## Reading `CONVERSION.md`

* **Summary** — elements and members converted untouched, TODO and flag counts.
* **Files** — per file: elements and members through, *structure* (the element sequence of the `.qml` against
  the `.dil`'s, 1.00 = the same), TODOs.
* **TODOs** — numbered, with the source line and the original text. A TODO whose message starts *uses what
  TODO(qt2dil:N) removed* is a **cascade**: fix N and it goes.
* **DIL gaps (parity candidates)** — grouped and counted: an element or property DIL lacks. The parity work
  rule stands: fix these in DIL, not with workarounds in the app.
* **Qt modules** — what `find_package(Qt6 COMPONENTS ...)` asked for and what DIL has.
* **Notes** — renames, advisories (`sourceSize`, `ICONS`, icon fonts).
* **C++ rewrite log** — what the rewriter changed in each C++ file.

## The QML rules

Rules are text edits against the original file (so comments, order and formatting survive). Each has a case in
`dil/convert/dev/cases/` (see below).

| rule | tier | what it does | case |
| --- | --- | --- | --- |
| imports | A | `import QtQuick...` and `pragma` lines go | rule-imports-file-as-type |
| file-as-type | A | `Foo.qml`'s root becomes `Foo : Root`; a singleton is `global Foo` | rule-imports-file-as-type, rule-singleton |
| references | A | other files' types are imported; a component that took a built-in's name is renamed | rule-builtin-collision |
| brace-escape | A | a `{` in a string is `\{` | rule-brace-escape |
| assets | A | literal picture/font paths are copied beside the .dil and respelled; run-time-named ones go to `ICONS` | rule-assets, icons-dynamic |
| glyphs, image-sourcesize | A | icon-font strings and delegate images without `sourceSize` are noted | icons-dynamic |
| font-weight | A | `Font.DemiBold` → `600` | rule-font-weight |
| overlay | A | `parent: Overlay.overlay` goes; `Overlay.overlay.width` is `Screen.width` | rule-overlay |
| binding-element | A | `Binding { target; property: "x"; value }` → `Binding { on: target.x; value }` | rule-binding-element |
| create-component | A | `Qt.createComponent("X.qml").createObject(p, {...})` → `X.create(p, {...})` | rule-create-component |
| audio-output | A | `audioOutput: AudioOutput { volume; muted }` is folded into the MediaPlayer (other AudioOutput properties are noted: DIL plays to the default device) | rule-audio-output |
| bridge-install | A | the root installs the C++ bridge (the preview never runs `main`) | bridge-context-property |
| singleton | B | a QtObject singleton's `id:` goes; its functions become native stubs with a TODO carrying the JavaScript | rule-singleton |
| singleton-window | B | `property Window window` (the Screen's size is the window's) | rule-singleton-window |
| global-assigned | B | a singleton property assigned elsewhere loses its binding (TODO says what it was) | rule-global-assigned |
| var-typing | B | `property var` takes the type of its value; object literals get a struct | rule-var-typing |
| param-typing | B | a function its file never calls is typed from the calls elsewhere | rule-param-typing |
| binding-conversion | B | a string given to a number is `parseInt(...)`/`parseFloat(...)`, as QML converted | rule-binding-conversion |
| struct-literal | B | `[ {a: 1}, ... ]` as a value gets a struct and each literal its name | rule-struct-literal |
| stackview | B | `initialItem: Page {}` is a child; `push("X.qml")` pushes an instance written in the stack; a page's `stack.pop()` is a signal | rule-stackview |

Names that collide with DIL's own (`Row`, `Item`, a control) are renamed `AppRow`...; a context property
whose name is also an `id` somewhere in the QML (or in a shipped control) is renamed (`t` → `T`) and the
QML that uses it is respelled.

## The C++ side

**Surface.** A moc-grade parser (`qt2dil_cxx.cpp`: no preprocessor, no C++ front end) reads classes
(`Q_OBJECT`, `Q_PROPERTY`, signals, slots, `Q_INVOKABLE`, `Q_ENUM`, `QML_ELEMENT`) and the registrations in
`main` (`setContextProperty`, `qmlRegisterType/Singleton`). `qt2dil <qt-project-dir> <out-dir> --dump-surface`
prints what it read and writes nothing (both directories are still required; the output one is created empty).

**Bridge** (`ui/globals.dil` + `src/qt2dil_bridge.cpp`):

| Qt | DIL |
| --- | --- |
| context property / singleton instance | `global X` with a `revision` property, each `Q_PROPERTY` a readonly property published by the glue when its NOTIFY signal fires, each invokable a `native` function (`reads(revision)` when it returns a value) |
| a `Q_PROPERTY` with WRITE | a `setX(value)` function (the QML's `X.y = v` is a call in DIL) |
| value-type properties (`Q_GADGET`, `Theme`) | a `struct <Name>Value`, republished by copy |
| a pointer to a `QObject` class | a `native type` |
| `qmlRegisterType` of a non-visual class | a `native object` |
| `QQuickPaintedItem` | `native element : PaintedItem` in a file of its own; derive the class from the generated `<Name>Base` by hand |
| `QAbstractListModel` | a row `struct` (from `roleNames()` and `data()`) and `qt2dil::<Name>Rows = dil::VecModel<ui::<Name>Row>` |
| enums (`Q_ENUM`) | readonly int constants on the global, as the QML reads `Class.VALUE` |

**Rewriter** (`qt2dil_rewrite.cpp`). Token-level, conservative, logged:

* `QString`, `QByteArray`, `QUrl` → `std::string`; `QList/QVector` → `std::vector`; `QMap/QHash` →
  `qt2dil::Map/Hash` (a `std::map` with Qt's const `operator[]`); `QObject` → `qt2dil::Object`;
  `QTimer` → `qt2dil::Timer` over `dil::every/after`; `QSqlQuery/QSqlDatabase` → shims over `dil::sql`
  (`src/qt2dil_compat_sql.h`, written when the app uses them); `QFile/QDir/QFileInfo/QStandardPaths/QSysInfo` →
  `qt2dil::File/Dir/...` shims over `<filesystem>` and `dil::platform`.
* `signals:` become `qt2dil::Signal<Args...>` members, `emit s(a)` is `s(a)`, `QObject::connect(a, &A::s, b, &B::slot)`
  is `qt2dil::connect((a).s, &b, &B::slot)` (a queued connection is `connect_queued`: `dil::post`, and flagged).
* Qt's methods become free functions that choose their implementation from the argument's real C++ type, so the
  rewriter needs no type information: `s.toInt()` → `qt2dil::to_int(s)`, `c.contains(x)` → `qt2dil::contains(c, x)`.
* `QPainter* p` parameters become `dil::Painter& p` (and `p->` is `p.`).
* Every Qt name left over gets `/*TODO(qt2dil:N)*/` at its line and an entry that names the DIL way
  (`QThread` → `std::thread + dil::post`, `QSettings` → `persist property`, `QJsonDocument` → `dil::json`...).

`src/qt2dil_compat.h` is plain C++17 with no Qt behind it; delete what you no longer use once the code is
hand-cleaned. `dil\convert\dev\tests\compat-check.ps1` compiles it on its own.

**Translations.** `.ts` → `.po` (numerus forms become `msgid_plural`; a source translated differently in two
contexts keeps its `msgctxt`), then `dilc --compile-catalog`. The host never sets the language: main.cpp gets a
TODO to call `dil::i18n::set_language("<code>")`.

## The workflow that replaces chapter 13's loop

1. `qt2dil D:\work\myapp autoconv\myapp-auto`. Read `CONVERSION.md`: the summary, then the gaps and modules.
2. `dil\convert\dev\build-converted.ps1 -Project autoconv\myapp-auto -Target preview` and look at it
   (`dil-preview --shot`). Then `-Target main` to compile the C++ for arm64 (`-KeepGoing` counts what fails).
3. Work the TODO list in order: cascades first resolve themselves. Fix DIL gaps in DIL.
4. Hand-finish the C++ that was flagged; the converted tree is yours from here — re-running the converter into
   the same directory overwrites it.

## Limits, honestly

* Arbitrary C++ bodies and dynamic JavaScript cannot be fully automated. A singleton's JavaScript functions are
  native *stubs* (`return {};`) until you write them.
* A QML `id` is not visible from another file in DIL; a page that reaches the host's stack by id is only handled
  for `pop()`.
* `Binding` on layout properties, `Loader.source` by URL, `Qt.binding()` at run time, `Popup.contentChildren`:
  chapter 13's list; they stay TODOs.
* The method map has a long tail; outside what the corpus needed, a Qt name stays a numbered flag.
* CMake is read, not evaluated: conditions are decided for an Android target and an unknown one takes both
  branches; anything else is noted.

## Tests and tools

* `dil\convert\dev\qt2dil-test.ps1` — 26 small Qt projects in (one per folder of `cases\`), expected DIL out (`-Accept` rewrites the goldens);
  `dil\convert\dev\make-cases.py` writes their inputs.

## Then: `dil2rdil`

```powershell
dil2rdil\fetch-libclang.ps1                                # once
cargo run -p dil2rdil -- autoconv\myapp-auto D:\work\myapp-rdil
build.ps1 -Project D:\work\myapp-rdil -Platform windows
```

`dil2rdil` reads the DIL project's C++ with libclang and translates what has a counterpart
in rdil. What it cannot translate stays as a `rdil::todo_cxx!("...")` with the C++ above it
as a comment, and `dil2rdil-report.md` lists each one. A `todo_cxx!` compiles in a debug
build and refuses a release build, so a converted app runs at once and cannot ship
half-converted.

What typically needs a person after it:

- classes the screen holds by reference, and anything else whose ownership C++ leaves
  implicit: a struct with a lifetime, or an `Rc`;
- a callback that captures `this` and outlives the call: an `Rc` of the object with each
  callback holding a `Weak`, or `self.me()` for the screen;
- C's formatting where the digits matter (`%g`, `%e`);
- platform calls DIL makes through its own headers that rdil names differently.

[From DIL to rdil](../../../docs/FROM_DIL_TO_RDIL.md#11-converting-an-app-dil2rdil) has the details.
Each sample in `samples` was converted this way and keeps `dil2rdil.diff`, the
difference between the converter's output and the finished sample.
