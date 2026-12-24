# Performance and memory in rdil

What makes a rdil screen fast or slow, how to measure it, and how to fix it. The
guide follows one list screen from slow to fast in five steps. Every step was
built and measured, and the numbers in this guide are what the tools printed.

rdil is fast by default in ways interpreted toolkits are not. Bindings are compiled, layout is
incremental, unchanged subtrees replay a recording, and an idle screen draws
nothing at all. Because of that, the slow cases look different from what an interpreted-UI
developer expects. A screen is rarely slow because of "too many bindings". It is
slow because of **how much exists**, **what one write reaches**, and **what runs
on the frame thread**. This guide is about those three things.

Contents:

1. [The cost model on one page](#1-the-cost-model-on-one-page)
2. [The tools](#2-the-tools)
3. [The example: a contact list, measured](#3-the-example-a-contact-list-measured)
4. [Step 2: make only what is on screen](#4-step-2-make-only-what-is-on-screen)
5. [Step 3: weigh one row](#5-step-3-weigh-one-row)
6. [Step 4: what one write reaches](#6-step-4-what-one-write-reaches)
7. [Step 5: slow work off the frame thread](#7-step-5-slow-work-off-the-frame-thread)
8. [Layout](#8-layout)
9. [Paint: caches, partial redraw and what breaks them](#9-paint-caches-partial-redraw-and-what-breaks-them)
10. [Animation and frame pacing](#10-animation-and-frame-pacing)
11. [Memory](#11-memory)
12. [Startup](#12-startup)
13. [APK and binary size](#13-apk-and-binary-size)
14. [Checklist](#14-checklist)
15. [Where this guide's numbers come from](#15-where-this-guides-numbers-come-from)

Related guides, which this one links to rather than repeats:

- [`REFERENCE.md`](REFERENCE.md) is the reference. In particular see
  "How reactivity works", "Incremental layout", "The renderer" (paint caches,
  partial redraw, frame pacing), "The inspector" and "What this costs on the
  device".
- [`docs/debugging/DEBUGGING_MEMORY_ON_ANDROID.md`](debugging/DEBUGGING_MEMORY_ON_ANDROID.md)
  covers phone memory step by step: `dumpsys meminfo`, smaps, heapprofd, sizes
  from DWARF.
- [`docs/debugging/DEBUGGING_A_LAYOUT_BUG.md`](debugging/DEBUGGING_A_LAYOUT_BUG.md)
  covers a phone/preview round trip. Its §12 is a CPU profile with simpleperf.
- [`docs/SIZES.md`](SIZES.md) lists every sample's APK and binary sizes.

---

## 1. The cost model on one page

### A write is one OR; a frame re-evaluates only what is dirty

`rdilc` works out every binding's dependencies when it compiles, and it emits each
property's setter like this:

```rust
pub fn set_taps(&mut self, cx: &mut Cx, c: &Ctx, v: i32) {
    if self.taps == v {
        return;
    }
    self.taps = v;
    self.dirty.or_sparse(main_screen_g::MASKS[main_screen_g::S_taps]);
}
```

The mask is the **transitive** set of bindings that `taps` can change. Later in
the frame, `flush()` re-evaluates only the dirty ones, in dependency order, as
plain Rust. There is no dependency tracking while the app runs, no interpreter and
no signal fan-out. So:

- **A binding nobody's input changed costs nothing.** It is not checked and not
  re-evaluated.
- **A write that changes nothing costs one comparison** (`if (taps_ == v)
  return`).
- **A write that changes something costs whatever depends on it**, and only
  that. "Whatever depends on it" is the cost you control (§6).

A second mask (`kLayoutMask`) records which slots affect geometry. A colour
change repaints without a layout pass. A text change lays out, because a `Text`'s
width depends on its string.

### Idle is free

The host draws a frame only when something asked for one: input, an animation, a
Timer coming due, a posted task or a property write. A screen that is not changing
draws nothing and uses no CPU. The preview draws every frame regardless, which
makes it easy to watch, but its **Frames** counters (§2) show what a phone would
actually have drawn.

So the first performance question is never "how fast is a frame?" It is "why is
this screen drawing at all?" That is usually a Timer or animation that nobody
needs to be running.

### Things that cost nothing, a little, or a lot

| costs nothing (or one compare) | costs a little | costs a lot |
| --- | --- | --- |
| a binding whose inputs did not change | a colour, opacity or transform change (repaint only) | an element that exists but is never seen (memory, startup, and it still runs its bindings) |
| a `Text` whose string did not change | a text or size change (a layout pass that measures only what changed) | one property read by every row of a 2000-row list |
| an idle screen | a scrolling list that reuses its rows | a `for` over a big list outside a ListView |
| a hidden StackLayout page's layout | one new copy of a light delegate | heavy Rust in a handler or `native` function on the frame thread |
| a subtree that drew the same as last frame (it replays a recording) | an animated subtree (it is painted every frame, not replayed) | a property written every frame "just in case" |

---

## 2. The tools

None of these needs a phone. The Android-only ones are marked.

### The preview's inspector panel

`.\tools\preview.ps1 -App <app folder>`. See "The inspector" in the reference. For
performance, the useful parts are:

- **What the frame cost**: layout passes, flushes, `measure` and `arrange` calls.
- **Blocks**: every repeated block and view delegate, with how many copies are
  live, how many are set aside for reuse, how many were made and dropped, **how
  many bytes one copy weighs**, and how much heap a copy holds besides.
- **Frames**: whether the frame just drawn asked for the next one, and of the last
  60 frames, how many a phone would really have drawn.

### `--dump-inspect`: the same numbers, as a file

```powershell
.\tools\preview.ps1 -App samples\perfguide -NoBuild --no-panel --frame-time 16ms `
    --set step=1 --frames 200 --dump-inspect step1.txt --shot step1.bmp
```

The dump holds the slot table, one `block` line per repeated block, one `frame`
line per frame that did work, and a scheduling line with one character per frame.
Diff two dumps after a change; that beats reading numbers off a panel. Here is a
real one (step 1 of the example, trimmed):

```
block  1  for c   live 2000  parked 0  spare 0  made 2000  dropped 0  alloc 2000  bytes 41112  heap -1  total 82224000

frame   0.552s  layout 6  flush 5  measure 376090  arrange 232066  kept 246075  left 48025  marks 526060  all 0  [scale, bounds, ...]
frame   2.736s  layout 2  flush 1  measure  50018  arrange  26012  kept  70022  left 18008  marks   8000  all 0  [seconds, Label.text, ...]

scheduling drawn 200 needed 22 asked 1
need nd......................................................d.ddddd.......
```

How to read a `frame` line:

| field | meaning |
| --- | --- |
| `layout` | layout passes this frame |
| `flush` | binding flushes |
| `measure`, `arrange` | measures and arranges actually worked out |
| `kept` | measures answered from a size kept from before (incremental layout) |
| `left` | items not arranged again because their rectangle did not change |
| `marks` | `relayout()` calls, i.e. how many elements a write marked |
| `all` | whole-tree relayouts (a change of scale, font, language) |
| `[...]` | the slots evaluated |

In the scheduling line, `.` is a frame a phone would not have drawn, `d` is one
needed for a deadline or input, and `n` is one that asked for the next frame (an
animation running).

### `--shot`: what the paint caches did

Every `--shot` run prints two lines about the paint caches:

```
dil-preview: paint caches: 203 replayed, 55 recorded, 0 culled, 344 KB held; paint check off, 0 mismatch(es)
dil-preview: paint caches made again: 21 stamp, 0 context, 0 watched; 0 epochs
```

A screen that holds still should mostly **replay**. Many **recorded** and
**made again** mean something keeps changing and the caches are working against
it. That is normal for an animation and suspicious anywhere else.

### Switches for "is it the optimisation?"

| switch (preview) | on the phone | what it turns off |
| --- | --- | --- |
| `--no-incremental-layout` | `adb shell setprop debug.dil.layout 0` | lays out the whole tree every pass |
| `--check-layout` | rdil-test's `-layout-check` | runs a full layout after each incremental one and reports every difference |
| `--no-paint-cache` | `debug.dil.cache 0` | paints every subtree every frame |
| `--no-dynamic-paint-cache` | `debug.dil.dyncache 0` | keeps only the subtrees rdilc proved static |
| `--check-paint` | | paints replayed subtrees again and reports every difference |
| `DIL_PARTIAL=0` | `debug.dil.partial 0` | draws whole frames instead of only the damage |
| `DIL_NO_WAITABLE=1` | -- | Windows: a plain swap chain for the main window, paced inside its present (a frame shows about four refreshes after it began), instead of one the loop waits on before it builds a frame (about two) |
| `DIL_FRAME_LATENCY=1` | -- | Windows: one frame in flight instead of two -- a frame shows one refresh after it began, but only smoothly while frames take well under a refresh period |
| `DIL_DIVISOR=0` | `debug.dil.divisor 0` | a frame for every refresh whatever the frames cost. By default frames that cannot keep up are shown for two refreshes each (or three, or four), evenly, and the animations stepped to match; the log says when that changes. Windows takes the next divisor when a frame costs about 0.9 of a period (the compositor wants it early); Android, where a frame starts at its vsync and steady frames are even by themselves, only past a whole period -- there it is what stops frames whose cost wanders about a period going up one period apart, then two |
| `DIL_FRAME_COST_MS=<ms>` | `debug.dil.cost <ms>` | for tests: every frame takes this much longer, to see how a slow app is paced (DIL's `tools\dil-pacing\host-pacing-test.ps1` on Windows, its `tools/android-pacing-test.sh` on a phone) |
| `DIL_FAST=0` | `debug.dil.fast 0` | builds every frame, even a spinner's (fast frames, §10) |
| `DIL_PACE=1` | `debug.dil.pace 1` | not a switch-off: logs a line a frame -- how long after the one before it began, its dt, whether it waited for the display, what became of it (shown, fast, skipped) and how long its swap or present took |
| `DIL_CACHE=0`, `DIL_DYNCACHE=0`, `DIL_LAYOUT=0` | `debug.dil.cache 0`, `.dyncache 0`, `.layout 0` | the same three as the preview's first rows, from the environment or a property |
| -- | `debug.dil.vsyncpace 0` | Android: starts a frame the moment it is asked for, paced by the display's buffers, instead of at the next vsync (a frame then shows about two refreshes later than it need) |
| -- | `debug.dil.bigcores 0` / `1` | Android: never / always keep a heavy frame's thread off the small cores (by default only where there is no ADPF hint) |
| -- | (trace) `dil globals epoch`, `dil big cores` | Android: Perfetto counters -- what moves the globals' epoch (components at rest and hidden ones skip their polls while it stands still), and when the frame thread is kept off the small cores |
| -- | `debug.dil.bigcores.div N` / `.hold MS` | Android: a frame is heavy at `period / N` of work (default 3); kept off the small cores `MS` after one (default 1000) |

The Android and Windows hosts share these: one name per switch, `debug.dil.<name>` as a
system property on a phone and `DIL_<NAME>` as an environment variable on Windows
(`frames`, `force`, `pace`, `partial`, `fast`, `divisor`, `cache`, `dyncache`, `layout`,
`flick`, `theme`, `mem`). The names Windows had before still work there (`DIL_NO_PARTIAL=1`,
`DIL_NO_FAST=1`, `DIL_NO_DIVISOR=1`, `DIL_FORCE_BUILD`, `DIL_TRACE_PACE=1`), and are the ones
the Linux and macOS hosts read.

On the phone, a property is read on the next frame drawn, so send any input
afterwards to wake the app (the tools use a Shift key press).

### On the phone (Android)

```bash
adb shell setprop debug.dil.frames 1    # once a second, under the tag "dilframe"
adb logcat -s dilframe
```

```
frames 60 slow 2 build avg 4.10 max 13.20 gpu max 3.00 swap max 8.10 cpu max 15.40 | partial 41 skipped 3 drawn 37% of the screen | fast 0 | built 63 (258.3 ms) woke 2 due 0 asked 61 refused 0
```

The same lines come from the Windows host with `DIL_FRAMES=1` (and `--log`): beside this
one there is a `built N (... post msg due asked) | fast | shown | skipped` line, a `pace:`
line (the divisor, and how far the animations moved in how long) and the steps and phases
per build. `slow` counts frames over 12 ms before the swap. `build` is the CPU time to
flush, lay out and record the frame. `partial`/`skipped`/`drawn` come from partial
redraw (§9). `fast` counts fast frames (§10). `built` counts every screen built,
drawn or not, with their total build time: that is where the CPU goes. `woke`,
`due` and `asked` say why each one was built (a post or input woke the app, a
timer came due, or the frame before asked), and `refused` how many fast frames
fell back to a full one. An idle screen logs nothing, because it draws nothing.
(The sample line shows the format from `crates/rdil-host-android/src/app.rs`. Its
numbers are illustrative.)

```bash
adb shell setprop debug.dil.mem $RANDOM    # any new value logs once, under "dilmem"
adb logcat -s dilmem dilstart
```

`dilmem` logs the item count, the draw list's buffers, the glyph atlas (pages,
glyphs, faces), the paint-cache recordings and malloc in use. `dilstart` logs time
to first frame once at startup (§12).

For anything deeper, such as who allocated a block of memory or why a type is so
big, follow
[`DEBUGGING_MEMORY_ON_ANDROID.md`](debugging/DEBUGGING_MEMORY_ON_ANDROID.md). For
a CPU profile, see simpleperf in
[`DEBUGGING_A_LAYOUT_BUG.md` §12](debugging/DEBUGGING_A_LAYOUT_BUG.md).

### The linter's performance rules

```
dilc --check-app --all --lint samples/perfguide
```

| rule | finds |
| --- | --- |
| `listview-no-reuse` | a view over a model without `reuseItems` |
| `repeat-over-model` | a repeated block over a model, or over a `list<T>` that is the whole vertical content of a ScrollView or Flickable (not one section among others, not a row of chips or a menu), which a ListView would virtualise |
| `layout-passes` | a component that needs more than two layout passes |
| `image-oversized` | a picture decoded more than four times the size it is shown at |

`lint = true` in `[package.metadata.rdil]` runs the linter as part of the build. A `.dillint` file can
make a rule an error (see "rdilc --lint" in the reference).

### Size

`.\tools\size-report.ps1 -So build\arm64-v8a-<app>\libmain.so -Apk out\<app>.apk`
breaks the binary down by feature (§13).

---

## 3. The example: a contact list, measured

The example app is [`samples/perfguide`](../samples/perfguide). It shows a list
of 2000 contacts. Each row has a name, a phone number, a "seen N s ago" line fed
by a one-second clock, a favourite switch and a call button. This is a common
shape: a list, some per-row state, and something live.

The sample holds all five versions of the screen. `step` picks the one a Loader
holds, and the Loader makes only the Component it names, so each version is
measured on its own:

```dil fragment
Loader {
    width: fill
    height: fill
    sourceComponent: root.step == 1 ? naive
                   : root.step == 2 ? virtualised
                   : root.step == 3 ? light
                   : root.step == 4 ? quiet
                   : ranked
}
```

The data is a `list<Contact>` the component fills when it starts:

```dil fragment
struct Contact { name: string, phone: string, favourite: bool }

PerfGuide : Item {
    id: root

    property int  step: 1
    property int  rows: 2000
    property int  seconds: 0
    property int  selected: -1
    property list<Contact> contacts

    Component.onCompleted: {
        for i in 0..root.rows {
            root.contacts.append({ name: "Contact {i}",
                                   phone: "+1 555 {1000 + i}",
                                   favourite: i % 7 == 0 })
        }
    }

    // A clock, as a "last seen" column would have.
    Timer {
        interval: 1000
        repeat: true
        running: true
        onTriggered: root.seconds += 1
    }
    ...
}
```

### Step 1: the obvious version

This is the first thing most people write. A ScrollView holds a column with one
row per contact, built from controls:

```dil fragment
Component {
    id: naive
    ScrollView {
        VerticalLayout {
            width: fill
            for c[i] in root.contacts {
                Pane {
                    width: fill
                    HorizontalLayout {
                        width: fill
                        VerticalLayout {
                            stretch: 1
                            Label { text: c.name }
                            Label { text: "{c.phone} · seen {root.seconds} s ago" }
                        }
                        Switch { checked: c.favourite }
                        Button { text: "Call" }
                    }
                }
            }
        }
    }
}
```

![Step 1: 2000 rows of Pane, Labels, Switch and Button](images/performance/step1-naive.png)

It looks right and it compiles without a warning. Here is what it costs, with
`measure.ps1` (§15) holding the screen still for 200 frames:

```
block  1  for c   live 2000  made 2000  bytes 41112  total 82224000

frame   0.552s  layout 6  flush 5  measure 376090  arrange 232066  kept 246075  left 48025  marks 526060
frame   2.736s  layout 2  flush 1  measure  50018  arrange  26012  kept  70022  left 18008  marks   8000  [seconds, Label.text, ...]
```

- **82 MB of rows.** Every one of the 2000 copies exists, and one copy weighs
  41,112 bytes: a Pane, two Labels, a Switch and a Button, each a subtree of
  items. Most of those rows are thousands of pixels off screen.
- **The first frame measures 376,090 times.** That is why the screen takes a
  visible moment to appear.
- **Every clock tick measures 50,018 times and marks 8,000 elements.** One write,
  `root.seconds += 1`, reaches 2000 Labels. Each Label's text changed, so its
  width can change, so layout has to look at it.
- **The paint caches filled up.** The run reported `65559 KB held`, which is at
  the 64 MB cap for all recordings together.

On the desktop, a frame of this screen took **34–197 ms on average** across
three runs (every frame over 16.7 ms), and the worst frame after startup took
100–950 ms. On a phone it would be several times slower. The fix is not to tune
it. The fix is to make far less of it, in three moves.

---

## 4. Step 2: make only what is on screen

A `for` block (or a `Repeater`) makes one copy per row, always. A **ListView**
makes copies only for the rows in view and within `cacheBuffer` of it. With
`reuseItems: true`, a copy that scrolls away is set aside and handed the next row
that comes into view, instead of being destroyed and made again.

The only change is the container:

```dil fragment
Component {
    id: virtualised
    ListView {
        model: root.contacts
        reuseItems: true
        delegate: Pane {
            width: ListView.view.width
            HorizontalLayout {
                width: fill
                VerticalLayout {
                    stretch: 1
                    Label { text: model.name }
                    Label { text: "{model.phone} · seen {root.seconds} s ago" }
                }
                Switch { checked: model.favourite }
                Button { text: "Call" }
            }
        }
    }
}
```

`c.name` becomes `model.name`. The row is otherwise identical.

![Step 2: same rows, in a ListView](images/performance/step2-listview.png)

```
block  3  ListView delegate   live 16  made 16  bytes 41112  heap 3920  total 720512

frame   0.076s  layout 6  flush 5  measure 2980  arrange 1824  ...
frame   0.419s  layout 1  flush 1  measure  408  arrange  213  ...  marks 64  [seconds, ...]
```

After three flings down the list:

```
block  3  ListView delegate   live 21  parked 1  made 22  bytes 41112  heap 3912  total 990528
```

| | step 1 | step 2 |
| --- | --- | --- |
| row copies | 2000 | 16 (22 after three flings) |
| memory in rows | 82.2 MB | 0.72 MB (0.99 MB after flinging) |
| first frame: measures / arranges | 376,090 / 232,066 | 2,980 / 1,824 |
| a clock tick: measures / marks | 50,018 / 8,000 | 408 / 64 |
| desktop frame, average | 34–197 ms | 5.8–6.5 ms (the display's period) |

Flinging through 2000 rows made only 22 copies. The rest were reuse: `parked`
counts a copy set aside, waiting for the next row.

**Rules that come out of this:**

- **A list longer than a screen is a ListView or GridView**, never a `for`,
  `Repeater` or `Column`. The linter's `repeat-over-model` and
  `listview-no-reuse` rules flag the common cases, step 1's `for` over a
  `list<T>` in a ScrollView among them.
- **Write `reuseItems: true`.** Without it, a copy that scrolls away is destroyed
  and a new one is made for the next row. Its memory is kept for reuse, but its
  bindings run from scratch.
- **A reused row must not keep state of its own** that belongs to the data. A
  `property bool open` declared in a delegate stays with the *copy*, not the row,
  so after a fling it shows up on a different contact. Keep per-row state in the
  model (a field of `Contact`) or reset it in `ListView.onReused`.
- **`cacheBuffer`** (in dp) keeps copies made just beyond the viewport, so a slow
  scroll does not make a copy at the edge. A larger buffer means more copies live
  at once; the default is a sensible start.
- A **TableView** reuses its cells by default (`reuseItems` is true there).

---

## 5. Step 3: weigh one row

Step 2 still costs 41 KB per row, because a row built from controls is heavy.
Controls are components written in rdil (`controls/`), and rdilc builds them
**by value**: everything a control could show is laid out inside it in advance,
with no allocation or lookup while the app runs. That is why they are fast. It is
also why each one weighs what it weighs:

| control | roughly | why |
| --- | --- | --- |
| Material `Button` | 23.6 KB, ~40 items | background, state layer, an `ElevationShadow` of three glows, IconLabel, MouseArea, Timers |
| `MenuItem` | 26 KB (46 KB before the 2026-10-18 fix) | one delegate row for every kind of item since the fix |
| `SpinBox` | 6 KB own, 43 items (78 KB, 82 items before) | the square variant's buttons are now in an `if` block |
| `TimePicker` | 17 KB (183 KB before) | dial and keyboard modes in `if` blocks |

Numbers from an app's heap audit and the controls audit
(DIL's `tests/regress/controls-audit-1018/findings.md`). The heap guide's §8 still
quotes the pre-fix SpinBox and MenuItem sizes.

A row in a list does not need a Pane, two Labels, a Switch and a Button. It needs
a rectangle, two lines of text and a tap. The one row that needs a real Button is
the selected one, and an `if` block makes that Button only there:

```dil fragment
Component {
    id: light
    ListView {
        model: root.contacts
        reuseItems: true
        delegate: Rectangle {
            width: ListView.view.width
            height: 56
            color: index == root.selected ? Theme.primaryContainer : Theme.surface
            onClicked: root.selected = index
            Text {
                x: 16; y: 8
                text: model.favourite ? "★ {model.name}" : model.name
                color: Theme.onSurface
            }
            Text {
                x: 16; y: 30
                text: "{model.phone} · seen {root.seconds} s ago"
                color: Theme.onSurfaceVariant
                pixelSize: 12sp
            }
            if index == root.selected {
                Button {
                    anchors.right: parent.right
                    anchors.rightMargin: 8
                    anchors.verticalCenter: parent.verticalCenter
                    text: "Call"
                }
            }
        }
    }
}
```

![Step 3: a light row; the Call button only on the selected one](images/performance/step3-light-row.png)

```
block  5  ListView delegate   live 21  made 21  bytes 3920  heap 216  total 86856
frame   0.099s  layout 6  flush 5  measure 223  arrange 206  ...
frame   0.436s  layout 1  flush 1  measure  50  arrange  47  ...  marks 21  [seconds, ...]
```

| | step 2 | step 3 |
| --- | --- | --- |
| one row | 41,112 B + 3,920 B heap | **3,920 B** + 216 B heap |
| all rows | 0.72 MB | 0.087 MB |
| first frame: measures | 2,980 | 223 |
| a clock tick: measures / marks | 408 / 64 | 50 / 21 |

The row is 10.5 times lighter, and so is everything that scales with it.

Notes on this step:

- **An `if` block is a block with a copy only while its condition holds.** The
  Button above exists in one row at most. When `selected` moves, the old row's
  Button is destroyed and the new row's is made. For something that toggles
  often, that make-and-destroy is the price; for something rarely shown, it is a
  large saving. The controls use `if` the same way: SpinBox's square buttons and
  TimePicker's modes.
- **An id inside an `if` block cannot be read from outside it.** Pass what the
  outside needs through a property, as SpinBox pushes `pressed`/`hovered` up into
  its own properties.
- **`Loader` is the same tool for a bigger piece.** Each Component it can name is
  a block with a copy only while it is the one named and `active` holds. (A
  Loader's `asynchronous` is accepted and changes nothing; the element is made at
  once.)
- **Theme colours are cheap to read.** `Theme.surface` is a global. A component
  checks a version counter for each global it reads once per frame, and a theme
  change dirties exactly the bindings that read it.
- **`pixelSize: 12sp`, not `12`.** The linter's `font-size-dp` rule flags a size
  in dp, which stays fixed when the user asks for larger text. This is about
  accessibility, not speed, but the sample is linted, so it is fixed.

---

## 6. Step 4: what one write reaches

Step 3's clock tick still measures 50 times and marks 21 elements, because every
visible row reads `root.seconds`. A write reaches **every binding that reads it**,
and in a list that means every row.

"Seen N s ago" in every row is a design choice, and it costs a layout pass every
second for every row on screen. Showing the time once, in a header, costs one
Label:

```dil fragment
Component {
    id: quiet
    VerticalLayout {
        Label {
            width: fill
            height: 32
            text: "  updated {root.seconds} s ago"
        }
        ListView {
            width: fill
            stretch: 1
            model: root.contacts
            reuseItems: true
            delegate: Rectangle {
                ...
                Text {
                    x: 16; y: 30
                    text: model.phone          // no clock here any more
                    ...
                }
                ...
            }
        }
    }
}
```

![Step 4: the clock read once, in a header](images/performance/step4-clock-once.png)

```
frame   0.523s  layout 2  flush 1  measure 19  arrange 13  kept 29  left 11  marks 4  [seconds, ...]
```

A tick now marks **4** elements and measures 19 times, wherever the list is
scrolled and however long it is.

> **`stretch: 1`, not `height: fill`, along a layout.** In a VerticalLayout,
> `height: fill` means "fill the cross axis". The ListView's share of the
> *column's* height is `stretch`. The first version of this sample wrote
> `height: fill` and got a ListView six rows tall. It is not a performance
> problem, but it is easy to mistake for one: fewer rows means fewer copies, and
> the numbers look better than they are.

### Reading a dependency the cheap way

- **Read a value where it is shown, once.** If ten rows show the same date header,
  bind it to a property of the view, not a computation in each row.
- **Do not bind to a value that changes every frame unless you show it every
  frame.** A scroll position is polled once a frame and dirties exactly the
  bindings that read it, so a binding that reads `list.contentY` is
  re-evaluated during every frame of a fling.
- **A function used in a binding depends on what it reads.** A plain `.dil`
  function's reads are worked out by rdilc. A `native` function says what it reads
  with `reads(...)`, and a binding calling it is re-evaluated when those change.
  A `reads(...)` list that is too broad re-evaluates too often; one that is too
  narrow shows stale values.
- **`bind "expr"` polls a Rust value once per frame drawn** and calls the setter
  only when it changed. One compare per frame is cheap, but it cannot wake an
  idle app. A Rust change on another thread needs a poster (§7) or
  `app.request_frame()`.
- **A global property** carries a version counter. A component that reads it
  compares the counter once a frame. Writing a global that many screens read is
  how a theme recolours everything in one frame, and it is just as cheap for your
  own app state.

### Stop the clock nobody reads

Step 5 (next section) does not show the time at all, and a tick there measures
**0** times. But the Timer still runs: the scheduling line shows a frame needed
every second, so on a phone the app wakes once a second for nothing. The demo
sample shows the remedy: a Timer runs only while a page that reads it is up.

```dil fragment
Timer {
    id: clock
    interval: 1000
    repeat: true
    running: root.page == 0 || root.page == 4     // only while someone can see it
    onTriggered: seconds = (seconds + 1) % 60
}
```

A Timer on a hidden StackLayout page keeps ticking (see "Known limits" in the
reference), so gate it with `running`.

---

## 7. Step 5: slow work off the frame thread

Everything so far has been rdil's own work. The other way to drop frames is to run
your own slow code where the frame runs. Every `.dil` handler, every `native`
function and every posted task and `rdil_core::timer::after` callback runs **on the frame
thread**. While one runs, nothing is drawn.

Step 5 adds a "Rank" button that scores every contact against a query. The job is
deliberately slow (`samples/perfguide/work.rs`):

```rust
// Deliberately expensive: ten thousand rounds of hashing per row, a few hundred
// milliseconds for 2000 rows on a desktop.
pub fn score_all(query: &str, rows: i32) -> i64 {
    let mut total: i64 = 0;
    for r in 0..rows {
        let mut h: u32 = 2166136261 ^ r as u32;
        for _ in 0..10000 {
            for ch in query.bytes() {
                h ^= u32::from(ch);
                h = h.wrapping_mul(16777619);
            }
        }
        total += i64::from(h & 0xff);
    }
    total
}
```

What it reports goes into a **global**, which both the `.dil` side and Rust can
read and write:

```dil
// What the Rust job reports (work.rs writes it).
global Work
{
    property int  score: 0
    property real ms: 0
    property bool busy: false
}
```

### On the frame thread

The direct version calls it from a handler, through a `native` function:

```dil fragment
function rankOnFrameThread() native {
    let rows = self.rows();
    crate::work::rank_blocking(self.cx(), "contact", rows);
}
```

```rust
pub fn rank_blocking(cx: &mut Cx, query: &str, rows: i32) {
    let t0 = Instant::now();
    let score = score_all(query, rows);
    Work::set_score(cx, score as i32);
    Work::set_ms(cx, ms_since(t0));
}
```

![The job on the frame thread: 531.6 ms](images/performance/step5-rank-frame-thread.png)

Tapping Rank froze the screen: the frame that ran the handler took **461–535 ms**
in three runs, and nothing moved meanwhile. A button's press feedback and the
BusyIndicator never showed, because no frame was drawn between the press and
the result.

### On a thread of its own

```rust
pub fn rank_async(cx: &mut Cx, query: &str, rows: i32) {
    if Work::busy(cx) {
        return;
    }
    Work::set_busy(cx, true);
    let poster = rdil_core::PostHost::posted(cx).poster();
    let query = query.to_string();
    std::thread::spawn(move || {
        let t0 = Instant::now();
        let score = score_all(&query, rows);
        let ms = ms_since(t0);
        // Back on the frame thread, at the top of the next frame.
        poster.post(move |cx: &mut Cx| {
            Work::set_score(cx, score as i32);
            Work::set_ms(cx, ms);
            Work::set_busy(cx, false);
        });
    });
}
```

```dil fragment
Label {
    stretch: 1
    text: Work.busy ? "  ranking..." : "  score {Work.score} in {Work.ms.toFixed(1)} ms"
}
BusyIndicator { running: Work.busy; width: 40; height: 40 }
```

![The job on a thread: 342.7 ms, no frame dropped](images/performance/step5-rank-thread.png)

The same job, 343 ms on its own thread, left every frame after startup under
17 ms in two of three runs. The third had one 70 ms frame, which is noise from
other builds sharing the machine. The spinner turns while the job runs.

**The rules for threads:**

- **A poster's `post(f)` is the one call any thread may make.** `f` runs on the frame
  thread at the top of the next frame, before timers, and the host is woken for
  it. Never touch a component, a global, a model or an rdil UI call from
  another thread; post instead.
- **Copy what the thread needs** (`[query, rows]` above). The screen's properties
  are not safe to read from another thread.
- **Guard against double starts** (`if (busy) return`) and decide what a second
  request means: ignore, queue, or cancel and restart.
- **A detached thread outlives a screen.** Post to a global or to state that
  outlives the screen, as here, never to a component pointer captured from
  `self`.

For more than a one-off job, use the two helpers in `rdil-ui` (see "A
background thread: SerialWorker and Coalescer" in the reference):

```rust
let mut io = rdil_core::worker::SerialWorker::new(); // one thread, tasks in order, started lazily
io.post(move || link.send(&frame));
io.tick(50, move || ctrl.flush_writes());             // a recurring tick on the same thread
```

```rust
let writes = rdil_core::worker::Coalescer::<i32, f32>::new(); // only the last value per key survives
writes.on_flush(move |id, v| link.write_param(*id, *v));
writes.put(param_id, value);                                  // from a slider's onMoved, many times a second
writes.pump();                                                // once per window, e.g. from io.tick()
```

A slider dragged across a Bluetooth link is the classic case. Without the
Coalescer, every intermediate value is sent and the link falls behind the finger.

### What is already off the frame thread

You do not need your own thread for these. They do their work elsewhere and call
back on the frame thread:

- **Network requests** (`rdil_net`, `.req`, the `Request` element): callbacks run
  on the frame thread, posted.
- **SQL** (`.qry`, `rdil_sql`): the reference's "Threads and models" covers
  which calls run on a worker thread (see also [`docs/qry/09-threads-and-models.md`](qry/09-threads-and-models.md)).
- **Pictures**: `Image { asynchronous: true }` decodes on a worker. Give it
  `sourceSize` too, so it is decoded at the size it is shown at, not the size of
  the file (§11). The linter's `image-oversized` rule finds the opposite case.
- **Audio** mixing runs on the audio backend's own thread. Decoding or encoding
  a whole file (`rdil_audio::codec::decode_all`, `encode_opus`) is an ordinary call:
  an app runs it on a thread of its own and posts the result back.

What is *not* off the frame thread: a `.dil` function, however long; a `native`
handler; a loop over a big list in `Component.onCompleted` (see §12). The
2000-row `append` loop in this sample runs on the frame thread before the first
frame, and it is part of every step's startup.

---

## 8. Layout

### Passes

rdilc models each layout axis by axis to know which bindings can change a piece of
geometry. A binding that reads a size that is only known after layout
(`width: box.width / 2`) needs one more layout pass in the same frame, rather
than a frame of delay. The pass count is capped, at 3 by default:

```rust
// build.rs
rdilc::build::app(&["ui/main_screen.dil"], &rdilc::build::Options { max_layout_passes: 5, ..Default::default() });
```

Each pass costs only what changed (below), but a component that *needs* many
passes has a chain of "this size depends on that size" that a reader will also
struggle with. The linter's `layout-passes` rule flags more than two. Cheap ways
to cut passes:

- **Give elements a length when you know it.** An element given `height: 72`
  measures to 72 whatever is inside it, and rdilc knows it. A child placed from its
  parent's height is then one pass, not a cycle through the parent's content.
- **Read `implicitWidth` freely.** Content size depends only on the element's own
  subtree, so it is measured on demand and costs no extra pass.
- **A one-line `Text` does not push its neighbours.** A Text's height only counts
  as changing with its string if it wraps or the string could hold a newline. A
  status line of numbers does not cost the elements stretched against it a pass.

### Incremental layout

A pass measures and arranges only what changed since the last one. Each generated
write to a property that affects layout marks the element and everything holding
it. An unmarked element answers `measure` from the size it kept, and one given the
same rectangle is not arranged again.

Measured on step 4's clock tick:

| | measures | arranges |
| --- | --- | --- |
| incremental (default) | 19 | 13 |
| `--no-incremental-layout` | 284 | 158 |

And on the reference's own example, the demo's 2,500-item screen on the test
phone, a clock tick's frame went from 32–42 ms to 9.5–12 ms of CPU.

What is still a full layout:

- a change of **scale, zoom, font scale or language**: everything is laid out;
- a **picture landing** recomputes every binding that reads geometry;
- a subtree that holds a **Flickable, a view, a PathView or a MultiEffect** is
  arranged again when it moves, not shifted.

What helps:

- **A StackLayout lays out only the page it shows.** Another page is laid out when
  it is shown. Its bindings still run while hidden, and its elements exist (see
  §11). It is not a Loader.
- **Rust that writes an item's fields directly** must call `cx.tree.relayout(id)`
  (or `cx.tree.rearrange(id)` when only where its children go changed). Without the
  call, incremental layout keeps the old size. `--check-layout` catches this.

### Views place their own rows

A change to a ListView's rows (an insert, a removal, a row's content growing)
touches only the rows' copies and the view. The screen is not laid out for it.
A row's height is measured the first time it has a copy and then remembered.
Rows never seen count as the average, so `contentHeight` is an estimate until
every row has been seen. **Fixed-height rows** (`height: 56` in step
3) make that estimate exact and scrolling to an index precise.

---

## 9. Paint: caches, partial redraw and what breaks them

### What is drawn, and when

rdil draws itself with one shader, one vertex format and, usually, one texture:
glyph atlas pages and solid colour share a texture, so a rectangle and its text
can be one draw call. A frame:

1. builds a draw list by walking the tree (or replaying recordings),
2. finds which 32-pixel screen tiles changed (`rdil_render::draw::damage::DamageTracker`),
3. draws only those tiles, when the platform keeps the rest of the buffer.

### Paint caches

A subtree whose drawing has not changed is not painted again. What it drew last
time is copied into the frame, moved to wherever the subtree is now. Generated
code marks every drawn property it writes. A recording holds while nothing under
it was marked and what it is drawn under (scale, opacity, fonts and atlas, its
size, its sub-pixel phase) is the same.

- rdilc marks the subtrees it can prove static, and they are cached from the start.
- **Any other container gets a recording once it has drawn the same twice in a
  row**, and drops it after being recorded four times in a row: it is animating,
  and recording costs a copy more than painting.
- Views place their rows at whole pixels of scroll, so a scrolled row replays its
  recording at the new place. That is why step 4 flinging through the list
  replayed 4,709 times and recorded 228 (from `--shot`).
- With `--no-dynamic-paint-cache` (static subtrees only), step 4 replayed
  **nothing**. Every control has bindings, so rdilc can prove almost nothing static
  on its own. The dynamic cache is what makes a screen of controls cheap to
  repaint.

What a cache refuses or loses:

- a recording that holds a **layer** (`layer.enabled`, an effect, a rounded
  clip) or a **shader variant**;
- a recording over **32,768 vertices**;
- everything beyond **64 MB** of recordings in total. Step 1 hit this: 65,559 KB
  held;
- anything drawing state no property write announces: an editor's caret, a
  picture landing, an animated picture, a ScrollBar's fade, a `PaintedItem` (each
  repaints, by design).

Writing Rust that changes how something draws without writing a property? Call
`cx.tree.repaint(id)`. `--check-paint` finds where that was forgotten.

### Partial redraw

A frame that changed nothing on screen is neither drawn nor shown. One that
changed a part draws only that part, when the buffer kept the rest:

- **Android**: EGL buffer age plus `eglSetDamageRegionKHR` and
  `eglSwapBuffersWithDamage`. The `dilframe` log shows `partial`, `skipped` and
  how much of the screen was drawn. On an app's settings screen, about 52% of
  the screen was drawn per frame while scrolling, and slow frames fell from about
  95% to about 25% (UI performance round, 2026-10-15).
- **Windows**, Direct3D 11: a flip-sequential swap chain and `Present1` with the
  dirty rectangle. OpenGL through WGL skips unchanged frames but draws whole ones.
- **Linux** (EGL), **Vulkan** and **Metal**: written and type-checked, but not
  yet run (see the reference).

So a blinking caret in a corner costs a corner, not a screen. A full-screen
animated background makes every frame a full frame; give it a reason.

### What makes a frame expensive to draw

- **Clips split batches.** A `clip: true` ends the current draw call. The controls
  audit found every determinate ProgressBar paying for a clip it only needs when
  indeterminate (2.0 → 0.0 extra commands per instance, fixed). Clip when content
  can really overflow.
- **Layers and effects** (`layer.enabled`, `MultiEffect`, blur, shadows) render
  into a framebuffer object first. A layer is cached, but anything animating
  inside it re-renders the layer.
- **Shapes and Canvas**: paths are flattened and tessellated. Since the
  2026-10-15 round a ShapePath is flattened in its own coordinates and its mesh
  recorded, so a moving Shape replays. An animated path with many points is
  re-filled every frame it changes (LoadingIndicator, at about 15 µs per
  instance per frame after the controls audit, is the example). Since review
  2026-11-22e LoadingIndicator turns its outline with a RotationAnimator and
  only reshapes it during each morph, so the 40% of the time a shape holds runs
  as fast frames.
- **`opacity: 0` is skipped**, children and all. `visible: false` too. An element
  faded out at 0 costs nothing to draw, but it still exists and runs its bindings.
- **Text is rasterised per size, on first use**, into atlas pages. A first screen
  of new text uploads its glyphs once per frame, batched. Animating `pixelSize`
  works, but every new size rasterises new glyphs.

---

## 10. Animation and frame pacing

### What an animation costs

An animation writes a property every frame, and that write costs whatever the
property reaches (§6):

| animating | costs per frame |
| --- | --- |
| `opacity`, `scale`, `rotation`, a transform, `x`/`y` of a free-standing item | a repaint of that item; a move of something that only moves replays its recording |
| a **colour** | the bindings that read it, and a repaint |
| `width`/`height` of something inside a layout | a layout pass over everything that depends on it, every frame |
| a property that many rows read | all those rows |

So animate **transforms and opacity**, not geometry inside layouts. A "grow" effect
is a `scale` animation, and the layout does not move. A page slide moves a page;
the page's recording replays, moved.

Even a repaint builds the frame: components synced, the tree walked, recordings
copied. An animation that only turns, scales or fades items (an Animator, or a
NumberAnimation on `rotation`, `scale` or `opacity`) skips that: while it is the
only thing asking for frames, the host draws **fast frames** that rewrite only
those items' vertices in last frame's draw list, and stop altogether when the
items are not on the screen. An app's toolbar spinner went from 37% to 6% of
a core on Windows (2026-10-20). StackView's slide works the same way: the moving
page is recorded once and only moved by the frames in between. Opening 20 logs in
a row went from 1.95% to 0.59% of the machine.

Two things to know when a screen keeps drawing:

- A component nested in another reacts to a new **size**, not to being moved.
  Before 2026-10-20 a page sliding re-ran every geometry binding of every
  component on it, every frame (about 40,000 relayout() calls a second in
  an app).
- The Windows host's `DIL_FRAMES=1` (with `--log`) logs what each second's frames
  did, and `DIL_FRAMES=2` / `3` in a `-Debug` build names what calls
  `want_next_frame()` / `relayout()`. `tests/runtime-fast-frames/symbolize-wanters.ps1`
  turns those addresses into functions and `.dil` lines. What qualifies and what makes a fast frame fall
back to a full one: `docs/ANIMATION.md` section 9.1.

A frame that changes nothing on screen is not swapped, and the swap is what
holds a loop to the display. So a skipped frame that asks for the next one
waits for the next vsync (or a refresh period) before it is built. Before this
was fixed, an animation drawn under a clip that hid it rebuilt the screen back to
back: a whole core on the phone.

### Frame pacing

A frame's `dt` runs from vsync to vsync where the host knows the vsync, and is the
wall clock snapped to the display's period otherwise (`rdil_core::pacing`):

- **Android**: `AChoreographer` callbacks give real vsync times. A bug that ran
  animations about 1.3× fast (a frame drawn before the callback reused the last
  vsync) was fixed on 2026-10-16. A 1000 ms loop now measures 999–1011 ms on the
  phone.
- **Windows**: DWM's vblank timestamp turned out to be up to about 110 ms stale on
  a 180 Hz monitor, so 43% of frames got `dt ≈ 0` and then a jump: visible bumps
  in every rdil app's animations. Since 2026-10-18, DIL's `dil_app_win32.cpp` and the
  preview take only the *period* from DWM and step the pacer with the wall clock.
  The probe is DIL's `tools/dil-pacing/win_vsync_probe.cpp`.

- **Linux**: the period is the output's own where the window system says it
  (Wayland's `wl_output` mode, XRandR's mode on X11), learned from the frames
  otherwise. Only with a period that was said does the Linux host divide frames
  that cannot keep up (`DIL_DIVISOR`, §3): a period learned from the frames would
  follow the divisor it was to judge. A frame's cost leaves out the time it waited
  for the display (a buffer's age, a swapchain image).

A present that fails is tried again at once, then a tenth of a second apart, then
a second apart, on every host (`rdil_core::pacing::PresentRetry`) -- never back to
back, and never given up on.

If an animation looks uneven, check the pacing before the animation.
`--frame-time 16ms` in the preview makes every frame claim exactly 16 ms, so
`--frames N --shot` catches an animation at the same moment every time. That is
how to compare an animation's frames before and after a change.

### Don't animate what nobody sees

- A `running: true` animation on a hidden page still runs, and still asks for
  frames. Bind `running` to visibility.
- A `BusyIndicator { running: Work.busy }` (step 5) animates only while busy.
  An indicator left `running` behind a page that covers it keeps the app
  drawing.

---

## 11. Memory

### What rdilc builds, and when

rdilc builds every component **by value and eagerly**. A screen's struct holds
every element it can show, every page of every StackLayout, every dialog and
menu, from startup. That makes construction one allocation and access a pointer
offset. It also means **memory follows what you wrote, not what is shown**:

- an app: `ui::Main` (DIL's) is one 9.3 MB allocation (release), about 19,000
  nodes, because every screen of the app exists from startup. It is a third of the
  app's live native heap (27 MB).
- A **repeated block** (`for`, `Repeater`, a view's delegate) is the exception:
  its copies are made while running, from a pool, and the inspector's **Blocks**
  table counts them (`bytes` per copy, `total`).
- An **`if` block** and a **Loader** make their content only while it is shown
  (§5). They are how you take something rarely used out of the by-value struct:
  a settings page, a big dialog, a mode of a control.

So: something big, rarely shown and inside a screen that is always up goes in a
Loader or an `if`. A dialog opened once in a session is the typical case. The
controls audit lists ColorDialog, MessageDialog and ComboBox as still carrying
their closed popup bodies by value. Gating those with `if` needs a close
animation that survives the gating, which is still open.

### Where the rest goes (an app, 2026-10-18)

| MB | what | note |
| --- | --- | --- |
| 9.5 | `ui::Main` (DIL's), every screen's tree | the by-value cost above |
| 3.8 | the GPU driver | not ours |
| 3.0 | paint-cache recordings | bounded: 32,768 vertices per recording, 64 MB in all |
| 3.4 | pool slabs: repeated blocks' copies | real content |
| 2.4 | `Roboto-Regular.ttf` copied into the heap | could be `mmap`ed |
| 1.1 | reflection tables | debug builds only |
| 1.0 | a glyph atlas page (1024²) | by design |

Window buffers (EGL) add about 30 MB on a 1080×2400 phone: three swap-chain
buffers, outside the native heap. None of this grew while the app was used.

The method for finding numbers like these on your own app is the whole of
[`DEBUGGING_MEMORY_ON_ANDROID.md`](debugging/DEBUGGING_MEMORY_ON_ANDROID.md).

### A memory bug to recognise: watch lists

On 2026-10-18 an app ran out of memory on the phone (3.4 GB in about two
seconds). Each paint-cache recording keeps a list of the items it must watch.
`note_watch` pushed an entry into *every* open recording, and a finished nested
recording's list was copied into every open one. Nested recordings therefore grew
as 2^depth. The fix records into the innermost open recording only
(DIL's `dil/runtime/dil.cpp`), and `PaintCacheCounters::watch_max` now reports the
largest list. The app then sat at about 132 MB.

It is in this guide because of how it looked from outside: fine on the desktop,
fine on small screens, and then a sudden OOM on one screen with deep nesting. If
memory jumps **when one screen opens**, run that screen with `--no-paint-cache`
and with `--no-dynamic-paint-cache`. If the jump goes away, the cause is in the
caches, not your app.

### Pictures

A decoded picture costs width × height × 4 bytes, whatever its file size. A
4000×3000 photo is 48 MB decoded.

```dil fragment
Image {
    source: model.url
    asynchronous: true                                   // decode on a worker
    sourceSize.width: width * Screen.devicePixelRatio    // decode at the shown size
}
```

`sourceSize` shrinks the picture during the decode, so the full-size bitmap never
exists. The `image-oversized` lint rule finds pictures decoded more than four
times larger than shown.

### Strings and lists

- `property list<T>` is a value. Assigning one list property to another copies it.
  Pass a big list to a child by reading the owner's property (`root.contacts`) or
  through a model, not by binding a copy into every child.
- A ListView over `root.contacts` reads the rows in place. Only the copies on
  screen hold their own strings.
- In Rust, a row model (`rdil_ui::model::app_model`) notifies the view of the rows that changed, instead of
  replacing the list.

---

## 12. Startup

On Android, `dilstart` logs time to first frame once:

```
first frame shown 312.4 ms after the app started, 540 ms after the process started
```

(format from `crates/rdil-host-android/src/app.rs`; numbers illustrative). The first
number is what rdil and your app control. The second includes Android starting the
process.

What startup does, in order:

1. The host's `Application` opens the settings store and attaches to the
   platform.
2. `run<Screen>()` **builds the screen**: the by-value struct (§11), every
   `persist property` read back, every binding evaluated for the first time.
3. `Component.onCompleted` handlers run.
4. The first frame: a full layout (every element is new) and every subtree
   painted and recorded.

How to make it shorter:

- **Build less** (§11). In step 1 of the example, the first frame measured 376,090
  times. With a ListView it measured 2,980 times, and with a light row 223 times.
  Startup scales with what exists.
- **Defer what the first screen does not need.** The demo sample asks for its big
  picture three seconds in, not at startup:

  ```dil fragment
  Timer {
      id: bigLater
      interval: 3000
      repeat: false
      running: true
      onTriggered: bigWanted = true
  }
  ```

- **Keep `Component.onCompleted` light.** It runs before the first frame. The
  2000-row `append` loop in the example is fine at 2000 rows. Loading 50,000 rows
  from a file there is not: load on a thread and post the rows (§7), or let a
  `.qry` query fill a model.
- **`persist` is read when the screen is built.** Many small `persist`
  properties are cheap. Persisting a big blob (a whole list as a string, as
  `samples/notes` does for simplicity) means parsing it on the frame thread at
  startup. A big data set belongs in SQLite (`.qry`).
- **Fonts**: the system face is read into memory at startup (an app's
  Roboto copy is 2.4 MB of heap, §11). Each extra face an app bundles is another
  file to read.

---

## 13. APK and binary size

An empty rdil app is about **450 KB** as an APK (`samples/blank`, arm64; DIL's is 385 KB),
and its Windows exe about 870 KB. rdil's rule is that you pay for what you use: modules are
features of the `rdil` crate, and an app that never turns one on links none of it.

```toml
# Cargo.toml: each module is opt-in, and costs only when its feature is on, e.g.
#   sql  pdfium  regex  bluetooth  audio  notifications  alarms  accessibility
[dependencies]
rdil = { version = "1", features = [] }
```

[`docs/SIZES.md`](SIZES.md) says how to measure, and [`SIZES.md`](../SIZES.md) has every
sample's numbers beside DIL's, platform by platform.

### Where the bytes go

```powershell
.\tools\size-report.ps1 -Sample perfguide
```

It charges every symbol of the unstripped `libmain.so` to the rdil crate (and, for rdil-ui,
the module) it is in, and maps that to a feature: a runtime module, a generated screen, the
controls library, the renderer, the host, an opt-in module, Rust's std; then the largest
symbols and the APK's entries.

Things worth knowing:

- **A panic costs no message in release.** Release builds abort on a panic, with no
  location strings or `Debug` formatting; an app that wants readable panic messages in the
  field turns on the `panic_messages` feature and pays for them (DIL's `DEMANGLER`).
- **The controls library is generated per app** from the controls it uses.
- **SQLite is about 470 KB.** An app that only needs a few settings does not need
  `.qry`; `persist` and `Settings {}` are enough.
- `-So <libmain.so> -Baseline <old libmain.so>` shows each feature before, after and the
  difference. Run it before and after adding a module or a big component.

---

## 14. Checklist

Before a screen ships:

- [ ] **Lists**: anything longer than a screen is a ListView/GridView/TableView
      with `reuseItems: true`. No `for` or `Repeater` over a data set.
- [ ] **Rows**: a delegate is built from Rectangle/Text/Image, not from controls,
      unless the control is the point. Rarely shown parts are in `if` blocks.
      Check `bytes` in the inspector's Blocks table.
- [ ] **Fan-out**: nothing every row reads changes every second or every frame.
      Shared values are shown once.
- [ ] **Timers and animations** run only while what they drive is visible. The
      Frames counter of an idle screen says nothing is needed.
- [ ] **The frame thread** does no I/O, no hashing, no parsing of anything big.
      Threads hand results back through a poster. Bursts of writes go through a
      Coalescer.
- [ ] **Pictures** have `sourceSize` and `asynchronous: true`.
- [ ] **Big, rarely used** pages and dialogs are behind a Loader or `if`.
- [ ] **Animate** opacity and transforms, not sizes inside layouts.
- [ ] `dilc --lint` is clean of `listview-no-reuse`, `repeat-over-model`,
      `layout-passes` and `image-oversized`.
- [ ] `--check-layout` and `--check-paint` report nothing (if you write Rust that
      touches items).
- [ ] On the phone: `debug.dil.frames 1` shows few slow frames while scrolling and
      animating, and `dilstart` is in the range you expect.

---

## 15. Where this guide's numbers come from

All the example's numbers were measured on 2026-10-19 in the desktop preview
(Windows, Direct3D 11, Intel graphics, a 180 Hz display), with
`samples/perfguide` built from this repository:

| what | how |
| --- | --- |
| counts (copies, bytes, measures, marks, cache counters) | `--dump-inspect` and `--shot`, via DIL's `tools/docs-guides/performance/measure.ps1`. Exact and repeatable. |
| frame times | DIL's `samples/perfguide/src/frame_stats.cpp`, a frame-task hook compiled only into DIL's preview (`PREVIEW_HARNESS`), via `tools/docs-guides/performance/repeat.ps1`, three runs each. Results in `tools/docs-guides/performance/repeat-results.txt`. |
| APK size and size breakdown | `.\build.ps1 samples\perfguide`, `tools\size-report.ps1` |
| all raw dumps and logs | DIL's `tools/docs-guides/performance/results/` |

Caveats, honestly stated:

- **The frame times are noisy.** Other builds ran on the same machine during the
  measurements, which is why step 1's average spans 34–197 ms and why one
  threaded run shows a 70 ms frame. Steps 2–5 all ran at the display's period
  (about 5.9 ms at 180 Hz), so on this desktop their frame times cannot tell them
  apart. **The counts can**, and on a phone, a few times slower than this
  desktop, those counts are the difference between smooth and not.
- The phone numbers quoted (incremental layout's clock tick, partial redraw on
  an app, pacing, another app's heap, the OOM) are from the reference and the
  2026-10-15/16/18 investigations, on the Xiaomi test phone. They were not
  re-measured for this guide.
- The sample carries its own frame timer because, when this guide was written,
  the preview had none. Since 2026-10-19 `--dump-inspect` writes a `frametime`
  line (the device frame's CPU time: last, the average and max of the last 240,
  the worst of the run) and the panel shows the same under **frames**; it times
  `draw_device()` whole, so it is a little more than `frame_stats.cpp`'s figure.

Two rdilc findings came out of writing this guide, both fixed on 2026-10-19:

- `dilc --lint` did not flag step 1's `for c in root.contacts` (a 2000-row
  `list<Contact>` repeated in a ScrollView): `repeat-over-model` fired only on a
  *model*. It now also fires on a `list<T>` that is not written out literally,
  inside a ScrollView or a Flickable.
- `dilc --lint` printed some findings twice: a `Text` in a `Component` that a
  `Loader` shows is walked once in the Component and once in the Loader
  (DIL's `tools/docs-guides/performance/lint_dup_probe.dil`). Each finding is now said
  once.
