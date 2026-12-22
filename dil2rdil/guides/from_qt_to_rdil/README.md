# From Qt to rdil

A guide for developers who know Qt / QML and want to write (or port) an
app in **rdil**, the Declarative Interface Library re-created in Rust, for Android,
Windows, Linux and macOS.

It starts with the basics — what rdil is, how a project is built, how the
language maps onto QML — and then goes module by module through the parts
where rdil and Qt differ most: the Rust back end, models, networking, SQL, files,
Bluetooth, testing.

This guide is a *bridge*, not a second reference. Every rdil feature it mentions
is specified in [`REFERENCE.md`](../../../docs/REFERENCE.md) (the reference); when a chapter says "see the reference" that is where to look.

## How to read it

| If you... | read |
| --- | --- |
| have never seen rdil | chapters 1–3 in order, then skim 4–7 |
| are porting a QML screen | 3, 4, 5, 6, 7, then 13 (checklist) |
| are porting a C++ back end to Rust (QObject, models, QNetworkAccessManager, QSql...) | 8, 10, 11 |
| want the "what is *not* there" list | 13 |

## Chapters

**Part 1 — the basics**

1. [The mental model](01-mental-model.md) — what rdil is, and the five big differences from Qt
2. [A project: build, run, preview](02-project-build-run.md) — Cargo, `build.rs`, `main.rs`, `.qrc`, the desktop preview
3. [The language](03-language-basics.md) — components, properties, bindings, types, functions, statements, units
4. [Layout](04-layout.md) — anchors, positioners, `Layout.*`, sizes, scrolling
5. [Controls and styles](05-controls-and-styles.md) — Qt Quick Controls names, `Material.*`, `Theme`, slots
6. [Models and views](06-models-and-views.md) — `ListModel`, `Repeater`, `ListView`, `QAbstractItemModel`
7. [Input, animation and states](07-input-animation-states.md)

**Part 2 — the modules where rdil differs from Qt**

8. [Rust back ends](08-cpp-backend.md) — `QObject`, `Q_PROPERTY`, `qmlRegisterType`, threads, timers, `QSettings`
9. [Text, images, i18n and the platform](09-text-images-i18n-platform.md)
10. [Networking](10-networking.md) — `rdil_net`, `.req`, the `Request` element, `rdil_json`
11. [Data, files and devices](11-data-files-devices.md) — `rdil_sql` and `.qry`, zip, XML, PDF, pickers, Bluetooth
12. [Testing and tooling](12-testing-and-tooling.md) — `rdil-test`, the preview, hot reload
13. [Porting checklist and gaps](13-porting-checklist.md) — workflow, lookup tables, what rdil does not have
14. [The converters: `qt2dil`, then `dil2rdil`](14-the-converter.md) — the workflow of chapter 13 as tools: what they convert, the reports, their limits

## The one-page summary

- rdil **compiles** `.dil` files to Rust with `rdilc` at build time. There is no QML
  engine, no JavaScript engine and no `QObject` on the device.
- The language is **QML-shaped and statically typed**. Most QML you know
  (`Rectangle`, `anchors`, `Layout.fillWidth`, `onClicked`, `Repeater`,
  `states`, `Behavior`, `Connections`, `qsTr`) works, spelled the same way.
- Bindings are analysed **at build time**: each property write is one bitmask OR,
  and only what actually depends on it is recomputed.
- The app runs with rdil's **own renderer** (Direct3D 11, OpenGL ES, Vulkan or Metal) —
  not Qt Quick's scene graph: on Android as a `NativeActivity`, and as a desktop app on
  Windows, Linux and macOS. [SIZES.md](../../../docs/SIZES.md) has what an empty app weighs.
- There is a **desktop preview** with hot reload and a layout editor; it runs the same
  generated Rust as the phone.
- Your code is plain Rust (`String`, `Vec`, closures). The Qt containers,
  signals/slots and `QVariant` have no counterpart; rdil has smaller, typed
  replacements — covered in chapter 8.
- Networking, JSON, SQLite, ZIP, XML, PDF, Bluetooth, tests: all **rdil modules
  you opt into**; an app that never names one links none of it.

## Conventions used in this guide

- Snippets marked `qml` are Qt/QML as you would write it today; snippets marked
  `dil` are rdil. Most `dil` snippets also work if you paste the QML form —
  rdil accepts both spellings (see chapter 3, "Two dialects").
- Paths are relative to the repository root.
- The `dil` examples are compiled by `tests/guide-docs/doc_examples.py` (a native body's
  Rust is built too); a fragment says so in its fence. When one disagrees with `rdilc`,
  the compiler wins — and please fix the guide.

## Worked examples in this repository

rdil's `samples/` (`blank`, `notes`, `fetch`, `sql`, `btprobe`,
`btguide`, `habits`, `docpage`, `pickprobe`, ...) each isolate one module, finished by
hand from dil2rdil's output.
