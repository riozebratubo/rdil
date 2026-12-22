# 13. Porting checklist and gaps

## Workflow that has worked five times

> The mechanical part of this loop is a pair of tools: DIL's `qt2dil` turns the Qt app into
> a DIL project ([chapter 14](14-the-converter.md)), and `dil2rdil` turns that into an rdil
> one ([From DIL to rdil](../../../docs/FROM_DIL_TO_RDIL.md#11-converting-an-app-dil2rdil)). Each
> numbers what it could not do; the manual loop below is what you do with what they leave.

The five apps DIL converted from Qt followed the same loop:

1. **Audit the QML against rdil.** List every QML element/property/handler the app uses
   that rdil lacks (`rdilc --check` on the converted files says it name by name). Fix the
   gaps **in rdil**, not with workarounds in the app — this was an explicit project rule.
2. **Port the C++ first, to plain Rust.** Replace `QString` → `String`,
   `QList/QVector` → `Vec`, `QMap/QHash` → `BTreeMap/HashMap`,
   `QDateTime` → `rdil_text::date::Date`, `QFile` → `std::fs`,
   `QJson*` → `rdil_json`, `QSql*` → `rdil_sql`. Keep the same design; unit-test
   it with `rdil-test` (an app: 309 tests green before any UI was touched).
3. **Add the bridge.** A `global` or `native object` exposing the Rust services to
   the `.dil` (chapter 8), with `reads()` on anything a binding calls.
4. **Port the QML screen by screen** in vertical slices. Keep the QML's structure.
   Set `style: "material2"` and `qml_colors: true` first.
5. **Compare in the preview** at the device size, then on a phone, side by side
   with the Qt build.
6. Translations: reuse the string sheets via `rdil_text::dyntr`, or migrate to `.po`.

## Type and class lookup

| Qt | rdil / Rust replacement |
| --- | --- |
| `QString` | `String` (UTF-8) |
| `QStringList` | `Vec<String>` / `list<string>` |
| `QVariant`, `QVariantMap`, `QVariantList` | a typed `struct`, `list<T>`, `map<K,V>`; for open data `rdil_json::Value` |
| `QList<T>`, `QVector<T>` | `Vec<T>` |
| `QMap`, `QHash` | `BTreeMap`, `HashMap`; `map<K,V>` in `.dil` |
| `QDate`, `QDateTime`, `QTime` | `date` (in `.dil`), `rdil_text::date::Date` in Rust |
| `QUrl` | `String`; `rdil_net::Url` for parsing/resolving |
| `QByteArray` | `Vec<u8>` |
| `QColor` | `rdil_render::Color` / `color` |
| `QPointF`, `QSizeF`, `QRectF` | `Point/Size/Rect` (`w`/`h` in Rust) |
| `QFont` | `font` |
| `QImage` | decoded by rdil's PNG/JPEG/GIF (WebP/AVIF/HEIC opt-in); `Image` in `.dil` |
| `QPainter` | `rdil_ui::painted::Painter` (a subset) in a `native element` |
| `QObject::connect` | closures handed to native objects; `rdil_core::signal::Signal` |
| `QTimer` | `rdil_core::timer::every/after`, `Timer` element |
| `QSettings` | `persist property`, `rdil_ui::settings` |
| `QNetworkAccessManager` | `rdil_net` |
| `QJsonDocument` | `rdil_json` |
| `QSqlDatabase` | `rdil_sql` (+ `.qry`) |
| `QXmlStreamReader` | `rdil_xml::Reader` |
| `QRegularExpression` | `RegExp` (compiled; no lookbehind/named groups) |
| `QTranslator` | `.po` catalogs, `rdil_text::i18n`, `rdil_text::dyntr` |
| `QThread`/`QtConcurrent` | `std::thread` + a poster, `rdil_core::worker::SerialWorker` |
| `QAbstractListModel` | a row model (`rdil_ui::model::app_model`) |
| `QQuickPaintedItem` | `native element : PaintedItem` |
| `QQmlApplicationEngine` | `dil_start(\|app\| app.run::<Screen>())` |
| `QGuiApplication::clipboard()` | `Clipboard` (text, a picture, files) |
| `QDesktopServices::setUrlHandler` | `links` + `Inbound` |
| `QStandardPaths` | `StandardPaths` |
| `QtBluetooth` | `rdil_bt` |
| `QtPdf` | PDFium module |
| `QtTest` / Qt Quick Test | `rdil-test` |

## QML lookup

| QML | rdil |
| --- | --- |
| `import QtQuick`, `import QtQuick.Controls` | not needed (accepted and ignored) |
| `Item { }` file as a type | `Name : Item { }` in any file |
| `var x` property | typed property, `struct`, `list<T>`, `map<K,V>` |
| `function f(a, b)` | ok; types inferred from the first call |
| `Qt.binding(...)` | `<=>`, a bound property, or `Binding {}` |
| `Qt.createComponent(...).createObject(...)` | `Card.create(container, {...})` |
| `stack.push("X.qml", { a: 1 })` from another file, `Nav.push("X", {...})` singletons | a route in a `.nav` (`route x(a: int) -> X`), `Nav.x(1)`, and a `Navigator` beside the stack |
| a page's `Component.onCompleted` that loaded data each time it was pushed | `function routed()` on the page |
| `Loader { source: "x.qml" }` | `Loader { sourceComponent: ... }` (compiled-in); a layout a server sends: `Host { source: "x.json" }` with the `dynamic` feature (chapter 6) |
| `model.modelData` | same |
| `Qt.quit()` | `rdil::host::quit()` from Rust |
| `Qt.callLater` | `rdil_core::timer::after(cx, 0.0, ..)` from Rust |
| `console.log` | ok → logcat, or the console |
| `Qt.platform.os` | ok |
| `Qt.openUrlExternally` | ok |
| `Component.onCompleted` | ok |
| `Settings {}` | ok, or `persist property` |
| `Screen.*` | ok, in dp |
| `XMLHttpRequest`/`fetch` | `rdil_net` / `.req` |
| `SoundEffect`/`Audio`/`MediaPlayer` | ok, with the `audio` feature (chapter 11) |
| `Video`/`VideoOutput` | `Video`, with the `video` feature, on the desktop |
| `WebView` | **none** |

## What is *not* there

An honest inventory, collected from the reference's "Known limits" and the audits.
If your app needs one of these, decide early.

**Runtime / language**

- `Qt.binding()` at run time; storing a function in a property at run time (a
  replaceable `property function` covers common cases); `Loader.source` by URL;
  `Popup.contentChildren`; `Qt.createQmlObject`.
- A `ListModel` with no `ListElement` and no typed `append` (rdilc can't know the
  row type); roles holding lists.
- `Repeater.itemAt`; `onItemRemoved` sees only the index.
- A string literal inside an interpolation hole; kebab-case identifiers.
- Regular expressions: lookbehind, named groups, `\p{}`, `lastIndex`.
- `map<K,V>` has no literal and no `for k, v in m`.
- A binding cannot read another instance's derived property through a handle.
- `on<Property>Changed` on a built-in element inside a repeated block/delegate is
  refused unless the runtime reports that property by itself (`active`,
  `contentY`, TextInput `text`); bind a property of your own and watch that.
- `Layout.fillWidth`, `LayoutMirroring.enabled`, anchors' lines, `layoutDirection`,
  `flow` cannot be read back.
- A `StackLayout` has no `count`.
- A `Flickable`'s `contentX/Y` are set from handlers, never bound.
- A `SplitView` pane's `Layout.preferredWidth` does nothing.

**Rendering / input**

- One `ShaderEffect` per element (a vertex stage, other items' layers and
  pictures as textures are all there); one `layer.effect` kind per layer -- chain
  them with `MultiEffect`; blurs reach 384 px.
- `PathPercent` inside a `ShapePath` is ignored; `PathText` is unshaped.
- A Canvas's `getImageData`/`toDataURL`/`save` inside `onPaint` on Vulkan or
  Metal give empty pixels; call them from a handler. Text with a gradient or
  pattern style is drawn in one colour.
- An element in perspective (`Rotation.axis`, `Matrix4x4`) is drawn back as a
  16x16 grid through a layer; a backdrop-reading `layer.blendMode` on it does not
  follow the projection.
- Complex text (bidi, shaping, emoji, hyphenation, CLDR locales) is opt-in: turn on the
  `text_bidi` / `text_shaping` / `text_emoji`, `locales` and `hyph_<lang>` features where the
  Qt app relied on QTextLayout/QLocale.
- PathView: no motion signals other than the polled `moving/flicking/dragging`.
- TableView/TreeView: no app-made `ItemSelectionModel` (the view holds the
  selection; `selectionModel:` is not there), `alternatingRows` only sets
  `alternate`, `AnyKeyPressed` does not type its key, an editor's `onAccepted`
  is replaced by the table's Return/Escape, and `expandToIndex`/`rootIndex` take
  a path of child indexes (`expandToPath`, `rootPath`).
- `DragHandler`/`PinchHandler` have no `target`; a Pinch follows two fingers.
- APNG (the first frame shows), 12-bit and arithmetic JPEG. WebP, AVIF and HEIC need
  the `image_webp` / `image_avif` / `image_heic` features.
- An element drawn into a file (`grabToImage()`, DIL's `grab_to_file`) is not in rdil yet.
- Text selection bar labels are English (not translated).

**Modules**

- No counterpart in rdil (none appears in the reference): Qt Quick 3D, Charts,
  Location, Positioning, Sensors, WebEngine, NFC,
  SerialPort, Virtual Keyboard, Widgets, particle systems.
- Video on the phone, audio device lists; camera as a live preview stream (only
  capture via the system camera).
- iOS (rdil's iOS host is not built yet) and WebAssembly.

**Behaviour differences you will meet**

| Area | Qt | rdil |
| --- | --- | --- |
| Binding tracking | dynamic | static; `reads()` for native |
| Change notification from Rust | `NOTIFY` signal | `set_<name>()`, or poll via `bind`/`read` getters |
| `width`/`height` read | input value | laid-out result |
| Threads | QObject affinity, queued signals | one frame thread; a poster |
| Idle CPU | scene graph tick when animating | render-on-demand; zero when nothing changes |
| Fling | Qt's | Android `OverScroller` |
| Colours (`#aarrggbb`) | QML order | CSS order unless `qml_colors: true` |
| A child wider than a `Column`'s (or `Flow`'s) given width, or taller than a `Row`'s given height | keeps its own size and overflows | measured against the positioner's size, so shrunk to it (`Grid` keeps it) |
| Units | logical px (Qt) | dp; `sp` for text; `px` for device pixels |
| Translations | `.ts` / `.qm` | `.po`, compiled to Rust |
| Cleartext http | permitted by Qt | refused by Android unless allowed per request |
| Error handling | exceptions/`QSqlError`/signals | values (`Response::error`, `Outcome::failure`) |

## Gotchas people actually hit

1. **The screen only updates when I touch it.** Something changed off-frame
   without asking for one — call `cx.tree.want_next_frame()`, or post from other
   threads (a post wakes the host).
2. **A native function used in a binding never re-evaluates.** Missing or wrong
   `reads(...)`.
3. **I set an element field from Rust and it snapped back.** You bypassed rdil. Use
   `self.set_<name>()`.
4. **Transparent colours look wrong.** `#aarrggbb` vs CSS order (`qml_colors: true`).
5. **Icons show as empty boxes.** Private-use glyphs (Font Awesome) dropped when
   a file was rewritten by a tool; or a run-time-named SVG isn't in `icons`.
6. **A list thumbnail costs seconds.** Missing `sourceSize`.
7. **Layout flicker / one-frame-late values.** A binding reads a laid-out size that
   depends on itself; compute from inputs. rdilc's layout-pass count says how many
   passes the screen takes.
8. **A `qsTr` inside a handler isn't in the `.pot`** (DIL's extractor). Move the text
   into a binding, or add the entry by hand.
9. **`ListModel` compile error about missing rows.** Add one `ListElement`, or
   `append` a typed literal.
10. **Cleartext server fails on Android.** Opt in per request (`tls cleartext on`)
    and set the manifest's network config as needed.
11. **A native entity without `rdil_sql::entity!`** → "the trait `Entity` is not
    implemented": declare the struct inside the macro.
12. **A component named like a built-in** (`Row`, `Item`, `StackLayout`) is
    refused; likewise a `global Theme` next to the shipped controls.
13. **Written in the wrong direction**: `{x}` in a `.qry` *binds*; in a `.dil`
    string it *writes text*.
14. **A native body borrows the component twice.** `self.cx()` borrows `self`: read
    values into locals first, then make the call that takes the context.
15. **A backgrounded phone lost a step.** Android may doze the device between
    `adb` steps; wake it before scripted taps.

## Where to go next

- The reference: [`REFERENCE.md`](../../../docs/REFERENCE.md).
- [From DIL to rdil](../../../docs/FROM_DIL_TO_RDIL.md), for what DIL's own docs say in C++.
- The decisions behind rdil: [`DECISIONS.md`](../../../DECISIONS.md); what is and is not there
  yet: [`FEATURE_PARITY.md`](../../../FEATURE_PARITY.md).
- Working code: `samples/*`.
