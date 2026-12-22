# 9. Text, images, i18n and the platform

## Translations

`qsTr()` and `qsTranslate()` are QML's, including plurals:

```qml
Text { text: qsTr("Inbox") }
Text { text: qsTr("%n unread message(s)", "", unread) }
Text { text: qsTranslate("Toolbar", "Open") }
Text { text: "{total.toLocaleString()} in all" }        // 1,234.50 or 1.234,50
```

| Qt | rdil |
| --- | --- |
| `.ts` files, `lupdate`, `lrelease` → `.qm` | gettext `.po` files, listed in `translations` (`build.rs`) and compiled into the app; DIL's `dilc --extract-strings` writes the `.pot` (rdilc has no extractor yet) |
| `QTranslator::load`/`installTranslator` | catalogs register themselves at start-up; `rdil_text::i18n::set_language("fr")` |
| `QLocale` | `toLocaleString()` on numbers; dates follow the active language; the `locales` feature with `locales` in `build.rs` adds CLDR's tables for the locales listed |
| `Qt.locale(name)`, `toLocaleString(locale, format, precision)`, `Number.fromLocaleString` | the same, a Locale being its name (a string) to rdil; a locale not listed uses rdil's rules without a table |

```powershell
rdilc --compile-catalog fr.po -o build\gen      # what the build does for each translations entry
```

The build does it for you: list the `.po` files in `Options { translations }` (or
`translations` in `[package.metadata.rdil]`) with the `translations` feature. A language
costs its strings and nothing else. `Plural-Forms` picks one of four rules (one form,
one/other, zero-one/other, Slavic three). An untranslated entry falls back to the
source.

Things to know:

- A binding that calls `qsTr` reads the active language; switching recomputes
  exactly those bindings *and* re-lays out the screen (translated text measures
  differently), in one frame.
- **Neither host sets the language from the phone's own** — the app calls
  `rdil_text::i18n::set_language()`.
- Right-to-left languages (Arabic, Hebrew, Persian, Urdu, ...) also turn on
  layout mirroring for every screen that doesn't say otherwise. A `Text` that writes no
  `horizontalAlignment` is aligned by the direction of each paragraph, and one that writes
  `AlignLeft` is mirrored with the layout, as in QML.
- **Right-to-left and complex scripts are opt-in.** Turn on the `text_bidi` feature for Unicode's
  bidirectional algorithm (mixed Hebrew/Arabic and Latin, numbers, brackets; caret,
  selection and hit-testing in `TextInput`), `text_shaping` for HarfBuzz (Arabic joining,
  Indic conjuncts, Thai, combining marks) and `text_emoji` for colour emoji;
  `locales` with `locales: vec!["de", "ar-EG"]` in `build.rs` for CLDR number, date and
  time formats (native digits, Indian grouping, month names in the genitive...);
  `hyph_en`, `hyph_de`, ... with `hyphenation: true` on a `Text`. An app that lists none pays nothing. See the
  reference's "Complex text".
- DIL's `--extract-strings` only searches **bindings and property values**; a `qsTr` in
  a handler works at run time but isn't extracted (nor is one in an `onFinished`).
  Translator comments (`//:`) aren't extracted.
- **`rdil_text::dyntr`** is a *separate*, hand-fed translator for apps that carry their
  own translation tables (an app, another app): a plain `Translator` with
  `register_languages`, `set_active_language` (unknown code = no-op), `t()`, `ts()`
  (`%1/%2` substitution) and a `revision()` a global publishes so that a language
  switch recomputes exactly the bindings that translate.

## Dates

A `date` is a day + time of day on a zone's clock -- the phone's unless it says
otherwise -- one 12-byte value type (`rdil_text::date::Date`) with JS names:
`Date.ymd(2026, 8, 21)` (month 0-based, September), comparisons, and
language-aware formatting. It covers what `QDateTime` and `QTimeZone` do:
`toZone("Asia/Tokyo")`, `toUTC()`, `toLocalTime()`, `Qt.ISODate`/`Qt.RFC2822Date`,
`Date.fromString()` (ISO 8601 or a pattern), `addSecs`/`secsTo`, plus
`toRelative()` ("3 days ago"). Zones come from the system's own tz data. A date
is a value: `withTime(9, 30)` where JS writes `setHours(9, 30)`. See the
reference's "Dates and calendars".

## Strings and regular expressions

- String methods are JS-shaped; indexes count **code points**, not UTF-16 units
  (an emoji is one index); `characterCount` counts grapheme clusters. Case mapping
  is Unicode's, not a locale's (no Turkish dotless i); `localeCompare` has no
  collation tables; no `normalize`.
- **Regular expressions:** a literal `RegExp("...")` is compiled to Rust at build
  time and needs nothing. A pattern built at run time needs the `regex` feature
  (links the parser + interpreter). No lookbehind, named groups or `\p{…}`
  classes, no `lastIndex`, and it gives up after four million backtracking steps.
  (Qt's `QRegularExpression` is PCRE2: expect to simplify patterns.)
- A string literal can't appear inside an interpolation hole.

## Images

```qml
Image {
    source: "images/photo.jpg"
    fillMode: Image.PreserveAspectCrop
    sourceSize.width: 240
    height: 96
    asynchronous: true
}
```

| Qt | rdil |
| --- | --- |
| `Image`, `fillMode` (Stretch, PreserveAspectFit/Crop, Tile*, Pad), `mirror`, `smooth` | same; `horizontalAlignment` / `verticalAlignment` |
| `sourceSize` | the size to **decode** at, a bound: a JPEG scales its IDCT by halves then box-filters; never enlarged. *Always set it for list thumbnails* |
| `status` (Null/Ready/Loading/Error) | same numbers 0..3 |
| `BorderImage`, `AnimatedImage` (GIF; animated WebP and AVIF with their words) | same; frames decoded one at a time, a frame ahead |
| `image://provider/...` | `rdil_ui::pictures::add_image_provider("swatch", provider)`; paths, `file:///` URLs and byte providers also work |
| `.svg` | **compiled at build time to paths** (no rasteriser at run time); `tint` *replaces* an SVG's colours; `sourceSize` is meaningless; unsupported features (gradients, `use`, `text`, `clipPath`, `filter`, dashes, markers) are a **build error naming the file and line** |

Formats: PNG (every colour type and depth, 16-bit and 1/2/4-bit included, interlaced or not), JPEG (baseline and progressive, no 12-bit
or arithmetic), GIF. Opt-in, a feature each: WebP (`image_webp`: lossy,
lossless, alpha, animated), AVIF (`image_avif`: 8/10/12-bit, alpha, grids,
sequences, through dav1d) and HEIC (`image_heic`: the platform's decoder --
Android 9+, Apple, Windows with the Store's HEIF/HEVC extensions; none on Linux).
**Not supported:** APNG (its first frame shows). A tiled Image stops tiling above 4,096
quads.

Memory model: a texture is shared by every Image naming the same source at the
same `sourceSize`. Files shipped with the app are never freed; things found at
run time (paths, `file://`, providers) are evicted least-recently-shown-first
past a 64 MB decoded budget, never while an Image shows them. **A file replaced
under the same path isn't noticed while its old picture is held.** An
`AnimatedImage` keeps one canvas and reads its frames one at a time. Decode runs
on a worker pool sized by cores.

Writing images: PNG/JPEG writers and deflate exist (`rdil_image::encode::encode_png`,
`encode_jpeg`) — see the reference's "Writing images". DIL's `grab_to_file` (an element
drawn off screen into a file, `grabToImage()`) is not in rdil yet.

Layers and effects: an element can be a `layer` with one effect (blur up to ~48
px radius at half resolution, shadows, colorize...). A layer is drawn at the
element's size then transformed, so scaling up magnifies (no `layer.textureSize`).

## Icons

`icon.source` on controls and `Image { source: "icons/{name}.svg" }` go through
the SVG path compiler. Run-time-named icons need `icons` in `[package.metadata.rdil]` so they
are compiled and found by path relative to the asking `.dil`.

## Rich text and Markdown

`Text { textFormat: Text.StyledText / RichText / MarkdownText }` and `TextEdit`
(read-only selection and copy over rich text). A subset of HTML/Markdown. For
long reflowable documents there's a dedicated `rdil_doc` module (the `doc` feature) and
`DocumentPage` element (used by an app's port for EPUB/MOBI).

## Platform: `Screen`, `Application`, `Clipboard`, `Platform`

Instead of `QGuiApplication`/`QScreen`/`QClipboard`/Android JNI snippets:

| Want | Write |
| --- | --- |
| density, size, orientation, dark mode, font scale | `Screen.devicePixelRatio`, `.width/.height` (dp), `.orientation`, `.darkMode`, `.fontScale` |
| safe area / keyboard | `Screen.safeTop/Bottom/Left/Right`, `Screen.keyboardHeight`, `Screen.visibleHeight` |
| fullscreen / immersive | `ApplicationWindow { visibility: Window.FullScreen }` or `Platform.setFullScreen(b)`; read the live state with `Screen.fullScreen` (follows F11 too, rdil only) |
| edge to edge | `ApplicationWindow { edgeToEdge: true }`, `Platform.setEdgeToEdge(b)` |
| navigation bar hidden, status bar kept | `ApplicationWindow { hideNavigationBar: true }`, `Platform.setHideNavigationBar(b)` (rdil only) |
| top band colour (full screen / nav bar hidden) | `ApplicationWindow { topGapColor: header.color }` (rdil only; icons pick black/white) |
| keep awake | `Platform.setKeepAwake(b)` |
| haptics | `Platform.vibrate(ms)` (1..80 ms; needs `VIBRATE`) |
| runtime permissions | `Platform.hasPermission("android.permission.CAMERA")` (bindable), `Platform.requestPermission(name, ...)` |
| clipboard | `Clipboard.text`, `Clipboard.setText(s)` (reading shows Android 12+'s toast, so read only on demand) |
| clipboard picture / files (`QClipboard::image()`, `QMimeData::urls()`) | `Clipboard.hasImage`, `Image { source: Clipboard.image }`, `Clipboard.saveImage(path)`, `Clipboard.setImage(path)`, `Clipboard.files`, `Clipboard.setFiles(paths)` -- pictures travel as files |
| deep links (`QDesktopServices::setUrlHandler`, Android intent filters, `CFBundleURLTypes`) | the `links` feature with `links: vec!["myapp:".into()]` in `build.rs`, and `Inbound { onLinkOpened: ... }`; `inbound.launchUrl` for the one that started the app |
| receiving a share (an `ACTION_SEND` activity, an iOS share extension) | the `share_in` feature and `Inbound { onShared: ... }` (text, files as readable copies, MIME types) |
| open a link | `Qt.openUrlExternally(url)` |
| OS | `Qt.platform.os` (`"android"`, `"windows"`, ...) |
| paths | `StandardPaths.standardLocations(StandardPaths.DownloadLocation)` |

`Screen.name`, `manufacturer`, `model`, `serialNumber`, `virtualX`/`virtualY` and
`desktopAvailableWidth`/`Height` are there, as Qt's: they describe the screen the
item's window is on and follow it when the window moves. `Application.screens`
(Qt's `Qt.application.screens`) lists every screen, and a `Window`'s `screen`
moves it (Windows, X11, the Mac). `pixelDensity` comes from Android's density
bucket, not the panel's measured dpi.

An element whose id is `Screen`, `Application` or `Clipboard` shadows the
platform's.

`QMimeData` in general -- any MIME type on the clipboard, HTML, rich text -- has
no counterpart: rdil's clipboard is text, one picture and a file list. A Qt app
that registered a URL handler with `QDesktopServices::setUrlHandler` for its own
scheme declares the scheme in `links` instead, and the handler's body
becomes `onLinkOpened` (the reference's "Links, shares and drops").

## Picking files, camera

`FileDialog` (QML) and `rdil_ui::pick::open_file()`, `save_file()`,
`capture_photo()` (Rust) reach the system document picker,
document creator and camera. Each returns false at once if the host has none and
otherwise answers **exactly once, on the frame thread, never inside the call**.
The chosen file is copied to `dest_path` on a worker.

```rust
fn restore(cx: &mut rdil_ui::Cx, restore_zip_path: &str) {
    let q = rdil_ui::pick::OpenRequest {
        filters: vec![rdil_ui::pick::FileFilter { label: "Zip files".into(), patterns: vec!["*.zip".into()] }],
        dest_path: restore_zip_path.to_string(),
        ..Default::default()
    };
    rdil_ui::pick::open_file(cx, &q, |cx, r| {
        if r.ok {
            restore_from(cx, &r.path);
        }
    });
}
```

Needs the `result_activity` feature (and, for the camera and for sharing/opening files,
`file_provider`); the build merges their manifest entries into the APK's copy.
`samples/pickprobe` is the device check.

## Toasts

`Toast.show("text", Toast.Long)` — a thread-safe queue painted by rdil (not the
system Toast), in the style's toast look and said to a screen reader. A
component of your own called `Toast` shadows it (the converted apps often do
this).

The controls' own words -- Dialog's standard buttons, ColorDialog's OK, Cancel
and Color, TimePicker's AM and PM -- are `qsTr()` defaults: translate "Cancel"
once in the app's catalog rather than writing `cancelText` on every dialog.

## Accessibility

`Accessible.*` is supported and feeds a TalkBack bridge (chapter 5).
