# Graphics and custom painting in rdil

How rdil draws, and how to draw with it: rectangles and gradients, pictures and
icons, vector paths, an imperative Canvas, painting in Rust, layers and effects,
your own shaders, transforms in perspective -- and what each of them costs on
the phone.

The guide follows **one small widget** from start to finish: a chart of a
week's roast times. It starts as seven rectangles, becomes a line drawn as a
path, gets handles you can drag, is redrawn on a Canvas and then in Rust, and
ends up with a shadow, a glow written as a shader, and a turn in perspective.
Each step is a page of a sample you can run:

```powershell
.\build.ps1 samples\graphicsguide                                   # out\graphicsguide.apk
.\tools\preview.ps1 -App samples\graphicsguide --set step=4        # one step on the desktop
```

`samples/graphicsguide/ui/stepN_*.dil` holds the full file of each step; the
code below is quoted from them, and every picture in this guide is a shot of
that sample taken by the desktop preview
(DIL's `tools/docs-guides/graphics/shots.ps1`).

The reference for everything here is [`REFERENCE.md`](REFERENCE.md) --
the sections *Lengths and units*, *Opacity and transforms*, *Rectangles*,
*Pictures*, *Shapes*, *Canvas*, *Layers and effects* and *The renderer*. This
guide is the tour; the reference is the map.

## Contents

1. [How rdil draws](#1-how-rdil-draws)
2. [Units: dp, px, sp and the density](#2-units-dp-px-sp-and-the-density)
3. [Step 1: rectangles, corners, borders and gradients](#3-step-1-rectangles-corners-borders-and-gradients)
4. [Step 2: opacity, transforms and motion](#4-step-2-opacity-transforms-and-motion)
5. [Pictures: Image, SVG icons, nine-slice, animation](#5-pictures-image-svg-icons-nine-slice-animation)
6. [Step 3: a line as a Shape](#6-step-3-a-line-as-a-shape)
7. [Step 4: handles you can drag](#7-step-4-handles-you-can-drag)
8. [Step 5: the same chart on a Canvas](#8-step-5-the-same-chart-on-a-canvas)
9. [Step 6: painting in Rust with a native element](#9-step-6-painting-in-rust-with-a-native-element)
10. [Step 7: layers, shadows, glows and rounded clips](#10-step-7-layers-shadows-glows-and-rounded-clips)
11. [Step 8: a shader of your own](#11-step-8-a-shader-of-your-own)
12. [Step 9: perspective](#12-step-9-perspective)
13. [What it costs: the renderer, caches and the expensive things](#13-what-it-costs-the-renderer-caches-and-the-expensive-things)
14. [Choosing a tool, and the mistakes everyone makes once](#14-choosing-a-tool-and-the-mistakes-everyone-makes-once)

---

## 1. How rdil draws

There is no scene graph and no retained tree of GPU nodes. Every frame that has
something new to show, each element *paints* into one **draw list**: a vertex
buffer, an index buffer, and a list of commands that say which texture, which
clip and which shader each range of triangles uses. The backend
(`rdil-render`: OpenGL ES on Android, Direct3D 11 or OpenGL in the Windows
preview, Vulkan on Linux, Metal on Apple) turns that list into GPU calls.

Four facts about that list explain most of what follows:

- **Anti-aliasing is geometry.** A rounded rectangle, a path or a glyph is a
  solid core with a thin ring of triangles that fades from opaque to clear
  across about one device pixel. There is no multisampling. An axis-aligned,
  unrounded rectangle gets no ring at all -- it is most of what a UI is made
  of, and a fringe would soften every edge. Turned by 90, 180 or 270 degrees
  it is still one (those angles are exact). One under four and a half device
  pixels across -- a `1` dp separator at 125%, 150% or a phone's 2.625 -- is
  drawn a whole number of pixels across, so every such line on a screen is as
  heavy as the next; a `Rectangle` along the top or bottom edge of what holds
  it stays on that edge's row. A square `Rectangle`'s border is whole pixels
  of its colour the same way.
- **One texture, usually one draw call.** Glyphs live in a single-channel
  atlas, and solid colour samples a white block in that same atlas, so text and
  rectangles batch together. A picture, a layer or a shader starts a new command.
- **Colour is premultiplied.** Colours are written straight (`"#80ff0000"` is
  half-transparent red) and premultiplied as they enter the list, which is why
  a gradient to `"transparent"` fades the colour out instead of greying it.
  Shaders you write receive and must return premultiplied colour (section 11).
- **Nothing drawn twice for nothing.** A subtree whose drawing has not changed
  is replayed from a recording; a frame that changed nothing is not drawn at
  all, and one that changed a corner redraws that corner (section 13).

The other half of the story is the compiler. `rdilc` sees every `.dil` file at
build time, so it knows which drawing features your screens use, and links
**only those**. A screen with no `Shape` links no path tessellator; one with no
dashed stroke links no dasher; the blend-mode shaders, the gradient shader, the
blur, the Canvas, the perspective grid are each pulled in by the first screen
that names one. You never turn a graphics feature on in Cargo.toml (the image
formats WebP, AVIF and HEIC are the exception, section 5): you write it, and
it is there.

What to reach for, in one table (section 14 has the longer version):

| you want | write | section |
| --- | --- | --- |
| boxes, cards, bars, pills, dividers | `Rectangle` (radius per corner, border per side, gradient) | 3 |
| a picture, an icon | `Image` (PNG, JPEG, GIF; WebP/AVIF/HEIC opt-in; SVG compiled to paths) | 5 |
| a vector shape whose numbers are bindings | `Shape` + `ShapePath` | 6, 7 |
| a picture built by a script, step by step | `Canvas` (`getContext("2d")`) | 8 |
| drawing done by Rust | a `native element ... : PaintedItem` | 9 |
| a shadow, blur, colour change, mask, blend | `layer.enabled` + `layer.effect` / `MultiEffect` | 10 |
| a pixel effect nobody ships | `ShaderEffect { fragment { ... } }` | 11 |
| a turn out of the plane | `transform: Rotation { axis ... }` | 12 |

---

## 2. Units: dp, px, sp and the density

Every length in rdil is **dp** unless it says otherwise: a bare number scales
with the display's density, so `width: 328` is about the same physical size on
every phone. Three suffixes say otherwise:

```dil fragment
height: 40          // 40 dp: 110 device pixels on a 2.75x phone
height: 1px         // exactly one device pixel, on every screen
pixelSize: 16sp     // 16 dp times the system font-size setting
width: 100% - 32    // all the room the parent offers, less 32 dp
```

- **dp** is what layout, touch targets and drawing are written in.
- **px** is for hairlines: a `1px` divider stays one device pixel thick where
  `1` would be three on a dense screen. A `ShapePath` stroke thinner than a
  device pixel is drawn one pixel wide and faded, rather than vanishing.
- **sp** follows the user's font-size setting (`Screen.fontScale`); use it
  for text that should grow with it.
- **%** is a fraction of what the parent offers, and only in `width:` and
  `height:`.

Everything read back is dp too -- `width`, `Screen.width`, a MouseArea's `x`
and `y`, a Canvas's coordinates, the Painter's `width()`. The density is
`Screen.devicePixelRatio` (device pixels per dp), and you rarely need it: the
one common use is asking a Rust image provider for a picture at the right
number of pixels (`sourceSize.width: width * Screen.devicePixelRatio`).

Shapes, Canvas and the Rust Painter all work **in dp** in their own
coordinates, with 0,0 at their top-left corner, and scale once as they draw.
That is why the same chart code is sharp on a 1x desktop monitor, a 2.75x
phone, and the preview at half zoom.

---

## 3. Step 1: rectangles, corners, borders and gradients

The first chart needs nothing but `Rectangle`. Seven bars in a `Row`, each as
tall as its value, rounded at the top only, filled with a gradient, on a card
with a hairline baseline.

![Step 1: seven bars made of Rectangles on a rounded card](images/graphics/step1.png)

```dil
// samples/graphicsguide/ui/step1_bars.dil
Bars : Rectangle {
    id: root
    property list<real> values: [12, 18, 15, 24, 30, 27, 34]
    property real maxValue: 40
    property int selected: 4

    width: 328
    height: 220
    radius: 16
    color: "#1f1d26"
    border.width: 1
    border.color: "#2e2a3a"

    Text {
        x: 16; y: 14
        text: "Roasts this week"
        color: "#e8e4f0"
        pixelSize: 16
    }

    // The baseline: one device pixel, however dense the screen.
    Rectangle {
        x: 16; y: 197
        width: 296; height: 1px
        color: "#4a4458"
    }

    Row {
        x: 16; y: 46
        height: 150
        spacing: 8

        for v[i] in root.values {
            Rectangle {
                width: 34
                height: v / root.maxValue * 150
                alignment: "end"
                topLeftRadius: 8
                topRightRadius: 8
                gradient: Gradient {
                    GradientStop { position: 0; color: i == root.selected ? "#f0c05a" : "#a58cff" }
                    GradientStop { position: 1; color: i == root.selected ? "#b07a20" : "#4b3a99" }
                }
                onClicked: root.selected = i
            }
        }
    }
}
```

What is happening, line by line:

- **The data is a property.** `values` is a `list<real>`; the bars are a
  repeated block, `for v[i] in root.values`, which makes one Rectangle per
  value (`v` the value, `i` its index) and keeps the copies in step with the
  list as it grows, shrinks or changes. Assigning `root.values[3] = 20` from a
  handler re-sizes exactly one bar.
- **`alignment: "end"`** puts each bar at the bottom of the Row: a Row's
  children sit across its height by their alignment.
- **`topLeftRadius` / `topRightRadius`** override `radius` per corner (the four
  names also work as `radius.topLeft` and so on). Two radii too big for the
  side between them shrink together, by CSS's rule.
- **`gradient:`** paints instead of `color`. Up to sixteen stops; `angle` turns
  it (degrees clockwise from top-to-bottom: 0 runs down, 90 runs right), and
  `orientation: Gradient.Horizontal` is the same as `angle: 90`. Stops are
  used in the order written, so two stops at the same position draw a hard
  edge. Each stop is its own object, so its colour can be a binding -- here it
  follows `selected`.
- **`border.width` / `border.color`** draw an outline inside the box. rdil also
  has `border.left`, `border.top`, `border.right` and `border.bottom` for a
  width per side (a tab's underline, a list row's left accent):

  ```dil fragment
  Rectangle {
      height: 48
      color: "#24212e"
      borderColor: "#f0c05a"
      border.left: 4                // a coloured accent down the left side only
  }
  ```

  A per-side border is drawn as straight bars, so rdilc refuses one on a
  rectangle with a rounded corner rather than let it look wrong.
- **`height: 1px`** is the hairline from section 2.
- **`onClicked`** works on any element; a tap picks a bar, and the stops'
  bindings recolour it.

Every container -- `Item`, `Row`, `Column`, the layouts -- takes the same four
background properties (`color`, `radius`, `border`, `borderColor`) and
`gradient`, painted behind its children, so a padded `Row` with a `color` and a
`radius` is a chip without an extra Rectangle:

```dil fragment
Row {
    leftPadding: 12; rightPadding: 12; topPadding: 6; bottomPadding: 6
    color: "#2a2440"; radius: 14
    Text { text: "34 min"; color: "#f0c05a" }
}
```

**Colours** are strings checked at build time: `#rgb`, `#rgba`, `#rrggbb`,
`#rrggbbaa`, the CSS/SVG names rdil knows (`"steelblue"`), or `"transparent"`.
Alpha is the **last** pair, as in CSS: `"#a58cffa0"` is the chart's violet at
about 60%. Some toolkits read an eight-digit colour the other way round (`#aarrggbb`),
and the trap is real -- the first draft of this guide's sample wrote
`"#a0a58cff"` out of habit and got a teal gradient where a violet one was
meant, with no error, because that is a valid colour too. An app ported from
A port can say `argb_colors: true` in `build.rs`'s `Options` to read its own files alpha first (the
controls rdil ships always read CSS's). A misspelt colour *name* is a compile
error, not black.

---

## 4. Step 2: opacity, transforms and motion

The bars should grow in when the card appears, and tapping one should dim the
others. Both could be done by animating `height` and `color` -- but every frame
of a height animation runs layout again. **Opacity and transforms are not
layout**: they change what comes out of the draw list and where a pointer
lands, never the size or place layout gave an element. They are what to
animate.

![Step 2: the bars with one picked and the others dimmed](images/graphics/step2.png)

```dil fragment
// samples/graphicsguide/ui/step2_motion.dil (the parts that changed)
MovingBars : Rectangle {
    id: root
    property int selected: -1
    // 0 to 1 once, when the card first shows.
    property real grow: 0

    NumberAnimation on grow { from: 0; to: 1; duration: 700; easing.type: Easing.OutCubic }

    Text {
        x: 16; y: 14
        text: root.selected < 0 ? "Tap a bar" : "Day {root.selected + 1}: {root.values[root.selected]} min"
        color: "#e8e4f0"
        pixelSize: 16
    }

    Row {
        x: 16; y: 46
        height: 150
        spacing: 8

        for v[i] in root.values {
            Rectangle {
                id: bar
                width: 34
                height: v / root.maxValue * 150
                alignment: "end"
                topLeftRadius: 8
                topRightRadius: 8
                gradient: Gradient {
                    GradientStop { position: 0; color: "#a58cff" }
                    GradientStop { position: 1; color: "#4b3a99" }
                }

                // Scaled about its own bottom edge, so it rises from the baseline.
                transform: Scale { origin.y: bar.height; yScale: root.grow }

                opacity: root.selected < 0 || root.selected == i ? 1 : 0.35
                animate opacity { duration: 200ms; easing: ease-out }

                onClicked: root.selected = root.selected == i ? -1 : i
            }
        }
    }
}
```

- **`NumberAnimation on grow`** is a value source: it starts by itself and
  moves `grow` from 0 to 1 once. `grow` is an ordinary property, and every bar
  reads it.
- **`transform: Scale { origin.y: bar.height; yScale: root.grow }`** squashes
  each bar towards its own bottom edge. A transform can be `Scale`,
  `Rotation`, `Translate` or `Matrix4x4`, or a list of them
  (`transform: [Translate { x: 30 }, Rotation { angle: 15 }]`, applied last
  first). Their numbers are bindings and animate like anything else.
- **`rotation`, `scale` and `transformOrigin`** are the one-line forms:
  `rotation: 30` turns clockwise about `transformOrigin` (`Item.Center` by
  default; `Item.Bottom`, `Item.TopLeft` and the rest).
- **`opacity`** multiplies down the tree. Without a layer it is applied to
  each vertex, so two overlapping children of a half-transparent element show
  through each other -- exactly the behaviour without `layer.enabled`, and
  the difference is shown in step 7.
- **`animate opacity { duration: 200ms; easing: ease-out }`** animates every
  change of the property from where it is on screen to its new value. It is
  rdil's short form of a `Behavior on opacity { NumberAnimation { ... } }`, which
  also works; `animate` is allowed inside a repeated block, a `Behavior` is not
  yet.
- **Taps follow what is drawn.** A pointer is mapped back through each
  element's transform before it is tested, so a tap lands on the bar as it is
  drawn now, grown or not.

`opacity: 0` also takes an element, and what is inside it, out of hit testing:
what cannot be seen is not pressed. (Other toolkits differ: there an item at opacity 0
still takes pointer events, and only `visible: false` or `enabled: false` stops them.)

A transformed element still keeps its layout box, and `clip: true` under a
rotation clips to the *axis-aligned box around* the turned rectangle (a
scissor cannot turn). Add `layer.enabled: true` and the element is drawn
upright into a texture first, so its clip follows the turned edges exactly.

---

## 5. Pictures: Image, SVG icons, nine-slice, animation

The chart has no pictures yet; step 7 puts an icon and a thumbnail in its
header. This section is the whole picture story, because an app has more
pictures in it than anything else.

### Where a picture comes from

```dil fragment
Image { source: "images/logo.png" }                        // a literal: read at build time
Image { source: on ? "images/on.png" : "images/off.png" }  // worked out while running
Image { source: "file://{coverPath}" }                     // a file the app has
Image { source: "https://example.com/a.jpg" }              // the web (needs enable_image_urls)
Image { source: "image://covers/{bookId}" }                // a provider in Rust
```

- A **literal** `source` is read by rdilc, relative to the `.dil` file, and
  put in the binary -- as decoded pixels when that is small, or as the file to
  decode on first use. rdilc prints which it chose; `decode: "build"` or
  `decode: "load"` forces it. A missing file is a build error.
- A source **worked out while running** is read through the platform: from the
  APK's `assets/` on Android, from beside the `.dil` in the preview. rdilc
  packs every literal it saw; a picture that only a run-time string names has
  to be packed with `assets` in `[package.metadata.rdil]`.
- An **absolute path** or a `file://` URL reads a file the app downloaded or
  extracted. The format comes from the bytes, not the name.
- **`http(s)://`** is fetched on a worker once the app calls
  `rdil_net::image::enable_image_urls()` (with its rule for plain `http`).
- **`image://name/id`** goes to a provider the app registered in Rust
  (`rdil_ui::pictures::add_image_provider`, `add_image_bytes_provider`,
  `add_image_sized_provider`); see the reference's *Pictures from C++*.

### How a picture meets its box

Its natural size is its pixel size **read as dp** -- a 240x80 PNG is 240x80 dp
-- so it covers the same share of every screen. Give it a `width` and/or
`height` and say how it fills them:

| `fillMode` | |
| --- | --- |
| `Image.Stretch` (default) | the whole box, aspect and all |
| `Image.PreserveAspectFit` | as large as fits, centred |
| `Image.PreserveAspectCrop` | fills the box, the overflow cut off |
| `Image.Tile`, `TileVertically`, `TileHorizontally` | repeated |
| `Image.Pad` | its own size, once |

`horizontalAlignment` / `verticalAlignment` place it when it does not fill,
`mirror: true` flips it, `smooth: false` draws it unfiltered (pixel art, QR
codes), and `mipmap: true` keeps a big picture drawn small from shimmering.
Remember that `alignment` defaults to `"stretch"`: an Image in a row fills the
row's height unless told otherwise.

### Decode small, decode off the frame thread

Two properties matter more than any other for memory and smoothness:

```dil fragment
Image {
    source: "file://{coverPath}"
    asynchronous: true          // decoded on a worker; the frame never waits
    sourceSize.width: 96        // decode to about 96 px wide, not 4000
    fillMode: Image.PreserveAspectCrop
    visible: status == Image.Ready
}
```

- **`sourceSize`** is the size to *decode at*. A 4000x3000 photo in a 96 dp
  thumbnail with `sourceSize.width: 96` costs a fraction of the decode time and
  of the memory; the JPEG decoder shrinks inside the transform and never builds
  the full picture. Give one dimension and the other follows the aspect.
- **`asynchronous: true`** decodes on a worker. A 1600x1200 JPEG costs about
  165 ms to decode on a mid-range phone -- ten missed frames if it is decoded
  where the frame is drawn. The Image is `Loading` and 0x0 until it lands; the
  layout runs again by itself when it does.
- `status` is `Image.Null`, `Ready`, `Loading` or `Error`; `naturalWidth`
  and `paintedWidth` say what was decoded and what was drawn.

Pictures found while running are kept in a cache with a budget (64 MB of
decoded pixels by default; `rdil_ui::pictures::set_image_cache_budget()` to change it), least
recently shown first out. Two Images with the same path *and* `sourceSize`
share one picture.

### Formats

PNG, JPEG (baseline and progressive) and GIF are rdil's own decoders, always
available. **WebP, AVIF and HEIC are opt-in**, one feature each in the app's
`Cargo.toml`, because AVIF alone is about 520 KB:

```toml
# Cargo.toml
[features]
default = ["image_webp", "image_avif", "image_heic"]
image_webp = ["rdil/image_webp"]
image_avif = ["rdil/image_avif"]
image_heic = ["rdil/image_heic"]
```

A literal `.webp` in an app that did not ask is a build error naming the feature.
HEIC is decoded by the platform (Android 9+, Apple's ImageIO, Windows WIC with
the Store extensions; not on Linux). `samples/imageformats` shows them side by
side.

### SVG icons are compiled, not decoded

A `.svg` source is turned by rdilc into a table of paths at build time and drawn
as vector geometry at whatever size it is given -- sharp at 16 dp and at 128,
no texture, a few hundred bytes per icon. A `tint` **replaces** an SVG's
colours (keeping its alpha), so one file serves in every colour:

```dil fragment
Image { source: "icons/trend.svg"; width: 22; height: 22; tint: "#f0c05a" }
```

On a PNG, `tint` *multiplies* instead. rdilc compiles paths, basic shapes,
strokes, fills, opacity, transforms and `viewBox`, and **refuses by name**
gradients, `text`, `clipPath`, masks, filters, dashes and `use` -- an icon that
would draw wrong is a build error with the file and line. An icon named by a
string built at run time (`"icons/{name}.svg"`, a control's `icon.source`) needs
its directory listed: `icons = ["ui/icons"]` in `[package.metadata.rdil]`.

### Nine-slice and animated pictures

```dil fragment
BorderImage {
    source: "images/panel9.png"
    border.left: 16; border.top: 16; border.right: 16; border.bottom: 16   // in the picture's pixels
    horizontalTileMode: BorderImage.Repeat
}

AnimatedImage { source: "images/spin.gif"; playing: root.page == 4 }      // GIF, animated WebP, AVIF sequence
```

An `AnimatedImage` decodes one frame ahead on a worker into a single canvas, so
a long GIF costs one frame's memory, not one per frame. Stop it (`playing:
false`) when it cannot be seen: a screen with nothing moving draws nothing.

### Pictures out: saving what is drawn

DIL's `dil::grab_to_file(item, path, w, h, done)` draws any element off screen at the
screen's density and writes a PNG or JPEG by the file's extension -- an export button for
the chart. rdil does not have it yet; `rdil_image::encode::encode_png` / `encode_jpeg`
write pixels the app has.
A Canvas has `toDataURL()` and `save(path)` of its own (section 8).

---

## 6. Step 3: a line as a Shape

Bars were easy because every bar is a box. A line chart is not: it needs a
path through the points, an area under it, and a grid. That is a `Shape`.

![Step 3: a line chart with a dashed grid and a gradient area](images/graphics/step3.png)

A `Shape` holds one or more `ShapePath`s. Each path is filled with `fillColor`
(or `fillGradient`), stroked with `strokeColor` and `strokeWidth`, or both, and
is made of path elements written inside it in order. Coordinates are the
Shape's own dp, from its top-left corner. And -- the point of a Shape --
**every number in it is a binding**.

```dil
// samples/graphicsguide/ui/step3_line.dil
LineChart : Rectangle {
    id: root
    property list<real> values: [12, 18, 15, 24, 30, 27, 34]
    property real maxValue: 40
    // The plot's own box, in dp, inside the card.
    property real plotW: 296
    property real plotH: 140

    width: 328
    height: 220
    radius: 16
    color: "#1f1d26"
    border.width: 1
    border.color: "#2e2a3a"

    function px(i: int) -> real { return i * plotW / (values.length - 1) }
    function py(v: real) -> real { return plotH - v / maxValue * plotH }

    function line() -> list<point> {
        let pts: list<point> = []
        for i in 0..values.length {
            pts.append(Dil.point(px(i), py(values[i])))
        }
        return pts
    }

    // The line, closed down to the baseline.
    function area() -> list<point> {
        let pts = line()
        pts.append(Dil.point(plotW, plotH))
        pts.append(Dil.point(0, plotH))
        return pts
    }

    // Four horizontal grid lines, each a contour of its own.
    function grid() -> list<list<point>> {
        let rows: list<list<point>> = []
        for k in 0..4 {
            let y = plotH * k / 4
            rows.append([Dil.point(0, y), Dil.point(plotW, y)])
        }
        return rows
    }

    Text { x: 16; y: 14; text: "Roast time, minutes"; color: "#e8e4f0"; pixelSize: 16 }

    Shape {
        x: 16; y: 56
        width: root.plotW
        height: root.plotH

        ShapePath {
            strokeColor: "#3a3548"
            strokeWidth: 1
            fillColor: "transparent"
            strokeStyle: ShapePath.DashLine
            dashPattern: [3, 3]
            PathMultiline { paths: root.grid() }
        }

        ShapePath {
            strokeColor: "transparent"
            fillGradient: LinearGradient {
                x1: 0; y1: 0
                x2: 0; y2: root.plotH
                GradientStop { position: 0; color: "#a58cffa0" }
                GradientStop { position: 1; color: "#a58cff00" }
            }
            PathPolyline { path: root.area() }
        }

        ShapePath {
            strokeColor: "#c9b8ff"
            strokeWidth: 3
            fillColor: "transparent"
            joinStyle: ShapePath.RoundJoin
            capStyle: ShapePath.RoundCap
            PathPolyline { path: root.line() }
        }
    }
}
```

The rdil style here is worth pausing on:

- **Functions build the geometry; bindings call them.** `line()`, `area()` and
  `grid()` are ordinary rdil functions. rdilc works out what each one reads --
  `values`, `plotW`, `plotH`, `maxValue` -- so `path: root.line()` is
  recomputed exactly when one of those changes, and never otherwise. There is
  no "invalidate" call to forget.
- **Locals are typed and mutable** (`let pts: list<point> = []`,
  `pts.append(...)`); a function used by a binding may change its own locals but
  not the component's properties -- that is a handler's job.
- **Draw order is written order.** The grid, then the area, then the line on top.
- **Both colours default to white**: `"transparent"` is how a path
  says "stroke only" or "fill only".
- **A Shape has no natural size.** It is a window onto coordinates, not a box
  around its contents; give it a `width` and `height` (or anchors).

### The path elements

| element | what it adds |
| --- | --- |
| `PathMove { x; y }` | starts a new contour without a line to it |
| `PathLine { x; y }` | a straight line |
| `PathQuad { x; y; controlX; controlY }` | a quadratic curve |
| `PathCubic { x; y; control1X; control1Y; control2X; control2Y }` | a cubic curve |
| `PathArc { x; y; radiusX; radiusY; useLargeArc; clockwise; xAxisRotation }` | an elliptical arc to a point |
| `PathAngleArc { centerX; centerY; radiusX; radiusY; startAngle; sweepAngle }` | an arc by angles (a gauge) |
| `PathRectangle { x; y; width; height; radius; topLeftRadius...; bevel }` | a (rounded) rectangle |
| `PathSvg { path: "M 0 0 L 10 10 ..." }` | an SVG path string |
| `PathPolyline { path: list<point> }` | a polyline from data |
| `PathMultiline { paths: list<list<point>> }` | several polylines, one contour each |
| `PathCurve { x; y }` | a Catmull-Rom curve through the points |
| `PathText { x; y; text; font.pixelSize; ... }` | the outlines of the glyphs |

A path starts at `startX`, `startY` (0, 0 unless given). A gauge needs only one
element:

```dil fragment
ShapePath {
    strokeColor: "#7a5af0"; strokeWidth: 10; fillColor: "transparent"
    capStyle: ShapePath.RoundCap
    PathAngleArc { centerX: 48; centerY: 48; radiusX: 40; radiusY: 40
                   startAngle: 135; sweepAngle: 270 * root.pct / 100 }
}
```

### Strokes, fills and gradients

- `capStyle`: `FlatCap` (default), `SquareCap`, `RoundCap`; `joinStyle`:
  `MiterJoin` (default), `BevelJoin`, `RoundJoin`; `miterLimit` is honoured
  exactly.
- `strokeStyle: ShapePath.DashLine` with `dashPattern` (on/off lengths **in
  stroke widths**) and `dashOffset`.
- `fillRule`: `OddEvenFill` (default) or `WindingFill`. A contour that crosses
  itself is cut at its crossings and filled by the rule, so a pentagram written
  as five lines has a hollow centre with odd-even and a solid one with winding.
- `fillGradient:` takes `LinearGradient` (`x1,y1` to `x2,y2`), `RadialGradient`
  (focal circle to centre circle) or `ConicalGradient` (round a centre from an
  angle), with `spread: ShapeGradient.PadSpread / ReflectSpread / RepeatSpread`.
  These are exact per pixel -- drawn by a gradient shader, linked only when a
  screen uses one. (`LinearGradient`/`RadialGradient`/
  `ConicalGradient` *items* -- a box filled with a gradient -- exist too.)
- `preferredRendererType: Shape.CurveRenderer` on the Shape fills its colour
  fills on the GPU, by stencil and cover, instead of cutting them into
  triangles: for a fill of thousands of points that changes every frame. The
  fill is a small layer of its own; strokes and gradient fills are unchanged.

### Paths from data, with a repeated block

When the *number of paths* comes from data -- one series per line on a
multi-series chart -- a repeated block inside the Shape makes one ShapePath per
row:

```dil fragment
struct Series { points: list<point>, color: color }

Shape {
    width: 296; height: 140
    for s in root.series {
        ShapePath {
            strokeColor: s.color
            strokeWidth: 2
            fillColor: "transparent"
            PathPolyline { path: s.points }
        }
    }
}
```

### Taps on what is painted

A Shape is hit as a box by default. `containsMode: Shape.FillContains` makes a
tap count only inside a fill (by its rule) or within half a stroke of an
outline -- a pie slice, a map region.

---

## 7. Step 4: handles you can drag

Now the chart becomes an editor: a handle on every point, dragged up and down
to change its value. This is where declarative drawing pays off -- **the code
only changes the data**; the line, the area and the handles follow by
themselves.

![Step 4: the editable chart, with a handle on each point](images/graphics/step4.png)

```dil fragment
// samples/graphicsguide/ui/step4_handles.dil (the new parts)
EditableChart : Rectangle {
    id: root
    // ... values, maxValue, plotW, plotH, px(), py(), line(), area() as in step 3
    // The point being dragged, or -1.
    property int picked: -1

    // A y in the plot back to a value, kept on the chart.
    function valueAt(y: real) -> real {
        let v = (plotH - y) / plotH * maxValue
        return Math.max(0, Math.min(maxValue, Math.round(v)))
    }

    Text {
        x: 16; y: 14
        text: root.picked < 0 ? "Drag a point" : "Day {root.picked + 1}: {root.values[root.picked]} min"
        color: "#e8e4f0"
        pixelSize: 16
    }

    Item {
        id: plot
        x: 16; y: 56
        width: root.plotW
        height: root.plotH

        Shape {
            anchors.fill: parent
            // ... the area and the line from step 3
        }

        // One handle per value: a circle centred on its point.
        for v[i] in root.values {
            Rectangle {
                x: root.px(i) - 7
                y: root.py(v) - 7
                width: 14; height: 14; radius: 7
                color: i == root.picked ? "#f0c05a" : "#1f1d26"
                border.width: 3
                border.color: i == root.picked ? "#f0c05a" : "#c9b8ff"
                scale: i == root.picked ? 1.5 : 1
                animate scale { duration: 120ms; easing: ease-out }
            }
        }

        // The finger: the nearest point on press, its value while it moves.
        MouseArea {
            anchors.fill: parent
            anchors.margins: -12
            onPressed: {
                let i = Math.round((x - 12) / root.plotW * (root.values.length - 1))
                root.picked = Math.max(0, Math.min(root.values.length - 1, i))
                root.values[root.picked] = root.valueAt(y - 12)
            }
            onPositionChanged: {
                if root.picked >= 0 { root.values[root.picked] = root.valueAt(y - 12) }
            }
            onReleased: root.picked = -1
            onCanceled: root.picked = -1
        }
    }
}
```

The choices made here, and why:

- **One MouseArea for the whole plot, not one per handle.** A 14 dp circle is
  too small a target for a finger; the area picks the *nearest* point on press
  and keeps it for the gesture. `anchors.margins: -12` grows the area 12 dp
  past the plot on every side, so the end points and the extremes are easy to
  catch -- and the handler subtracts those 12 dp to get back to plot
  coordinates. `x` and `y` in a MouseArea handler are dp from its own corner.
- **The handler writes data, nothing else.** `root.values[root.picked] = ...`
  changes one element of the list in place. Everything drawn reads `values`
  through bindings, so the line, the area and the one handle that moved are
  recomputed; the six other handles are not touched.
- **`onCanceled`** matters: if a surrounding ScrollView takes the gesture over
  (the finger moved along it), the area hears a cancel, not a release.
- **The handles are Rectangles**, not part of the Shape, because each needs its
  own colour, scale animation and (if you wanted) its own tap. Mixing elements
  and paths like this is normal.

For a handle that should follow the finger freely in two dimensions, a
`DragHandler` on the handle itself is the other way:

```dil fragment
Rectangle {
    width: 24; height: 24; radius: 12
    DragHandler {
        xAxis.minimum: 0; xAxis.maximum: root.plotW - 24
        yAxis.minimum: 0; yAxis.maximum: root.plotH - 24
    }
}
```

It moves its target by writing `x` and `y` (replacing their bindings); with
`target: null` it moves nothing and you bind what it reports
(`translation.x`, `centroid.y`) yourself, which is what you want when the
position must stay a function of the data.

---

## 8. Step 5: the same chart on a Canvas

A Shape describes *what* the picture is. Sometimes it is easier to say *how to
draw it*: labels at computed positions, a loop that decides what to draw as it
goes, code ported from an HTML canvas. That is a `Canvas`, which is an
Context2D -- all of it.

![Step 5: the chart drawn by onPaint, with axis labels](images/graphics/step5.png)

```dil
// samples/graphicsguide/ui/step5_canvas.dil
CanvasChart : Rectangle {
    id: root
    property list<real> values: [12, 18, 15, 24, 30, 27, 34]
    property real maxValue: 40
    property int picked: -1

    width: 328
    height: 220
    radius: 16
    color: "#1f1d26"
    border.width: 1
    border.color: "#2e2a3a"

    // Any change to the data asks for a new picture.
    onValuesChanged: chart.requestPaint()
    onPickedChanged: chart.requestPaint()

    Text { x: 16; y: 14; text: "Drawn by onPaint"; color: "#e8e4f0"; pixelSize: 16 }

    Canvas {
        id: chart
        x: 8; y: 44
        width: 312; height: 168

        onPaint: {
            let ctx = getContext("2d")
            ctx.reset()

            let left = 30
            let top = 8
            let w = width - left - 10
            let h = height - top - 22
            let n = root.values.length

            // Grid and labels.
            ctx.font = "11px sans-serif"
            ctx.textAlign = "right"
            ctx.textBaseline = "middle"
            ctx.lineWidth = 1
            for k in 0..5 {
                let y = top + h * k / 4
                ctx.strokeStyle = "#3a3548"
                ctx.beginPath()
                ctx.moveTo(left, y)
                ctx.lineTo(left + w, y)
                ctx.stroke()
                ctx.fillStyle = "#8f88a3"
                ctx.fillText("{Math.round(root.maxValue * (4 - k) / 4)}", left - 6, y)
            }
            ctx.textAlign = "center"
            ctx.textBaseline = "top"
            for i in 0..n {
                ctx.fillText("D{i + 1}", left + w * i / (n - 1), top + h + 6)
            }

            // The area under the line.
            let g = ctx.createLinearGradient(0, top, 0, top + h)
            g.addColorStop(0, "#a58cffa0")
            g.addColorStop(1, "#a58cff00")
            ctx.fillStyle = g
            ctx.beginPath()
            ctx.moveTo(left, top + h)
            for i in 0..n {
                ctx.lineTo(left + w * i / (n - 1), top + h - root.values[i] / root.maxValue * h)
            }
            ctx.lineTo(left + w, top + h)
            ctx.closePath()
            ctx.fill()

            // The line.
            ctx.strokeStyle = "#c9b8ff"
            ctx.lineWidth = 3
            ctx.lineJoin = "round"
            ctx.beginPath()
            for i in 0..n {
                let x = left + w * i / (n - 1)
                let y = top + h - root.values[i] / root.maxValue * h
                if i == 0 { ctx.moveTo(x, y) } else { ctx.lineTo(x, y) }
            }
            ctx.stroke()

            // The dots, the picked one larger.
            for i in 0..n {
                ctx.fillStyle = i == root.picked ? "#f0c05a" : "#c9b8ff"
                ctx.beginPath()
                ctx.arc(left + w * i / (n - 1), top + h - root.values[i] / root.maxValue * h,
                        i == root.picked ? 7 : 4, 0, Math.PI * 2)
                ctx.fill()
            }
        }

        MouseArea {
            anchors.fill: parent
            onClicked: {
                let n = root.values.length
                let i = Math.round((x - 30) / (chart.width - 40) * (n - 1))
                root.picked = Math.max(0, Math.min(n - 1, i))
            }
        }
    }
}
```

### When onPaint runs -- the one rule to learn

A Canvas is **retained**: what it draws stays drawn. `onPaint` runs
when the Canvas first shows, when its size changes (starting from an empty
picture), and after `requestPaint()` -- **not** every frame, and **not** when
something it reads changes. rdilc does not track what `onPaint` reads; that is
the price of imperative code. So the component says when to repaint:

```dil fragment
onValuesChanged: chart.requestPaint()
onPickedChanged: chart.requestPaint()
```

Forgetting this is the classic Canvas bug: the data changes and the picture
does not. Draws also **accumulate** -- each `onPaint` adds to the picture --
which is why it begins with `ctx.reset()` (or a full-size `clearRect`).
Drawing outside `onPaint` works too (`chart.getContext("2d")` from a tap
handler draws onto the kept picture, shown at the next frame) -- a sketch pad
is a Canvas with a MouseArea that only ever adds strokes.

### What the context has

| | |
| --- | --- |
| paths | `beginPath`, `moveTo`, `lineTo`, `quadraticCurveTo`, `bezierCurveTo`, `arc`, `arcTo`, `rect`, `roundedRect`, `ellipse`, `text`, `closePath`, `fill`, `stroke`, `clip`, `isPointInPath` |
| rectangles | `fillRect`, `strokeRect`, `clearRect` |
| state | `save`/`restore`, `reset`, `translate`, `scale`, `rotate` (radians), `setTransform`, `transform`, `globalAlpha`, `globalCompositeOperation` |
| lines | `lineWidth`, `lineCap`, `lineJoin`, `miterLimit`, `setLineDash`, `lineDashOffset` |
| styles | colours (`"#hex"`, names, `rgb()`, `rgba()`, `hsl()`), `createLinearGradient`, `createRadialGradient`, `createConicalGradient`, `createPattern` |
| text | `font` (CSS, `"bold 16px sans-serif"`), `textAlign`, `textBaseline`, `fillText`, `strokeText`, `measureText(s).width` |
| pictures | `drawImage(image, ...)` with a URL, an `Image`'s id or ImageData |
| pixels | `getImageData`, `putImageData`, `createImageData` |
| shadows | `shadowColor`, `shadowBlur`, `shadowOffsetX`, `shadowOffsetY` |

`globalCompositeOperation` takes the Porter-Duff modes (`source-over`,
`destination-out` for punching holes, `xor`, `copy`, ...) and the blend modes
(`multiply`, `screen`, `overlay`, ...). The Canvas itself has
`requestAnimationFrame(fnName)` for a drawing that moves (the name of one of the
component's functions, called with the time: milliseconds since the app's first
frame, as a `real`), `loadImage(url)` with
`onImageLoaded`, `toDataURL()` and `save(path)`.

The context is a value whose fields are the Canvas's state, and that state
persists between paints: a `fillStyle` set in one `onPaint` is still
set in the next. Coordinates are the Canvas's own dp.

### What a Canvas costs

The Canvas keeps what it drew as a list of operations and draws them into a
layer of its own every frame -- each operation's triangles made once and
copied after -- so a Canvas nobody repaints costs about a textured copy.
`onPaint` itself costs what the drawing does. Shadows, clips and compositing
modes that read what is underneath each put one operation in a layer of its
own: use them, but not hundreds per paint. `getImageData`, `toDataURL` and
`save` draw the list again and read it back, slowly and synchronously, as in a
browser.

**Shape or Canvas?** If the picture is a function of a few properties, a Shape
is less code, repaints only what changed, and needs no `requestPaint`. If it
is a procedure -- labels placed by measuring text, a variable number of
differently styled pieces, drawing that accumulates -- use a Canvas.

---

## 9. Step 6: painting in Rust with a native element

When the drawing lives in Rust already -- a graph engine shared with a desktop
app, a model with thousands of points, drawing you want to unit test -- the
app's own class can paint, as a painted item.

![Step 6: the chart drawn by Rust, with smooth curves](images/graphics/step6.png)

There are three files. First the **declaration**, in a `.dil` file of its own:

```dil as=chartview.dil
// samples/graphicsguide/ui/chartview.dil
native element ChartView : PaintedItem class "ChartView" header "chartview.h"
{
    property real maxValue: 40
    property color lineColor: "#c9b8ff"
    property int picked: -1
    function setValues(values: list<real>)
}
```

From it rdilc writes, in the `chartview` module, `ChartViewBase` with storage for each
property (and the painted item's own, `painted`), and a trait `ChartViewItem` with a
getter (`max_value()`), a setter that repaints when the value changes
(`set_max_value()`), a hook `property_changed(name)` you may override, `update()`, and
`paint()` and every declared function for you to write. The generated part looks like
this:

```rust
pub struct ChartViewBase {
    pub painted: rdil_ui::painted::PaintedBase,
    pub max_value: f64,
    pub line_color: Color,
    pub picked: i32,
}

pub trait ChartViewItem: Default + 'static {
    fn base(&self) -> &ChartViewBase;
    fn base_mut(&mut self) -> &mut ChartViewBase;
    /// The app's drawing, in the item's own dp coordinates.
    fn paint(&mut self, p: &mut rdil_ui::painted::Painter<'_>);
    /// After a property changed, before the repaint it asks for.
    fn property_changed(&mut self, _name: &str) {}
    /// Asks for the item to be drawn again: a change made from the app's code.
    fn update(&mut self) {
        self.base_mut().painted.update();
    }
    fn max_value(&self) -> f64 {
        self.base().max_value
    }
    fn set_max_value(&mut self, v: f64) -> bool {
        if self.base().max_value == v {
            return false;
        }
        self.base_mut().max_value = v;
        self.property_changed("maxValue");
        self.update();
        true
    }
    // ... line_color(), picked() alike
    /// `function setValues`: the app's.
    fn set_values(&mut self, values: Vec<f64>);
}
```

Note the **types**: a `real` is an `f64`, a `color` is a `Color`, a
`list<real>` is a `Vec<f64>`. And note a **rule rdilc enforces**:
a native element's *property* is a single value -- `int`, `real`, `bool`,
`string`, `color` or a `native type` -- so a list goes in through a *function*:

```
chartview.dil:8:5: error: a native element's property is an int, real, bool, string, color or native type
```

(The alternative is a `native type` -- an `Rc` to an app-owned Rust object
holding the data, which is what an app passes as `profileModel`.)

Then the **type**, in the file the declaration's `header "chartview.h"` names: rdilc
includes `chartview.rs` from beside the `.dil` as a module of `chartview`'s:

```rust
// samples/graphicsguide/ui/chartview.rs
use super::*;
use rdil_ui::painted::{ALIGN_RIGHT, ALIGN_VCENTER, Painter, PainterPath, Pen};
use rdil_render::path::{Cap, Join};

#[derive(Default)]
pub struct ChartView {
    base: ChartViewBase,
    values: Vec<f64>,
}

impl ChartViewItem for ChartView {
    fn base(&self) -> &ChartViewBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut ChartViewBase {
        &mut self.base
    }

    fn set_values(&mut self, values: Vec<f64>) {
        self.values = values;
        self.update(); // a change made from the app's code: ask for a frame
    }

    fn paint(&mut self, p: &mut Painter<'_>) {
        let (left, top) = (30.0f32, 8.0f32);
        let w = p.width() - left - 10.0;
        let h = p.height() - top - 22.0;
        let v = &self.values;
        let n = v.len();
        if n < 2 {
            return;
        }
        let max = self.max_value();
        let x = |i: usize| left + w * i as f32 / (n - 1) as f32;
        let y = |value: f64| top + h - (value / max) as f32 * h;

        // Grid: cosmetic lines (width 0 is one device pixel), and labels.
        let grid = Pen { color: Color::rgba(58, 53, 72, 255), width: 0.0, ..Pen::default() };
        p.set_font("", 11.0);
        for k in 0..=4 {
            let gy = top + h * k as f32 / 4.0;
            p.set_pen(grid);
            p.draw_line(left, gy, left + w, gy);
            p.set_pen(Color::rgba(143, 136, 163, 255));
            p.draw_text_in(0.0, gy - 8.0, left - 6.0, 16.0, ALIGN_RIGHT | ALIGN_VCENTER, &((max * (4 - k) as f64 / 4.0) as i32).to_string());
        }

        // The area under the line: filled, not stroked.
        let mut area = PainterPath::new();
        area.move_to(x(0), top + h);
        for (i, &value) in v.iter().enumerate() {
            area.line_to(x(i), y(value));
        }
        area.line_to(x(n - 1), top + h);
        area.close_subpath();
        p.fill_path(&area, Color::rgba(165, 140, 255, 70));

        // The line, as cubics through the points: smoother than step 3's polyline.
        let mut curve = PainterPath::new();
        curve.move_to(x(0), y(v[0]));
        for i in 1..n {
            let mx = (x(i - 1) + x(i)) / 2.0;
            curve.cubic_to(mx, y(v[i - 1]), mx, y(v[i]), x(i), y(v[i]));
        }
        let pen = Pen { color: self.line_color(), width: 3.0, cap: Cap::Round, join: Join::Round, ..Pen::default() };
        p.stroke_path(&curve, &pen);

        // The dots: brush and pen, the picked one larger.
        for (i, &value) in v.iter().enumerate() {
            let on = i as i32 == self.picked();
            p.set_pen(Pen::no_pen());
            p.set_brush(if on { Color::rgba(240, 192, 90, 255) } else { self.line_color() });
            let r = if on { 7.0 } else { 4.0 };
            p.draw_ellipse(x(i), y(value), r, r);
        }
    }
}
```


And the **screen** that uses it, like any element:

```dil
// samples/graphicsguide/ui/step6_painted.dil (abridged)
import "chartview.dil"

PaintedChart : Rectangle {
    id: root
    property list<real> values: [12, 18, 15, 24, 30, 27, 34]
    property int picked: 6

    // ... card as before
    Text { x: 16; y: 14; text: "Drawn by C++"; color: "#e8e4f0"; pixelSize: 16 } // the sample's text, as DIL's

    ChartView {
        id: chart
        x: 8; y: 44
        width: 312; height: 168
        picked: root.picked
        lineColor: "#7fe0c8"

        // The data goes in through the class's function: now, and on every change.
        Component.onCompleted: chart.setValues(root.values)

        TapHandler {
            onTapped: root.picked = (root.picked + 1) % root.values.length
        }
    }

    onValuesChanged: chart.setValues(root.values)
}
```

The build lists the `.dil` files; the Rust comes with `chartview.dil`, and the desktop
preview builds the same module:

```rust
// build.rs: the screens; chartview.rs comes in through chartview.dil's `header`
rdilc::build::app(&["main.dil", "ui/chartview.dil", "ui/step6_painted.dil" /* , ... */], &rdilc::build::Options::default());
```

### The Painter

`rdil_ui::painted::Painter` is an everyday painter's subset, in
the item's own dp:

| | |
| --- | --- |
| size | `width()`, `height()` |
| state | `set_pen(Pen)` / `set_pen(Color)` / `set_no_pen()`, `set_brush(Color)` / `set_no_brush()`, `set_font(family, pixel_size)`, `set_font_full(family, pixel_size, weight, italic)`, `set_opacity`, `save`/`restore`, `translate`, `set_clip_rect` |
| shapes | `draw_path` (brush then pen), `fill_path`, `stroke_path`, `draw_line`, `draw_polyline`, `draw_rect`, `fill_rect`, `draw_ellipse(cx, cy, rx, ry)` |
| text | `draw_text(x, baseline_y, s)`, `draw_text_in(x, y, w, h, flags, s)` with `ALIGN_LEFT/RIGHT/HCENTER/TOP/BOTTOM/VCENTER/CENTER`; `font_ascent`, `font_descent`, `font_height`, `text_width` |
| paths | `PainterPath`: `move_to`, `line_to`, `quad_to`, `cubic_to`, `close_subpath`, `add_rect`, `add_ellipse` |

A `Pen`'s defaults are (width 1 dp, square cap, bevel join), and
**width 0 is a cosmetic one-pixel line**, whatever the density. Unlike
a painter, the brush is a colour only -- for a gradient fill, draw the gradient
part with a Shape or a Rectangle under the element.

### When does it paint?

A PaintedItem paints **on every frame the screen draws**: it is never put in a
paint cache (its picture might depend on anything). The generated setters call
`update()` when a value changes; Rust that changes what is drawn by any other
route -- new data in, as `setValues` above -- calls `update()` itself. A
property that only Rust sets is declared `readonly property` and read back by
the screen. Signals (`signal imageSaved()`) are raised with `emit_imageSaved()`
from Rust and handled in rdil as `onImageSaved:`; to save the drawing as a file,
give the element a function that encodes what it drew (rdil has no `grab_to_file` yet).

---

## 10. Step 7: layers, shadows, glows and rounded clips

So far everything has been drawn straight into the frame. A **layer** draws an
element and everything in it into a texture of its own first, and then draws
the texture where the element was. That one step is what makes shadows, blurs,
colour effects, masks, blend modes, exact rotated clips and group opacity
possible.

![Step 7: a shadowed card with a glowing line; below, opacity without and with a layer](images/graphics/step7.png)

```dil fragment
// samples/graphicsguide/ui/step7_layers.dil (abridged)
Rectangle {
    width: 328
    height: 220
    radius: 16
    color: "#1f1d26"

    // The card's shadow: its own shape, blurred, moved and tinted.
    layer.enabled: true
    layer.effect: Layer.Shadow
    layer.radius: 14
    layer.offsetY: 6
    layer.color: "#000000c0"

    // A vector icon, tinted: one file serves in every colour.
    Image {
        x: 16; y: 14
        width: 22; height: 22
        source: "icons/trend.svg"
        tint: "#f0c05a"
    }
    Text { x: 46; y: 16; text: "This week"; color: "#e8e4f0"; pixelSize: 16 }

    // A picture with rounded corners: clipRadius clips through a layer.
    Image {
        x: 272; y: 10
        width: 40; height: 30
        source: "images/stripes.png"
        fillMode: Image.PreserveAspectCrop
        clipRadius: 8
    }

    Shape {
        x: 16; y: 76
        width: root.plotW
        height: root.plotH

        // The glow: the line's own shape, blurred and tinted, under it.
        layer.enabled: true
        layer.effect: Layer.Shadow
        layer.radius: 8
        layer.color: "#a58cffe0"

        ShapePath {
            strokeColor: "#e6dcff"
            strokeWidth: 3
            fillColor: "transparent"
            joinStyle: ShapePath.RoundJoin
            capStyle: ShapePath.RoundCap
            PathPolyline { path: root.line() }
        }
    }
}
```

- **`Layer.Shadow`** draws the element's own alpha, blurred by `layer.radius`,
  moved by `layer.offsetX`/`offsetY` and tinted `layer.color`, *under* the
  element. On a card that is a drop shadow.
- **A Rectangle's shadow can cost no layer.** On a plain card -- one fill
  colour, nothing inside reaching past its frame or casting a shadow of its
  own, full opacity -- the shadow is worked out per pixel under the card and
  there is no layer at all. This one keeps its layer: the Shape inside it has a
  shadow of its own. Fade a plain card, or give it a gradient, and it goes back
  through the layer too, looking the same.
- **`RectangularShadow`** is a shadow of a box by itself, a CSS `box-shadow` as
  an element -- `anchors.fill: card`, `offset.y`, `blur`, `spread`, `radius`,
  `color` -- drawn per pixel.
- **A shadow with no offset is a glow.** On the line's Shape, with a light
  tint, the same effect makes the line glow -- no shader needed.
- **`clipRadius: 8`** clips an element and everything in it to its frame with
  rounded, anti-aliased corners (`topLeftClipRadius` and the other three for
  one corner). It is a rdil extension: plain `clip: true` stays square, as in
  elsewhere, and is cheaper (a scissor rectangle, no layer).
- **Group opacity.** The lower half of the picture is two discs at
  `opacity: 0.5`. On the left, without a layer, each disc is faded separately,
  so the overlap shows both. On the right, with `layer.enabled: true`, the
  group is drawn first and faded as one picture:

  ```dil fragment
  Item {
      width: 140; height: 100
      opacity: 0.5
      layer.enabled: true          // remove this line for the left-hand picture
      Rectangle { x: 0; y: 10; width: 80; height: 80; radius: 40; color: "#f05a7a" }
      Rectangle { x: 50; y: 10; width: 80; height: 80; radius: 40; color: "#5a8af0" }
  }
  ```

  Fading a whole card or page in and out wants the layer; otherwise its
  background shows through its text as it fades.

### Every built-in layer effect

| `layer.effect` | does | reads |
| --- | --- | --- |
| `Layer.None` | the layer as drawn (default) | |
| `Layer.Blur` | Gaussian blur | `layer.radius` |
| `Layer.Shadow` | blurred, offset, tinted copy underneath | `layer.radius`, `offsetX`, `offsetY`, `color` |
| `Layer.InnerShadow` | a shadow inside the shape, from its edges | the same |
| `Layer.Colorize` | one hue, keeping lightness | `layer.color`, `layer.amount` 0..1 |
| `Layer.Brightness`, `Layer.Contrast` | towards white/black, away from/towards grey | `layer.amount` -1..1 |
| `Layer.Saturation` | -1 grey .. 1 twice as saturated | `layer.amount` |
| `Layer.Desaturate` | 0 unchanged, 1 grey | `layer.amount` |
| `Layer.ColorOverlay` | every pixel one colour, keeping alpha | `layer.color` |
| `Layer.Gamma` | gamma adjust | `layer.amount` |
| `Layer.OpacityMask` | through another element's alpha | `layer.maskSource: someId` |

All the numbers are bindings and animate; none of them is layout. The layer
grows by however far its effect reaches, so a blur or a shadow is not cut off
at the element's edge. A mask element is usually written `visible: false`; it
is still laid out over what it masks and drawn into its own layer for it.

### MultiEffect, for chains

`MultiEffect` comes in both forms: as `layer.effect`, and as an item that
draws another element (`source`) through the effects. It chains blur, colour,
mask and shadow in this order:

```dil fragment
Image {
    id: photo
    source: "images/photo.jpg"
    layer.enabled: true
    layer.effect: MultiEffect {
        blurEnabled: true
        blur: 0.4                       // of blurMax, 32 unless written
        saturation: -0.5
        shadowEnabled: true
        shadowHorizontalOffset: 6
        shadowVerticalOffset: 6
    }
}
MultiEffect { source: photo; anchors.fill: photo; colorization: 1; colorizationColor: "#00a0ff" }
```

### Blend modes and the other layer.* properties

`layer.blendMode` mixes the layer with what is under it: `Layer.Normal`, `Add`,
`Multiply`, `Screen`, `Lighten` cost a blend state; `Darken`, `Overlay`,
`SoftLight`, `HardLight`, `ColorDodge`, `ColorBurn`, `Difference`, `Exclusion`,
`Hue`, `Saturation`, `Color` and `Luminosity` run a shader that reads a copy
of the backdrop (more expensive: a copy per blended layer).

`layer.textureSize: Dil.size(w, h)` renders the layer at that many pixels -- a
layer scaled up 3x is blurry unless its texture is 3x too. `layer.smooth:
false`, `layer.mipmap: true` and `layer.sourceRect` are as usual. `layer.samples`,
`format`, `wrapMode` and the rest are accepted and mean nothing.

`samples/gfx` (the graphics gallery) and `samples/effects` show every effect
and blend mode on one screen each.

---

## 11. Step 8: a shader of your own

When no built-in effect does it, write the pixels yourself. A `ShaderEffect`
is a fragment shader, in GLSL ES 3.00, run over the element it is written in.
Here the plot is drawn plain white and a shader adds a tinted glow around the
line, brighter where a band sweeps across -- a "live" look.

![Step 8: a custom glow shader with a sweeping band](images/graphics/step8.png)

```dil fragment
// samples/graphicsguide/ui/step8_shader.dil (abridged)
GlowChart : Rectangle {
    id: root
    // Where the bright band is, 0 to 1 across the plot (and a little past).
    property real sweep: 0.5

    NumberAnimation on sweep { from: -0.2; to: 1.2; duration: 2400; loops: Animation.Infinite }

    // The element the shader runs over: the plot, with room round it for the glow.
    Item {
        x: 4; y: 60
        width: root.plotW + 24
        height: root.plotH + 24

        Shape {
            x: 12; y: 12
            width: root.plotW
            height: root.plotH
            ShapePath {
                strokeColor: "#ffffff"
                strokeWidth: 2.5
                fillColor: "transparent"
                joinStyle: ShapePath.RoundJoin
                capStyle: ShapePath.RoundCap
                PathPolyline { path: root.line() }
            }
        }

        ShaderEffect {
            glowColor: "#a58cff"
            spread: Dil.vector2d(7 / (root.plotW + 24), 7 / (root.plotH + 24))
            phase: root.sweep
            fragment {
                uniform lowp vec4 glowColor;
                uniform vec2 spread;
                uniform float phase;
                void main()
                {
                    highp vec4 base = texture(source, dil_TexCoord0);
                    // How much line there is around this pixel: 16 taps, two rings.
                    highp float a = 0.0;
                    for (int k = 0; k < 8; k++) {
                        highp float t = float(k) * 0.7853982;
                        highp vec2 d = vec2(cos(t), sin(t)) * spread;
                        a += texture(source, dil_TexCoord0 + d).a;
                        a += texture(source, dil_TexCoord0 + d * 0.5).a;
                    }
                    a = a / 16.0;
                    // The band: 1 at `phase`, fading out over a tenth of the width.
                    highp float band = 1.0 - smoothstep(0.0, 0.1, abs(dil_TexCoord0.x - phase));
                    highp float glow = clamp(a * (2.2 + 4.0 * band), 0.0, 1.0);
                    // Premultiplied in, premultiplied out: tint the line by the band too.
                    highp vec4 line = vec4(mix(base.rgb, glowColor.rgb * base.a, 0.35 * (1.0 - band)), base.a);
                    fColor = line + vec4(glowColor.rgb, 1.0) * glow * (1.0 - base.a);
                }
            }
        }
    }
}
```

### How a ShaderEffect is wired

- **Where it runs.** Writing a ShaderEffect inside an element turns that
  element's layer on; the shader then runs over every pixel of the element's
  frame. `source` is the layer (the element as drawn, children and all), and
  `dil_TexCoord0` runs from 0,0 at its top-left to 1,1 at its bottom-right. The
  colour goes to `fColor`. **The shader cannot draw outside the frame**, which
  is why the plot sits in an `Item` 12 dp larger on every side: room for the glow.
- **The code goes in a `fragment { }` block**, taken whole by rdilc -- GLSL is
  braces all the way down, and in a string every one would be read as
  interpolation. No `#version` line.
- **Uniforms are properties.** Each `uniform` the shader declares becomes a
  property of the ShaderEffect with the same name, and can be bound and
  animated: `float` takes a real, `vec2` a `Dil.vector2d` / `point` / `size`,
  `vec4` a `color` or a `rect`, up to 64 bytes in all. A shader that declares
  none can use `u0` .. `u7`, eight floats (not both).
- **Textures.** Up to three `uniform sampler2D`s take an `Image`'s id (its
  picture) or any element's id (drawn into a layer of its own for the shader).
  Through a `ShaderEffectSource { sourceItem: id; hideSource: true }` the item
  is drawn *only* for the shader.
- **Premultiplied in and out.** What `source` holds is premultiplied, and what
  the shader writes must be too. The glow above passes an opaque colour and
  applies its strength itself -- `vec4(rgb, 1.0) * amount` is premultiplied by
  construction -- and mixes the line's own colour against `glowColor.rgb *
  base.a`, not `glowColor.rgb`. Getting this wrong shows as dark fringes or
  over-bright edges.
- **Animation is just a bound uniform.** `phase: root.sweep`, and
  `NumberAnimation on sweep` drives it. Because the whole chain is bindings,
  the screen draws only while the animation runs; a still uniform costs
  nothing.

### One shader, four backends

The same GLSL runs everywhere because rdilc **translates it at build time**: to
HLSL for Direct3D 11 on Windows (compiled with `fxc`, nothing compiled at run
time), to SPIR-V for Vulkan, and to Metal Shading Language for Apple. The
translator covers the language shaders are written in -- `float`/`int`/`bool`,
`vec2`..`vec4`, swizzles, operators, `if`/`for`/`while`, your own functions,
the usual built-ins (`mix`, `clamp`, `smoothstep`, `step`, `fract`, `mod`,
`sin`, `cos`, `pow`, `dot`, `length`, `normalize`, ...) and `texture()`. **Matrix
types (`mat2`..`mat4`) are not supported in a fragment shader** and are a build
error naming the line -- on every target, so an Android-only build cannot hide
a shader the Windows build will refuse. A shader that compiles but fails on a
driver is reported once (logcat, the preview's console) and the element is
drawn without it.

Where Direct3D's compiler would compute something else than GLSL says, rdilc
writes the HLSL another way, so the picture is the same: a `do`-`while` left
by `break` or `return`, integer constants that wrap (`100000 * 100000`,
`6u - 4000000000u`), unsigned `/` and `%` of numbers past 2^31, `roundEven()`
of a constant and `step()` multiplied up in a loop all go through forms `fxc`
compiles right. Two things it cannot do are
refused or left to you: a call of a function inside an argument of the same
function after its own `out` parameter is a build error (put the inner call
in a variable), and a comparison of a value with itself beside another one of
it (`x <= x && x > b`) is folded wrongly by `fxc` -- write what you mean.

### A vertex stage, for shapes that move

A `vertex { }` block and `mesh: GridMesh { resolution: Dil.size(w, h) }` add a
vertex shader over a grid of cells -- a ripple, a flag, a page curl. Positions
(`dil_Vertex`) are in dp; `dil_Matrix` places them:

```dil fragment
Rectangle {
    width: 300; height: 70
    color: "#7a5af0"
    Text { x: 20; y: 20; text: "vertex shader + GridMesh"; color: "white"; pixelSize: 18 }
    ShaderEffect {
        phase: 1.2
        amp: 6
        mesh: GridMesh { resolution: Dil.size(30, 4) }
        vertex {
            uniform highp mat4 dil_Matrix;
            attribute highp vec4 dil_Vertex;
            attribute highp vec2 dil_MultiTexCoord0;
            varying highp vec2 dil_TexCoord0;
            uniform float phase;
            uniform float amp;
            void main()
            {
                dil_TexCoord0 = dil_MultiTexCoord0;
                highp vec4 p = dil_Vertex;
                p.y += sin(p.x * 0.05 + phase) * amp * (0.5 - abs(dil_MultiTexCoord0.y - 0.5));
                gl_Position = dil_Matrix * p;
            }
        }
        fragment {
            void main() { fColor = texture(source, dil_TexCoord0); }
        }
    }
}
```

(The vertex stage may use `dil_Matrix`, a `mat4`; that one is provided.) This
example is from `samples/gfx`, which also has a ShaderEffect sampling an Image
and a hidden item through `ShaderEffectSource`. `layer.effect: ShaderEffect {
... }` is the same as writing the ShaderEffect inside the element.

---

## 12. Step 9: perspective

A `Rotation` about an axis other than z turns an element out of the plane, as
a perspective does (seen from 1024 dp away). With two faces it is a flip card:

![Step 9: the card mid-turn, in perspective](images/graphics/step9.png)

```dil
// samples/graphicsguide/ui/step9_flip.dil
FlipCard : Item {
    id: root
    property bool flipped: false
    property real angle: flipped ? 180 : 0
    animate angle { duration: 600ms; easing: ease-in-out }

    width: 328
    height: 220

    Rectangle {
        anchors.fill: parent
        visible: root.angle < 90
        radius: 16
        color: "#2a2440"
        transform: Rotation { origin.x: 164; origin.y: 110; axis { x: 0; y: 1; z: 0 } angle: root.angle }
        Text { anchors.centerIn: parent; text: "Front: tap to turn"; color: "#e8e4f0"; pixelSize: 20 }
    }

    Rectangle {
        anchors.fill: parent
        visible: root.angle >= 90
        radius: 16
        color: "#3a2a20"
        transform: Rotation { origin.x: 164; origin.y: 110; axis { x: 0; y: 1; z: 0 } angle: root.angle - 180 }
        Text { anchors.centerIn: parent; text: "Back: 34 min best"; color: "#f0c05a"; pixelSize: 20 }
    }

    TapHandler { onTapped: root.flipped = !root.flipped }
}
```

- The back is turned **half a turn further** (`angle - 180`) than the front, so
  when it faces the viewer it reads the right way round; each face shows only
  while it faces forward. This is what `Flipable` does, written out.
- An element in perspective is drawn flat into a layer, then drawn back through
  the projection as a grid of small cells. Taps are mapped back through the
  projection too, so they land on the turned card.
- `transform: Matrix4x4 { matrix: Dil.matrix4x4(...) }` applies a matrix as
  given (its z dropped), for a projection of your own.
- `axis { x; y; z }` and `axis: Dil.vector3d(0, 1, 0)` are the same.

---

## 13. What it costs: the renderer, caches and the expensive things

A phone has a fast GPU and a slow budget: 8 ms for everything at 120 Hz, and
every frame drawn costs battery. rdil's renderer is built so that **a screen
pays for what changes, not for what is on it**. Knowing how lets you keep it
that way.

### What happens to a frame

1. **Nothing changed?** Nothing is drawn or shown. An app with nothing moving
   draws zero frames -- which is why a hidden page's spinner stops animating
   (`visible` reads false on a page that is not up) and why you should stop an
   `AnimatedImage` or a looping animation nobody can see.
2. **Paint caches.** A subtree whose drawing has not changed is replayed from a
   recording, moved to wherever it is now, instead of painted. rdilc marks the
   subtrees it can prove static; any other container gets a recording once it
   has drawn the same twice running. A scrolled list replays its rows.
   PaintedItems, ScrollBar fades and anything holding a layer or a shader
   variant are never recorded.
3. **Partial redraw.** The draw list is hashed in 32-pixel tiles; only tiles
   whose hash changed are drawn, and the compositor is told the damage
   (`eglSwapBuffersWithDamage` on Android, `Present1` with dirty rects on D3D11).
   A blinking caret redraws a sliver of the screen.
4. **Layer caches.** A layer whose inputs hash the same as last frame is reused
   as a texture: a shadowed card that does not change costs one textured quad.

### What is cheap

- Rectangles, rounded or not, gradients, borders, text: geometry in the one
  big batch.
- `opacity`, `rotation`, `scale`, `transform`, `x`/`y` changes: no layout, a
  cached subtree replays at its new place.
- SVG icons: vector geometry, no texture.
- A Shape whose bindings did not change: its path is not rebuilt, and its
  subtree replays from the paint cache like any other.
- An idle Canvas: a copy of its operations.

### What costs, and what to do about it

| expensive | why | instead |
| --- | --- | --- |
| animating `width`/`height`/anchors | layout runs every frame | animate `scale`/`transform`, or `opacity` |
| a big picture decoded on the frame | 100+ ms per photo | `asynchronous: true` + `sourceSize` |
| many layers that change every frame | a texture each, redrawn | one layer around the group; effects on the static part |
| a wide blur | passes over the texture (at half, quarter... resolution) | smaller `layer.radius`; blur once and keep it still |
| a backdrop blend mode (`Overlay`, `Hue`, ...) | a copy of what is underneath per layer | the fixed-function ones (`Multiply`, `Screen`, `Add`) |
| a ShaderEffect with many texture taps | per-pixel cost x frame size | fewer taps, a smaller element, still uniforms |
| a Canvas that repaints every frame | `onPaint` re-runs and re-tessellates | a Shape with bindings, or `requestAnimationFrame` only while moving |
| a PaintedItem on a busy screen | paints every frame drawn, never cached | keep it small; `update()` only when data changes |
| a Shape path with thousands of points | flattened and tessellated on change | decimate to the pixels shown; split static from moving parts; or `preferredRendererType: Shape.CurveRenderer`, which fills on the GPU |
| text under an animated `scale` | the glyphs are pictures at the laid-out size, stretched | `renderType: Text.DilRendering`: distance-field glyphs, sharp at any scale |

### Measuring instead of guessing

- `rdil_render::gpu::d3d11::last_stats()` (and the other backends') -- layers drawn, layers taken from the cache, and
  effect passes in the last frame.
- The preview's `--shot` prints what the paint caches did; `--check-paint`
  paints every replayed subtree afresh and reports any that differ (a missing
  repaint mark in your Rust).
- `--frame-time 16ms --frames N` makes animations deterministic for shots;
  `--renderer gl` draws with OpenGL instead of Direct3D 11, to compare (step
  8's shader comes out pixel-identical on both). `--set step=2` sets a
  property and `--tap x,y` taps -- in *device* pixels, counted from the top of
  the simulated status bar, so a point at (x, y) dp is `x * 2.8125, 125 + y *
  2.8125` on the default moto g86. `tools/docs-guides/graphics/shots.ps1` is
  how this guide's pictures were taken.
- On a phone: `adb shell setprop debug.dil.frames 1` logs how many frames were
  partial or skipped and how much of the screen they drew;
  `debug.dil.partial 0` and `debug.dil.dyncache 0` turn the optimisations off
  to see what they save.
- `docs/debugging/DEBUGGING_A_LAYOUT_BUG.md` and
  `DEBUGGING_MEMORY_ON_ANDROID.md` for the inspector and the heap.

### What it costs in size

Each feature is its own translation unit or shader variant, linked only when a
screen uses it. Measured on the arm64 `libmain.so`: the whole graphics set
(dashes, gradients, layers, effects, ShaderEffect, Canvas, perspective) added
9.3 KB to `samples/blank`, which uses none of it, and 14 KB to
`samples/effects`. WebP adds 29 KB, HEIC 6 KB, AVIF about 520 KB. This
guide's sample, which uses almost everything, is a 356 KB APK.

### Graphics context loss

On Android the GL context goes away whenever the window does (every
rotation, every trip to the background). The host calls
`graphics_lost()`; rdil forgets its GPU objects and re-uploads atlases,
pictures and layers from the pixels it kept. App code holding no GPU objects of
its own -- which is all app code that sticks to the elements above -- has
nothing to do.

---

## 14. Choosing a tool, and the mistakes everyone makes once

### Choosing

- **Is it a box?** `Rectangle` (or a container's own background). Per-corner
  radii, per-side borders and gradients cover cards, pills, tabs, bars,
  dividers and progress tracks.
- **Is it a picture somebody drew?** `Image`. Icons as SVG, tinted; photos with
  `sourceSize` and `asynchronous`.
- **Is it geometry that follows data?** `Shape`: every number a binding, the
  repaint automatic.
- **Is it a procedure?** `Canvas`: loops, measured text, accumulating strokes,
  ported HTML canvas code. Remember `requestPaint()`.
- **Is the drawing code Rust already, or heavy?** A native `PaintedItem`.
- **Does it need to look like a photo editor did it?** A layer effect or
  `MultiEffect`; only then a `ShaderEffect`.

### The mistakes

- **A Canvas that never updates.** `onPaint` does not track what it reads:
  call `requestPaint()` from the `on...Changed` handlers of what it draws.
- **A Canvas that keeps drawing over itself.** Start `onPaint` with
  `ctx.reset()`.
- **A Shape that is not there.** It has no natural size: give it `width` and
  `height`.
- **A shape filled white.** Both `fillColor` and `strokeColor` default to
  white; write `"transparent"` for the one you do not want.
- **Dashes the wrong length.** `dashPattern` is in stroke widths, not dp.
- **An Image stretched in a row.** `alignment` defaults to `"stretch"`; give it
  a `height` or another alignment.
- **A 12-megapixel photo in a list row.** `sourceSize.width` to the row's size,
  `asynchronous: true`.
- **A colour that is half wrong.** rdil reads `#rrggbbaa` (alpha last); others read
  `#aarrggbb`. Port such colours with `argb_colors: true` or swap the bytes.
- **A glow cut off at the edge.** Layer effects grow their layer, but a
  ShaderEffect draws only inside its element's frame: give it margins.
- **Dark fringes from a shader.** Its input and output are premultiplied.
- **`mat3` in a fragment shader.** Not supported by the translator; write the
  arithmetic out with vectors.
- **A list property on a native element.** Not allowed: pass the list through a
  function, or a `native type`.
- **Animating height to grow a bar.** Works, but runs layout every frame;
  `transform: Scale` does not.
- **A spinner on a hidden page.** Bind `running`/`playing` to `visible` (rdil's
  own controls do), or the screen keeps drawing.

### Where to look next

- [`REFERENCE.md`](REFERENCE.md): *Pictures*, *Shapes*, *Canvas*, *Layers
  and effects*, *Opacity and transforms*, *The renderer* -- every property.
- `samples/gfx` -- every graphics feature on one scrolling page;
  `samples/effects` -- the layer effects; `samples/icons` -- SVG icons from a
  directory; `samples/imageformats` -- every format side by side.
- [`docs/controls/`](controls/README.md) -- the controls, which are
  built from exactly the pieces in this guide (open `controls/common/*.dil`
  to see a Slider made of Rectangles and a ColorDialog's picker made of a
  ShaderEffect).
