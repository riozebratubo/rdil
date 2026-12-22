# 1. The mental model

## What rdil is

rdil is a small declarative UI language plus a Rust runtime. You write `.dil`
files; the compiler, `rdilc`, turns each one into a Rust module when the app's build
script runs; the module is compiled into your app like any other Rust and paints
itself with rdil's own draw list and renderer (Direct3D 11, OpenGL ES, Vulkan or Metal).

```
 Qt Quick                                rdil
 --------                                ----
 main.qml ──► QML engine (V4 JS/JIT) ──► scene graph      main.dil ──► rdilc ──► main.rs ──► your app
              QObject + meta-object                                    (build time)  straight-line Rust
              runtime binding tracking                                               no interpreter
```

Everything that can be worked out at build time is. The device runs straight-line
compiled code; nothing interprets anything.

## The five differences that matter

If you remember only five things, remember these. Every later chapter is a
consequence of one of them.

### 1. There is no engine — so everything is statically known

In QML a binding is a JavaScript expression re-evaluated whenever something it
*happened to read* changes; dependencies are discovered at run time.

In rdil `rdilc` reads every binding and works out its dependencies **statically**,
including the *transitive* set a change invalidates, and emits them as a constant
bitmask. A property write is one OR; a frame re-evaluates only the dirty slots,
in topological order, as compiled Rust:

```rust
pub fn set_taps(&mut self, cx: &mut Cx, c: &Ctx, v: i32) {
    if self.taps == v {
        return;
    }
    self.taps = v;
    self.dirty.or_sparse(main_screen_g::MASKS[main_screen_g::S_taps]);
}
```

Consequences you will notice:

- **Types are static.** Every property has a type (`int`, `real`, `bool`,
  `string`, `color`, an enum, a `struct`, `list<T>`, ...). There is no
  `var`/`QVariant`, and no JS objects used as ad-hoc maps (there is a typed
  `map<K,V>` for that job).
- **Dependencies must be visible to the compiler.** A function's reads are found
  through every call it makes. When the reads happen in Rust (`native`), *you say
  what they are* with `reads(...)`. See chapter 8.
- **No dynamic features.** No `Qt.binding()` at run time, no `eval`, no storing a
  function in a property and assigning it later (there is `property function`
  for the common case), no loading `.qml` files by URL at run time — a `Loader`
  can only show what was compiled in. A screen a server arranges is a *data
  layout* instead: JSON naming primitives and the components you opt in, shown in
  a `Host` (the `dynamic` feature, chapter 6) — values and actions, never code.
- **Cycles and layout cost are compile-time diagnostics.** `rdilc` reports binding
  loops and anchor cycles, and counts the layout passes a screen needs.

### 2. There is no `QObject` — Rust is plain Rust

You will not find `Q_OBJECT`, `moc`, signals/slots, `QVariant`, `QString`,
`QList`, `QMetaObject`, `QQmlContext` or `QQmlApplicationEngine`.

- Your back-end code is ordinary Rust (`String`, `Vec`, closures, your own structs).
- You expose it to a `.dil` with **`native type`**, **`native object`** and
  **`native element`** declarations, or through **globals** and **`bind`**
  expressions. That is rdil's answer to `qmlRegisterType`, context properties and
  singletons. Chapter 8 walks through each.
- A `signal` in rdil costs one test to emit while nobody listens. A handler
  written in the `.dil` is a direct call. Rust reaches the screen it called into later
  through a handle (`self.me()`), and hears a component's signals through its holder.
  No `moc`, no run-time type information.

### 3. rdil draws for itself — it is not Qt Quick

The controls (`Button`, `TextField`, `ListView`, `Dialog`, ...) are written **in
rdil** in `controls/`, on top of a small set of primitives. That has three
practical effects:

- Controls follow the same layout model as everything else and can be restyled
  by properties and by *slots* (`background:`, `contentItem:`).
- There are six shipped **styles**: `material`, `simple`, `fluent`, `cupertino`,
  `materialyou` and `material2` — which reproduces what Qt Quick Controls' own Material
  style draws, "to the dp". If you are porting a Qt Material app, `material2` is what
  makes it look the same.
- The renderer is **render-on-demand**: an app that is not changing draws no
  frames and uses no CPU. Things that change by themselves (animations, timers,
  flicks, a blinking caret) say so, and the host wakes for them.

### 4. The platforms

An rdil app runs on **Android** (a `NativeActivity`, arm64 and armv7), **Windows**
(x64), **Linux** (x86_64 and aarch64, X11 and Wayland) and **macOS** (universal). There is
no WebAssembly, and rdil's iOS host is not built yet. The **preview** runs the same
screens in a desktop window, for iteration, screenshots and tests (chapter 12).

### 5. One frame thread

All rdil code — bindings, handlers, network callbacks, timers — runs on the
**frame thread**, in order. There is no per-thread `QObject` affinity and no
queued connection to reason about. Work on your own threads returns through a
poster (chapter 8); the compiler will not let another thread touch the screen at all.
This makes writing a screen's property from a network callback exactly as ordinary as
writing it from `onClicked`.

## What you keep

Plenty of Qt carries over unchanged in *meaning*:

| Qt / QML | in rdil |
| --- | --- |
| Item tree, `id`, `parent`, `z`, `visible`, `opacity`, `enabled` | same |
| `anchors.*`, `Row/Column/Flow/Grid`, `RowLayout`, `Layout.*`, `StackLayout` | same names, same rules (chapter 4) |
| `Rectangle`, `Text`, `Image`, `Flickable`, `MouseArea`, `TapHandler`, ... | same names |
| Qt Quick Controls: `Button`, `Switch`, `Slider`, `ComboBox`, `Dialog`, `Menu`, `Drawer`, `StackView`, `SwipeView`, `TabBar`, `ToolBar`, `ApplicationWindow`... | same names (chapter 5) |
| `property`, `signal`, `alias`, `default property`, `required property`, `readonly property` | same |
| `Repeater`, `ListView`, `GridView`, `PathView`, `TableView`, `TreeView`, `ListModel`, `DelegateModel`, `SortFilterModel` | same names (chapter 6) |
| `states`, `Transition`, `Behavior`, `NumberAnimation`, `SpringAnimation`, ... | same (chapter 7) |
| `Connections`, `Binding`, `Timer`, `Loader`, `Instantiator`, `Component` | same |
| `qsTr`, `qsTranslate`, `.po` catalogs | same idea, `.po` compiled by `rdilc` (chapter 9) |
| `Settings` (QtCore), `StandardPaths`, `Qt.platform.os`, `Qt.openUrlExternally` | present |

What changes is mostly the *typing discipline* and everything at the Rust side of
the fence.

## What you give up (headline list)

The long list is chapter 13. The items Qt developers hit first:

- No `QObject`, no meta-object system, no `Q_PROPERTY`; no `QVariant`.
- No Qt containers in the API; the app's own models are row models in the context
  (`rdil_ui::model::app_model`).
- No `QNetworkAccessManager`, `QJsonDocument`, `QSqlDatabase`, `QXmlStreamReader`,
  `QtBluetooth`, `QtPdf`, `QtMultimedia`, `QtWebEngine` — rdil has its own modules
  with similar shapes (chapters 10–11), `QWebSocket` and audio (`MediaPlayer`,
  `SoundEffect`) among them. No WebView.
- No Qt Quick 3D, Qt Charts, Qt Location, particles, `MapView`.
- No run-time loading of QML; no `Qt.createQmlObject` (there is a typed
  `Card.create(container, {...})` instead — see the reference's "Creating while
  running"). For layouts that arrive while running, JSON documents in a `Host`
  (the reference's "Layouts from data").
- Bidirectional text, shaping (Arabic, Indic, Thai), colour emoji, hyphenation and
  per-locale number and date formats exist but are **opt-in** in the build (the
  `text_bidi`, `text_shaping`, `text_emoji`, `locales` and `hyphenation` features,
  chapter 9); without them a line
  is laid out left to right, a glyph a character.
- One window, unless you use the `Window` element (a second window on the desktop, a
  second full-screen layer on Android).

## Two ideas worth internalising early

**A component is a named thing in a file, not a file.** In QML `Card.qml` *is*
the type `Card`. In rdil a file may declare several components, each named:

```dil
Badge : Rectangle {
    property string label: ""
    radius: 8
    Text { text: label }
}

Card : Item {
    Badge { label: "3" }
}
```

A component *is* its root element. `import "other.dil"` brings another file's
components, enums, structs and globals into scope; every `.dil` must also be
listed in the build (chapter 2).

**Assignment replaces a binding, as in QML.** A handler that assigns a derived
property replaces its binding — exactly QML's rule. `readonly` properties, and
properties driven by a state, an animation or a repeated block, keep an error instead.
For a value that must stay linked both ways, use `<=>` (chapter 3).
