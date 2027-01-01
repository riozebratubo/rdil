# rdil reference

**Version 1.0.**

A small declarative UI language that compiles to Rust at build time. Layouts are
written in `.dil` files, `rdilc` turns each into a Rust module, and the
generated component paints itself with rdil's own draw list. What can be worked
out at build time is; the device runs straight-line Rust and nothing interprets
anything.

```
rdil_version.txt      rdil's version, read by the runtime and by rdilc
rdilc/                rdilc: the compiler, a host tool and a library build scripts call
crates/rdil/          the facade an app depends on: its features are DIL's dil_app() keywords
crates/rdil-core/     arenas, handles, timers, posts, workers, signals: no UI
crates/rdil-ui/       the runtime: box model, primitives, frame glue, component base, models
crates/rdil-render/   the renderer: draw list, font atlas, the GPU back ends
crates/rdil-text/     text beyond drawing: i18n catalogs, plurals, collation, hyphenation
crates/rdil-host-*/   the hosts: android, windows, linux, macos, and headless for tests
crates/rdil-sys/      platform calls (Win32, WinRT, JNI, D-Bus, ...) without crates.io
controls/             the controls, written in DIL: common/ and one directory per style
crates/rdil-net/      HTTP, WebSocket, TCP, UDP; .req requests
crates/rdil-json/     the JSON value, its parser and its printer
crates/rdil-search/   a typed needle matched against a name and scored (feature: search)
crates/rdil-sql/      SQLite and the .qry declared queries (feature: sql)
crates/rdil-zip/      a ZIP reader and writer
crates/rdil-qr/       QR codes from text (feature: qr)
crates/rdil-xml/      a pull XML parser, a stream reader
crates/rdil-doc/      DocumentPage: HTML with CSS, laid out and paginated
crates/rdil-pdfium/   PDFium, fetched and loaded for an app that reads PDFs (feature: pdfium)
crates/rdil-crypto/   random bytes, SHA-256/HMAC, BLAKE2b, Argon2id, AES-256-GCM, base64
crates/rdil-bt/       BLE central and Classic RFCOMM (feature: bluetooth)
crates/rdil-audio/    playing, recording, the mixer and codecs (feature: audio)
crates/rdil-notify/   system notifications, now and scheduled (feature: notifications)
crates/rdil-work/     background tasks and downloads the system runs (features: background_work, downloads)
crates/rdil-alarm/    alarm-clock alarms over the lock screen (feature: alarms)
crates/rdil-push/     Firebase Cloud Messaging (feature: push)
crates/rdil-dyn/      Host: layouts built at run time from JSON (feature: dynamic)
crates/rdil-color/    Material 3 dynamic colour, which the materialyou style reads
crates/rdil-test/     rdil's test framework: plain tests, Screen<T>, TestCase, goldens
crates/rdil-process/  starting programs (desktop, feature: process)
crates/rdil-media/    the photo and video library: MediaStore, a folder on a desktop (feature: media_library)
crates/rdil-video/    the Video element: files played through FFmpeg, loaded at run time (features: audio, video)
crates/rdil-files/    parallel scan, reads that leave the access time, times and attributes, the trash (feature: file_tools)
crates/rdil-tray/     SystemTrayIcon: an icon in the desktop's system tray (feature: system_tray)
crates/rdil-keepalive/ Android's foreground service: a task when content changes, app closed (feature: keep_alive)
debugger/             rdil-dap and rdbg: a debugger for rdil apps, over LLDB's lldb-dap
preview/              the preview: the same screens in a window on the desktop
samples/blank/        the app template: copy it to start an app of your own
samples/fetch/        the worked example for rdil_net and rdil_json
target/.../out/       the generated Rust, one file a .dil, in each build's OUT_DIR
```

The rest of this file is the reference: the language, the elements and
controls, how a host uses a component, [Networking](#networking), the renderer,
the desktop preview, the build, and what it all costs. [Versions and the generated API](#versions-and-the-generated-api)
says what a program can rely on from one rdil to the next,
[Diagnostics](#diagnostics) what rdilc says when something is wrong, and
[Debugging](#debugging) how a `.dil` is stepped through, in DILdbg or an IDE.

## Guides

This file is the reference. The guides beside it teach rdil with worked,
compiled examples; where one disagrees with this file or with `rdilc`, the
compiler wins.

| guide | what it covers |
| --- | --- |
| [Setting up a build machine](BUILD_ENVIRONMENT.md) | `install-deps-windows.ps1`, `install-deps-linux.sh`, `install-deps-macos.sh` (`-Video` / `--video` for apps that play video), or the same by hand; what downloads by itself |
| [Creating an app](CREATING_AN_APP.md) | an app from scratch: project, Rust ↔ UI, architecture |
| [rdil controls](controls/) | every control and its options, per style, with pictures |
| [State and data flow](STATE_AND_DATA_FLOW.md) | a cookbook: forms, master/detail, `<=>`, loading states, undo |
| [Custom controls and styles](CUSTOM_CONTROLS_AND_STYLES.md) | components of your own, theming, writing a style |
| [Graphics](GRAPHICS.md) | shapes, images, painting, shaders and effects |
| [Animation](ANIMATION.md) | animations, springs, gestures, frame pacing |
| [Bluetooth](BLUETOOTH.md) | scanning, connecting, data, remembering and binding a device |
| [Audio](AUDIO.md) | playing, recording, encoding, generating sound |
| [Targets](TARGETS.md) | Android, Windows, Linux, macOS: files, sharing, permissions |
| [Accessibility](ACCESSIBILITY.md) | `Accessible.*`, focus, keyboard, screen readers |
| [Testing](TESTING.md) | unit, screen and golden tests, preview scripting, device runs |
| [Performance](PERFORMANCE.md) | what costs what, profiling, memory, APK size |
| [Release](RELEASE.md) | versioning, signing, AAB, packaging per target |
| [`.qry` SQL](qry/) | declared SQL queries and schemas |
| [Debugging](debugging/) | layout bugs, memory on Android |
| [Beginners' guides](beginners/) | one short guide per module and feature, assuming no rdil and little programming |
| [From DIL to rdil](FROM_DIL_TO_RDIL.md#4-native-code-in-rust) | the Rust an rdil app needs, and every place Rust and rdil meet |

Two kinds of crate meet in an app, and they are not the same kind of thing:

| | built for | how it reaches the app |
| --- | --- | --- |
| `rdilc` | the **host** (the machine that builds) | a build dependency: the app's `build.rs` calls `rdilc::build::app()`, which writes the Rust of its `.dil` files into `OUT_DIR` |
| `rdil` and its crates | the **device** (arm64 Android, x64 Windows, ...) | dependencies the app links: the runtime, the renderer, the host for its platform, the modules its features turn on |

They cannot be one: rdilc is a compiler that runs while the app is built, the runtime
is what runs on the phone. The host crate (`rdil-host-android`, `rdil-host-windows`,
`rdil-host-linux`, `rdil-host-macos`) is picked by the target; on Android it is the
JNI glue, on a desktop the window system's.

## The shape of it

```dil
native {
thread_local! {
    pub static FRAMES: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
}
}

MainScreen : VerticalLayout {
    id: root

    property int    frames: 0   bind "FRAMES.with(|f| f.get())"
    property string title:  "Hello"
    property int    taps:   0

    property bool  warm:   taps > 0
    property color accent: warm ? "#7a5af0" : "#39394a"

    callback tapped(int)

    function readable(on: bool) -> color {
        on ? "#f2f2f7" : "#8e8e99"
    }

    spacing: 10
    padding: 16

    Rectangle {
        height: 72
        color: root.accent
        radius: 10
        onClicked: {
            root.taps = root.taps + 1
            root.tapped(root.taps)
        }
    }

    Text {
        text: "{root.taps} taps, {root.frames} frames drawn"
        color: root.readable(root.warm)
        pixelSize: 14
    }
}
```

## How reactivity works

There is no dependency tracking at run time and no interpreter. `rdilc` works out
every binding's dependencies statically, computes the **transitive** set each one
invalidates, and emits it as a constant bitmask:

```rust
const M3: [u64; 1] = [0x0000000000000138]; // property taps

pub fn set_taps(&mut self, cx: &mut Cx, c: &Ctx, v: i32) {
    if self.taps == v {
        return;
    }
    self.taps = v;
    self.dirty.or_sparse(main_screen_g::MASKS[main_screen_g::S_taps]);
}
```

So a write is one OR. `flush()` then walks the dirty slots in topological order
and re-evaluates only those, as straight-line Rust:

```rust
if self.dirty.test(main_screen_g::S_warm) {
    self.warm = self.taps > 0;
}
if self.dirty.test(main_screen_g::S_accent) {
    self.accent = if self.warm { Color::new(0xFFF05A7A) } else { Color::new(0xFF4A3939) };
}
```

A separate `kLayoutMask` says which slots affect geometry, so a colour change
repaints without re-running the layout, and an idle frame does nothing but paint.

Slot 0 is always the display scale. Every length reads it, so a density change
invalidates exactly the bindings that care and nothing else. A length a handler
wrote has no binding to give it again: the item remembers that it was written
and at which scale, and brings it along the next time it is laid out, so a
window dragged to a monitor of another DPI keeps `panel.width = 240` at 240 dp.
Scroll positions, a view's measured rows, a TableView's columns and a
SplitView's panes follow the same way, and so does the size of text that names
none once the host has said which scale it worked it out for
(`rdil_render::font::set_default_scale()`, which the desktop hosts call).

## Language reference

### Components

```
<Name> : <BaseElement> { ... }
<Name> { ... }                     // the same as <Name> : Item { ... }
```

The component *is* its root element. Multiple components per file are allowed;
all of them land in the same generated module. `native { ... }` at file scope is
Rust pasted verbatim into that module, which is how `bind` targets get declared (or,
usually, a `use` of the app's own module).

An id follows the rule: it starts with a lowercase letter or `_` (so `Dil`,
`Screen` or `Material` are never ids, and their namespaces stay reachable), and
it is not `parent`, `console`, a C++ keyword, or a member every generated class
has (`root` on an inner element, `type_name`, `sync`, `update`, `layout`,
`flush`, `item`, `later`, ...). Neither a property nor an id may be spelled like a
component, struct, enum or global the file knows (`property int Button` beside a
`Button { }`). A name that is a Rust keyword (`type`, `match`, `fn`) is written as a
raw identifier in the generated code (`r#type`), so it is fine as a property's name;
`native` bodies see it as `self.r#type()`.

### Properties

```
property <type> <name>                       // storage, default-initialised
property <type> <name>: <expr>               // with an initial value
property <type> <name>: <expr> bind "<c++>"  // also synced from C++ each frame
```

Types are `int`, `real`, `bool`, `string`, `color`, and the enums, structs, value
types and lists described under [Enums, structs and lists](#enums-structs-and-lists).

A name becomes a getter and a member of the generated class -- a property
`taps` is stored as `taps_` -- so it cannot be a C++ keyword (`class`,
`default`, `delete`, ...) or meet a name the generated class already has; rdilc
says so, rather than leaving it to the Rust compiler. That rules out:

- the members every generated component has: `root`, `build`, `create`,
  `destroy`, `type_name`, `type_info`, `resolve`, `dirty`, `up`, `self`, `ctx`,
  `changed`, `broken`, `completed`, `later`, `layout_dirty`, `last_bounds`,
  `last_scale`, anything starting `seen_`, and the numbered ones (`n2`, `h7`,
  `rep0`); on the element a repeated block makes, also `i` and `o` (the copy's
  index and its component);
- a name ending in `_` (`taps_` is `taps`'s storage), and the component's own
  name (its getter would be the constructor);
- a name rdilc makes from another declaration beside it: `fn_go` next to a
  function `go`, `emit_tapped` or `on_tapped` next to a signal `tapped`,
  `taps_given` next to a property `taps`, `n_box` next to an element whose id is
  `box`;
- in an app's own files, any name starting `dil_` -- a property, an id, a type, a
  global. That prefix is what rdilc calls the members and locals it writes, so
  nothing an app declares can ever be mistaken for one. (The controls rdil ships
  are rdil's own code, and do use it.)

An id, a struct or enum name, a field or a value cannot be a keyword either. A
property may be given once per element; a second `width:` on the same
element is an error rather than a quiet overwrite, and so is a second `id:`.

A `color` is written as a string: `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`, or one
of the CSS/SVG names a colour string takes — `"steelblue"`, `"Tomato"`, any case — or
`"transparent"`. It is read when the file is compiled, so a name rdilc does not know
is an error rather than black. A string is a colour only where a colour is wanted:
a column of names in a model stays a column of strings.

A property whose initialiser reads other properties is **derived**: it is
recomputed when something it depends on changes. Everything gets `<name>()` on the
generated class, spelled exactly as written in the `.dil`, and everything but a
`readonly` property gets `set_<name>()`.

A derived property follows the rule: a value given to it where the
component is used, through its Rust setter, or by one of the component's own
handlers, **replaces the binding** from then on. That is how a control's colours
default to the Theme and still take a colour of the screen's own, and how
`property real time: defaultTime` takes what `show(t)` assigns it. It costs one
`bool` per such property. `readonly property` keeps a binding to itself, and so
does a property that a state changes, that animates, or that a repeated block
follows: nothing assigns or gives a value to those.

```dil
Card : Rectangle {
    property real pad: 8
    property color ink: Theme.onSurface          // a screen may give it a value
    readonly property real twice: pad * 2         // nobody outside may
}

Screen : Item {
    property bool alarm: false
    Card { ink: alarm ? "#ff0000" : "#00ff00" }
}
```

`bind` takes a quoted Rust expression of the property's type -- a variable, a
field, a call: `bind "app::state.frames"`, `bind "rdil_net::in_flight()"`.
`sync()` reads it once per frame *drawn* and calls the setter only when the
value actually changed, so a bound property that sits still costs one
comparison, and one that moves dirties exactly what reads it.

**Grouped properties.** A component's property can be written with a dot, as
Both `icon.source` and `font.pixelSize`. It is one flat property
underneath -- `icon_source`, so Rust has `set_icon_source()` -- and is read and
written with the dot everywhere in rdil, including through an alias and from
outside:

```dil
Gauge : Rectangle {
    property real  needle.value: 0
    property color needle.color: "#ff0000"
    function nudge() { needle.value = needle.value + 1 }
}

Screen : VerticalLayout {
    Gauge { id: g; needle.value: 4; needle { color: "#00ff00" } }
    Text { text: "{g.needle.value}" }
}
```

### Callbacks

```
callback tapped(int)
signal picked(int which)          // the same thing under another name
signal moved(x: real, y: real)    // ...and with the other parameter form
```

gives Rust an emit and a typed reference to connect to
(`crates/rdil-ui/`) -- no `moc`, no RTTI, and nothing per instance until
something connects:

```rust
pub fn emit_tapped(&mut self, cx: &mut Cx, c: &Ctx, up: &mut dyn MainScreenUp, a0: i32);
// and what holds a MainScreen implements the trait rdilc writes beside it:
pub trait MainScreenUp {
    fn tapped(&mut self, cx: &mut Cx, c: &Ctx, from: &mut MainScreen, a0: i32) {}
}
```

### Functions

```
function readable(on: bool) -> color { on ? "#f2f2f7" : "#8e8e99" }
```

```dil
Counter : Text {
    property int taps: 0
    property int fps: 60

    function plural(n: int) -> string {
        if n == 1 { return "1 tap" }
        return "{n} taps"
    }

    function status() -> string {
        return "{plural(taps)} at {fps} fps"
    }

    function bump() {                 // no `-> type`: called for what it does
        taps = (taps + 1) % 10
    }

    text: status()
    onClicked: bump()
}
```

A body is a block of statements, and a body that is one expression returns it.

Parameter types and the return type may be left out:

```dil fragment
function add(a, b) { return a + b }      // a and b are typed by the first call
function label(n) {                      // returns a string: its returns say so
    if (n == 1) return "one"
    return "{n}"
}
```

An untyped parameter takes the type of the argument the first call passes for
it, and every later call is checked against that; a function nothing calls has
no call to take the types from, and is an error. Without `-> type` a function
returns what its `return` statements return, which have to agree (an int and a
real make a real, whichever comes first: `if (x < 0) return 0; return x * 0.5`
returns a real), or nothing when none returns a value. A native function, and
a global's, always writes its types: Rust cannot work them out.

A parameter may have a default, as a JavaScript one does, which a call that
stops short of it passes instead -- `ToolTip.show(text, timeout = -1)`:

```dil fragment
function show(text: string = "", timeout: real = -1) { ... }
// show(), show("Saved") and show("Saved", 2000) all call it
```

A default is a literal -- a number, a string, a bool or a colour -- so it means
the same at every call (rdilc puts a copy into each call that leaves it out), and
every parameter after one with a default has one too.

A function may read whatever a binding may, including other elements' properties and
geometry by id, but not `parent`: it belongs to the component, not to an element.
rdilc works out what each function reads, through every call it makes, so
`text: status()` depends on `taps` and `fps` exactly as if the binding had named
them.

A function that writes, by assigning a property or emitting a callback, itself or
through a call, can only be called from a handler. A binding that changed state
would make the order in which bindings run observable. Recursion, direct or
through another function, is an error.

In Rust a function is a member, `fn_<name>`, `const` unless it writes. One that
reads a length or geometry, or writes, takes the frame context as its first
parameter.

### Statements

Function and handler bodies are made of statements:

```dil fragment
let count = 0                   // the type is inferred...
let label: string = "none"      // ...or written
var later;                      // ...or taken from the first assignment
let a = 1, b = 2                // two locals; `var` and `const` are `let`
count += 1                      // also -=, *= and /=
count++                         // and --, ++i, xs[i]++, a.b--, as statements
if count > 3 { ... } else if count == 0 { ... } else { ... }
for i in 0..10 { ... }          // 0 to 9; the end is evaluated once
for (const x of xs) { ... }     // JavaScript's for-of: `for x in xs { ... }`
while count < 100 { count *= 2 }
do { count += 1 } while (count < 3)   // the body once, then while the test holds
break                           // and continue, return, return <value>
bump()                          // a call; tapped(count) emits a callback
```

A `continue` in a do-while goes to its test, as in JavaScript, and a do-while
whose body always returns is a function's end. JavaScript's `for (k in o)` walks
an object's keys, which rdil has no loop for (a map's keys are `for k in m.keys()`).

Locals are typed and block-scoped, and become Rust locals; there are no closures.
A local declared with neither a value nor a type, `var x;`, has the type of what
is first assigned to it, and cannot be read before that.
A `for` variable cannot be assigned, and neither can a parameter. A statement after
a `return`, `break` or `continue` in the same block is an error, and so is a
function with a return type whose end can be reached without returning. `return`
takes its value from the same line only, so a bare `return` at the end of a line
never swallows the statement below it; and `++`/`--` after a value belong to it
only on the same line, so a line that starts `++n` is its own statement.

**A local's type is its first value's**, which is where a port from JavaScript
can go quietly wrong: `var total = 0` is an int, and `total += price * 0.5` then
gives it a real, which is cut down to a whole number each time -- as
`total` kept the fraction. Nothing in it breaks rdil's rules, so it compiles; rdilc
warns, once per local, and says how to keep the fraction:

```
cart.dil:10:27: warning: 'total' is an int, as its first value was, so the real given to
it here is cut down to a whole number; declare it `let total: real` to keep the fraction, ...
```

`let total: real = 0` (or `= 0.0`) is a real from the start. A local declared
with its type, a property and a parameter take a real as `int` does, cut
down and without a warning: there the type was written.

### Spellings DIL accepts

A ported screen keeps its spellings: rdil takes the long ones and
JavaScript's own forms, and what remains different is the language's typing.

```dil
Recorder : Item {
    property int taps: 0
    property string last: ""

    function clock(t: real) -> string {
        const minutes = String(Math.floor(t / 60))
        return `${minutes}:${String(Math.floor(t) % 60).padStart(2, '0')}`
    }

    Component.onCompleted: {
        for (var i = 0; i < 3; i++) {
            taps++
        }
        if (taps > 2) last = clock(125)
        switch (taps) {
            case 3:
                last = last + " three"
                break
            default:
                last = ""
        }
        console.log("taps", taps, last)
    }
}
```

- **Statements:** `if (c) x` and `else` without braces, `while`, `switch` (no fall
  through between cases that do something: a case ends in `break`, `return`, or
  the `continue` of the loop it is in), `var` and `const` as `let`, the three-part
  `for`, `for (const x of xs)`, `do { } while (c)`, `i++` and `a.b--` as statements,
  template literals `` `${x}` `` (a template nested in another's hole interpolates
  too), single-quoted strings, `value => ...` and `(a, b) => { ... }`, and a block as
  a binding (`x: { ...; return v }`); a `;` after a handler's `{ }` or a child
  element separates members as it does after a value.
- **Null:** `a ?? b` is `b` where `a` is null and `a` otherwise. What can be null in
  rdil is a handle that names nothing (`h.valid` false), a native object not given,
  and a failed `re.exec(s)`; `null ?? b` and `undefined ?? b` are `b`; every other
  value (a number, a string, a struct, a list) is never null, so there `a ?? b` is
  `a` -- `b` is still checked, and has to be of `a`'s type. `a?.b`, `a?.f()` and
  `a?.[i]` read as `a.b` does: reading through a null handle or native object
  already gives the type's default ("" , 0, false) and calls nothing, so the chain
  cannot fail; `a?.b ?? c` is `c` when `a` is null, as JavaScript gives it. `??`
  reads its left side twice when it can be null, so one that calls a function is
  refused (put it in a let first).
- **Functions as values:** `property var f: (x) => x * 2` and `property var g:
  function(who: string) { return "hi " + who }` are `property function`s (below):
  `f(3)` calls it, and an instance may give it another body. An arrow or a
  `function(...) { }` written where a value goes -- `Dil.callLater(() => refresh())`,
  `h.closed.connect((sender) => sender.destroy())` -- is a function of the component
  that the value names; it reads what the component's functions read, and a
  handler's locals are not there (no closures). An untyped parameter is typed by the
  first call; an arrow whose body calls something that returns nothing returns
  nothing.
- **Declarations:** `signal changed` with no parentheses takes nothing.
- **Literals:** a regular expression after the `)` of an `if (...)` / `while (...)`
  header (`if (ok) /a/.test(s)`) and after an operator (`1 + /\d/.exec(s).index`),
  as JavaScript reads it -- rdil's own `if (a + b) / 2 > c { }` still divides; `1.e5`
  is 100000.
- **What JavaScript has and rdil does not** -- `try`/`catch`/`finally`, `throw`,
  `typeof`, `instanceof`, `in`, `new`, `delete`, `void`, `with`, `class`, the comma
  operator -- is one error each, "rdil has no X", saying what to write instead, and
  the construct is read past, so nothing after it cascades.
- **Conversions,** where a value is given (a binding, an argument,
  a return): a number where a string is wanted is written out; a real where an int is
  wanted is truncated; anything where a bool is wanted is its truth (0, "" and null
  are false, and so is NaN); a string where a number is wanted is the number it reads
  as, and so is a string in arithmetic other than `+` or compared with a number; a
  string where a colour is wanted is the colour it names.
- **`a || b` and `a && b` over two strings or two numbers** are one of the two values,
  as in JavaScript, wherever a bool is not wanted: `text: name || "Unnamed"`,
  `"Hi " + (name || "you")`, `n || 5`. Where a bool is wanted (`if (a || b)`,
  `visible: a || b`) they are the truth of it, as before.
- **Order:** operands and arguments are evaluated left to right, as JavaScript
  evaluates them -- `f() + g()` calls `f` first on every compiler -- and `xs[i()] = v()`
  reads its index before its value.
- **JavaScript's functions:** `String(x)`, `Number(x)` (of a string, JavaScript's
  reading of the whole of it: blank is 0, `"0x1f"` 31, `"Infinity"`, and anything that
  is no number NaN), `parseInt(s, radix)`/`parseFloat(s)`
  (the number the string starts with, as JavaScript reads it: `parseInt("12px")` is 12,
  `parseInt("ff", 16)` 255; of a number too; a string's `toInt()`/`toFloat()` want the
  whole string), `Number.fromLocaleString(locale, s)`, `String.fromCharCode()`,
  `console.log()` (and warn, error, info, debug: one line to stderr, logcat on
  Android), a list's `push(v)` and `concat(ys)`.
- **Scope:** a name not found on the element is looked for on the elements around
  it, outwards. A function or property declared on a child element is
  that element's (`zoomer.zoomTo(2)`, `onStepsChanged` on the child that declares
  `steps`); `parent.fn()` and `parent.parent.fn()` name the elements up the tree.
- **`property function f(p: T) -> R { ... }`** may be given another body where the
  component is used (`f: function(p) { ... }`, an arrow, or a function's name:
  `backButtonAction: toolbarBackAction`). `property function f(): null` has no body
  until then, and `f != null` says whether it was given one.
- **Anchors and placement:** an anchor given by a condition
  (`anchors.right: send.visible ? send.left : parent.right`); an attached property
  written through an id (`pane.SplitView.preferredWidth = w`); a Row child's
  `anchors.baseline` on an earlier sibling's baseline; `anchors.centerIn:
  Overlay.overlay` (a popup's own place); `width: SwipeView.view.width` on a page (the
  SwipeView sizes its pages). A Popup or Dialog whose content is one child takes that
  child's implicit size even when the child fills it.
- **Elements:** `Settings { category; property ... }` (and aliases saved
  through what they name); a second `Window` (a native window on the desktop, a
  full-screen layer on Android, with `onClosing`); a ListModel filled while running,
  its rows a struct `append` names; a standalone `ScrollBar` given to a view by id;
  an Instantiator in a Menu (its items keep their place); a MenuItem holding other
  items, with a `font` group and `click()`; a SpinBox `validator`; TextInput's echo
  modes by name; a painted item's `update()`; WheelHandler's `event.angleDelta` and
  `point.position`; PinchHandler's `onScaleChanged`.
- **Sizes:** a RowLayout's implicit height is the one at the
  width it has, so a wrapping Text with `Layout.fillWidth` makes the row as many
  lines tall as it wraps to; a TextArea in a ScrollView fills the view; a MenuItem
  and a MenuSeparator have an implicit height (`height: visible ? implicitHeight :
  0`); Button and RoundButton take `Material.background` as well as
  `Material.foreground`; `onVisibleChanged` follows the inherited `visible`, and an
  item shown from its first frame hears it become visible (a tab that loads when it
  is first shown).
- **The platform:** `Dil.platform.os` ("android", "windows", "osx", "linux"; the
  rest of `Dil.platform.*` there too) and
  `StandardPaths.standardLocations(StandardPaths.DownloadLocation)`.
- **A native object's property** reads through any property that holds the object
  (`log.yellowingTime`), polled each frame as it is on an element.

What rdil does not have: `Dil.binding()` at run time, a function stored in a property
while running (a dialog's `acceptedHandler`; give the dialog a mode instead), and
a Popup's `contentChildren`.

### Native Rust

Where Rust is the right tool, a function or a handler can be written in it:

```dil
Screen : VerticalLayout {
    id: root
    property string title: "Hello"
    property int    taps:  0

    function titleHash() -> int reads(title) native {
        let mut h: u32 = 2166136261;
        for b in self.title().bytes() {
            h ^= b as u32;
            h = h.wrapping_mul(16777619);
        }
        (h & 0x7fff_ffff) as i32
    }

    ScrollView { id: list; height: 120 }
    Text {
        text: "title hash {root.titleHash()}"
        onClicked: native {
            self.set_taps(0);
            let list = self.list_item();
            self.cx().tree.set_content_y(list, 0.0);
        }
    }
}
```

The body is pasted into the generated module, inside a method of the component's
native view (`<Component>Native`); the `.dilmap` beside it ([rdilc
--debug-lines](#rdilc---debug-lines)) maps its lines back to the `.dil`. Inside a
native body these are in scope, and they are part of the generated Rust surface:

| name | what it is |
|---|---|
| parameters | by their `.dil` names |
| `self` | the component's native view: `self.taps()` reads a property, `self.set_taps(v)` sets one and dirties what depends on it, `self.emit_tapped(n)` emits a callback (`camelCase` in the `.dil` is `snake_case` here) |
| `self.cx()` | the context, for rdil's calls that take one (`rdil_net::get(self.cx(), ..)`) |
| each element with an id | `self.<id>_item()`, its `ItemId` in the tree (`self.cx().tree.set_content_y(self.list_item(), 0.0)`); an instance of a component: `self.<id>_with(\|k, cx, c\| ..)` |
| `self.me()` | a handle to the component, for a closure that runs later: `me.with(cx, \|s\| ..)` reaches it then, or does nothing once it is gone |

rdilc cannot see what Rust reads, so a native function says it: `reads(...)` lists
what it reads besides its parameters, by name (`title`, `list.offset`,
`box.width`), and a binding that calls it depends on exactly those. `reads()`
says it reads nothing but its parameters. A native function with a `reads` list
takes `self` by shared reference, so a write does not compile, which is what makes it
safe for a binding to call. One with no list may
do anything, so only a handler can call it, directly or through other functions.
A native handler needs no list, because nothing reads what a handler does.

Element fields are the runtime's own storage. Assigning one from Rust, as in
`band.color = ...`, bypasses rdil: nothing that reads the property is recomputed,
and a binding on it overwrites the value the next time it runs. For a write that
updates what depends on it, set a component property with `self.set_<name>()`, or
assign in a rdil statement. In a component with native bodies, `self` and `c`
cannot be used as parameter names or element ids.

### Native elements, native objects and native types

Three declarations bring the app's own Rust classes into a `.dil`, as
a registration brings objects in. Each is written at file scope, and the
header it names is included by the generated one.

```dil fragment
// graphs.dil
native type RoastLog class "app::RoastLog" header "app/roastlog.h"

native object ProfileViewModel class "ProfileViewModel" header "viewmodel.h"
{
    function hasProfile() -> bool reads()
}

native object ProfileEditModel : ProfileViewModel class "ProfileEditModel" header "editmodel.h"
{
    readonly property real energy read getEnergy
    property int crackTime read getCrackTime write setCrackTime
    function loadProfile(id: int) -> bool
    function pointsCount() -> int reads()
    function select(row: int, on: bool, palette: list<string>) -> list<int>
    signal pointsChanged()
}

native element ProfileDrawer : PaintedItem class "ProfileDrawer" header "profiledrawer.h"
{
    property ProfileViewModel profileModel
    property bool showRor: false
    readonly property bool hasPreview: false
    signal imageSaved()
    function setOption(key: string, value: string)
}
```

- A **`native type`** is a Rust object the app owns, carried as a non-owning
  pointer (`app::RoastLog*`): null until given, compared by identity, passed
  through properties, parameters, returns and native element properties. rdil
  never reads into it; a global's native function that takes it does.
- A **`native object`** is one a component owns. Writing `ProfileEditModel { id:
  model }` in a component builds the Rust object (default-constructed) with the
  component's instance and destroys it with it; it is in the tree but not in the
  picture, as a Timer is. `model.loadProfile(7)` calls it; `onPointsChanged:`
  handles its signals, which are `rdil_core::signal::Signal<Args...>` members of the class
  (`crates/rdil-ui/`), or members of any other type with a
  `connect(callable)` (the shape of most signal libraries); they are raised at
  once when emitted inside a frame, else at the start of the next, on the frame
  thread. `model` is also a value of the object's type, so
  `profileModel: model` gives it to a native element, and `property
  ProfileEditModel m` holds one -- through which `m.loadProfile(7)` calls it, and
  a null `m` calls nothing and answers the return type's zero. `: Base` names
  the native type (or object) it derives from, and its pointer converts to that
  one's as Rust's does. Properties are the class's getters, read every frame they
  are read (`read getEnergy`), and, unless `readonly`, written through its setter
  (`write setCrackTime`). A function is called from handlers; one marked
  `reads()` may be called from a binding too, and is re-evaluated only when its
  arguments change.
- A **`native element`** is an element the app's type draws (D80): rdilc writes
  `ProfileDrawerBase` (a `PaintedBase` and each property's storage) and a trait,
  `ProfileDrawerItem: Default`, with `base()`, `base_mut()`, `paint(&mut self, p:
  &mut Painter<'_>)`, each property's getter and setter (a setter repaints), a signal's
  `emit_<name>(...)`, and the declared functions. The app's type holds a
  `ProfileDrawerBase` and implements the trait; `header "x.h"` names the Rust file
  beside the `.dil` it lives in (`x.rs`, a child module). A `readonly` property is the
  type's to set and is read back polled. See `crates/rdil-ui/src/painted.rs` for the
  Painter.

Functions of both take and return int, real, bool, string, color, a native type,
or a list of the first five (a `Vec`, by value).

### Enums, structs and lists

Declared at file scope, and shared by every component in the file:

```dil
enum Mood { Calm, Busy = 4 }

struct Stats {
    best: int
    moods: list<Mood>
    spot: point
}

MainScreen : VerticalLayout {
    property int       taps:    0
    property Mood      mood:    Mood.Calm
    property Stats     stats:   Stats { spot: point { x: 12, y: 34 } }
    property list<int> history: [3, 1, 4]

    function bump() {
        history.append(taps)
        if history.length > 5 { history.removeAt(0) }
        stats.best = taps              // writes all of `stats` back
    }
}
```

| rdil | Rust | notes |
|---|---|---|
| `enum Mood { Calm, Busy = 4 }` | `enum Mood` (`#[repr(i32)]`) | written `Mood.Calm`; interpolation prints the name; a property starts at the first value |
| `struct Stats { … }` | `struct Stats`, with `PartialEq` | built as `Stats { best: 1 }`, where a field left out is zero or empty |
| `point`, `size`, `rect` | `rdil_ui::value_types::Point`, `rdil_ui::Size`, `rdil_ui::Rect` | fields `x`, `y`, `width`, `height`; in Rust `width` is `w` and `height` is `h` |
| `font` | `rdil_ui::value_types::Font` | `family`, `pixelSize`, `weight` (100 to 900, 0 for none), `italic` |
| `image` | `rdil_ui::value_types::ImageSource` | `source`; a string literal will do, as `"#fff"` does for a colour |
| `list<T>` | `Vec<T>` | `length`, `xs[i]`, `for x in xs`, literals such as `[1, 2]` (ints and reals together make a `list<real>`: `[1, 2.5]`); `append`, `insert(i, v)` (`i` from 0 to `length`, which appends), `removeAt`, `clear`; `indexOf(v)` (-1 when absent) and `includes(v)`, searched with `==`, on a list of values (not of structs or lists); `join(sep)` (`","` by default, JavaScript's) writes a list of values out as one string; `concat(other)` is a new list, this one then `other`, of the same type; all four only read, so they may sit in a binding |

An enum's values, a struct's fields and a struct literal's fields are separated by
a comma (or `;`) or a line break: `enum Mood { Calm Busy }` is an error.

The types are declared in the generated module of their file, so app code and `bind`
use them by path: `s.set_mood(crate::main::Mood::Busy)`.

A struct or a list is a single value to the dependency graph. Reading
`stats.best` depends on `stats`, and changing any part of `stats` recomputes
everything that reads any part of it. Assigning a field or an element, or calling
a list method, changes a property in place, and dirties what reads it only if
something changed; that is a write, so only a handler, or a function only
handlers call, can do it. A local struct or list can be changed anywhere.

An index out of range reads the element type's default and writes nothing,
instead of crashing, and a preview build records it with the `.dil` line.
Changing a list inside a `for` loop over that same list is a compile error, and a
property's list is iterated over a copy, since the body may change state that
reaches it another way. An empty `[]` takes its type from where it goes. In an
`if`, `while` or `for` header a struct literal needs parentheses, as in
`if p == (Pair { a: 1 }) { … }`, because the `{` after a header starts the
statement's block. Structs and lists cannot be interpolated: interpolate their
fields, or a list's `length` or elements. The preview's panel edits all of these
types; see [App code, properties and callbacks](#app-code-properties-and-callbacks).

#### map&lt;K,V&gt;

```dil
MainScreen : Item {
    property map<int, bool> active
    property map<string, int> counts

    function press(n: int) {
        var a: map<int, bool> = active   // a copy: maps are heavy, like lists
        a[n] = true
        active = a                       // reassigned whole, so bindings notice
    }
    function release(n: int) {
        var a: map<int, bool> = active
        a.remove(n)                      // JS's `delete m[k]`
        active = a
    }
    function bump(name: string) {
        var c: map<string, int> = counts
        c[name] = c[name] + 1            // a missing key reads as 0, not an error
        counts = c
    }

    readonly property bool held60: active.contains(60)
    readonly property int  activeCount: active.length
    readonly property list<string> names: counts.keys()
}
```

`map<K, V>` is `BTreeMap<K, V>`, for a screen's own
point-to-note or pad-to-slot bookkeeping (a Keyboard's sounding notes, a
DrumPads' lit pads) — the same job `var` object literal did, without a
`var` type rdil does not have. `K` is `int`, `string` or `bool`, and any other
key type is a build error; `V` is any type a `list<V>` could hold. Keys are kept
in order, so `for k in m` and `m.keys()` go through them the same way on every
platform. Int keys go in ascending order, as JavaScript does for an object's
integer keys. String keys go in byte order, not in the order they were added. `m[k]` reads the value type's default when
`k` is missing, rather than logging an out-of-range read as a list's index
does — a JS-style lookup miss is routine, not a bug. `m[k] = v` inserts or
overwrites. `for k in m` iterates the keys (there is no `for k, v in m`
form); `m.length`, `m.contains(k)`, `m.keys()` (a `list<K>`, read-only, so it
may sit in a binding) and `m.remove(k)` round it out.

There is no map literal (`{}`/`{k: v}` never parses in rdil): a property with
no initializer starts empty, exactly as an uninitialized `list<T>` or
`string` does, and a scratch copy starts from an existing map value (as
`var a: map<int, bool> = active` above) rather than from a fresh literal.
Reactivity is the same "reassign the whole value" rule a `list<T>` property
already follows: a binding that reads `active` recomputes only when `active`
itself is assigned, whatever changed inside the copy that produced the new
value. A map is not reflected: it does not appear in `rdil_test` compares or
the preview's inspector, since it exists for app-internal bookkeeping rather
than state a screen's own layout depends on.

#### Native structs

```dil fragment
native struct ParamMeta class "osy::ParamMeta" header "ble/synthprotocol.h" {
    exists: bool
    name:   string
    min:    real
    max:    real
}
```

A **`native struct`** is a Rust struct the app already owns (plain
replacement, say), used as a rdil struct without rdilc generating its
definition: read by value in a binding, held in a `property list<ParamMeta>`,
returned from a native function. `class` names the Rust type (namespace
included) and `header` where it is declared; each field is the app struct's
own member of that name, so **the app's member names have to match the ones
written here** -- there is no separate Rust name for a native struct's field,
unlike a plain `struct`'s (where rdil's name and the generated member always
agree anyway). Only the fields listed matter to rdil: an app struct with more
members than are declared here is fine, and only the listed ones take part in
a binding's dirty check.

Two things a plain struct gets for free need a workaround for a native one,
because rdilc cannot add a member to a class it did not write:

- **A model's `changed()` flags** (`Row::F_field`, used by a `ListModel`'s
  `set`/`setProperty` and by a Repeater's per-field dirty check) live in a
  free `dil_flags_<Type>` namespace generated beside the native struct instead
  of as its own static members.
- **Equality** (`operator==`/`!=`, needed wherever a `list<T>` of it is
  compared -- `list<T>` is a `Vec<T>`, and `Vec`'s own
  `operator==` finds an element type's comparison only by
  [ADL](https://en.cppreference.com/w/cpp/language/adl), in the element
  type's own namespace) is written in that namespace, not the file's, even
  though everything else the file declares lives in the file's own namespace.
  A native struct in the global namespace gets its equality there too.

Do not give the app struct its own `operator==` as well: two visible ones for
the same pair of types is an ambiguous overload at every comparison, not a
silent pick of one. First user: an app's `ParamMeta`, `TrackConfig` and
friends (F5), as value types.

### Declarations, signals and lifecycle

```dil
Gauge : VerticalLayout {
    required property string label     // must be set wherever a Gauge is used
    readonly property int    hits: 0   // this component decides it
    property real value: 0

    signal bumped(int count)           // `callback` is the same thing

    Text { onClicked: { hits += 1; bumped(hits) } }
}

Screen : VerticalLayout {
    property int total: 0
    callback finished(int)

    onTotalChanged: { if total > 10 { total = 0 } }
    Component.onCompleted:   { total = 1 }
    Component.onDestruction: { finished(total) }

    Gauge { label: "left"; onBumped: { total += count } }
}
```

| | |
|---|---|
| `required property` | instantiating without setting it is a compile error; a component based on this one may give it on its own root, and is then complete |
| `readonly property` | no Rust setter, and a parent cannot set it on an instance; the component's own handlers can |
| `signal` / `callback` | one thing under two names: an emit runs the rdil handlers written on an instance, then whatever is connected -- `x.sig.connect(f)` in a .dil, `<name>_signal().connect(...)` in Rust (`crates/rdil-ui/`) |
| `on<Signal>` | handles a signal of the component an instance is of, with the signal's parameters in scope |
| `on<Property>Changed` | runs when that property really changed, on the component's root element |
| `Component.onCompleted` | runs once, in the first frame, after the first recompute -- for a component held by another as well as for a screen's own root |
| `Component.onDestruction` | in the destructor; it may read, emit and call native Rust, but not assign — there is no frame to recompute in, and rdilc rejects it. The app's screen is never destroyed, so on Windows, Linux and macOS its own handlers run when the app quits (`Component::dil_quit_()`), as a teardown would; those of the components inside it do not. A phone app is killed, not quit: save in `onSuspended` |

A watcher runs in the frame the value changed, after the recompute that changed
it, so what it writes is recomputed in that same frame. A watcher that sets
another off goes round again, up to eight rounds; whatever is left waits for the
next frame. "Really changed" is exact: a setter compares before it dirties, and a
watched property with a binding of its own compares its new value rather than
just assigning it.

### Aliases, default children, Connections, Binding and Timer

```dil
Card : VerticalLayout {
    id: card

    property alias caption:   heading.text    // read and write
    property alias cardWidth: card.width      // read only: layout decides it

    default property alias content: body.children

    Text { id: heading }
    VerticalLayout { id: body }
}
```

An **alias** is another name for a read or a write on something else: it has no
storage and no slot, so reading one depends on exactly what the full expression
would have, and writing one writes straight through — replacing whatever binding
the target had, the way an assignment in a handler does. It can name an element's
own property, an instance's declared property, or a `ScrollView`'s `offset`. It
can also name `x`, `y`, `width` or `height`, and those are **read-only**: in rdil
those names mean what layout worked out, not the size input that feeds it.
`implicitWidth` is measured on demand and needs a frame, so it cannot be aliased.
An alias is reached from Rust like any other property, and lengths come back in dp,
converted with the scale of the last frame drawn.

A **two-way binding**, `<=>`, links two properties that each hold a value, so
that each follows the other -- a TabBar and a SwipeView showing the same page, a
field and the property it edits, a delegate and its row:

```dil
Pager : Column {
    id: root
    property int page: 0
    property string title: ""

    TabBar {
        id: tabs
        currentIndex <=> root.page
        TabButton { text: "One" }
        TabButton { text: "Two" }
    }
    SwipeView {
        id: pages
        currentIndex <=> tabs.currentIndex
        Item { }
        Item { }
    }
    TextField { text <=> root.title }
}

Volume : Column {
    property real level <=> slider.value     // declared: starts as the slider is, 0.4
    Slider { id: slider; value: 0.4 }
}
```

A property is linked once: a second `<=>` on the same one is an error.

Written on an element, `w <=> o` is the side `w` of the link: **it starts as `o`
is**, and from then on each follows the other. Written on a declaration,
`property T p <=> id.w`, `p` is the side written, so `p` starts as `id.w` is
(taking over a constant the element gave `w`), and is then plain storage that a
handler, Rust or an instance's parent may set. `o` may be a property of the
component, an instance's declared property, a built-in element's property, a
global's, or -- inside a repeated block -- the row: `model.done`, `row.done` or
`modelData`, which is written back as `<list>[index].done`, so the list the
block follows changes and every other reader of it sees the change.

There is still one value and one owner a frame: `<=>` is compiled onto what rdil
already has.

- `w` keeps the ordinary binding `w: o`, which is what carries `o`'s changes to it.
- A watch on `w` -- the `on<W>Changed` an instance or a built-in element already
  offers -- writes `o` when `w` changes where rdilc cannot see it: inside the
  instance, in a TextField typed into, in a SwipeView swiped. It runs once a
  frame, as every watch does, and in the same frame thanks to the recompute that
  follows the watches.
- A handler assigning `w` writes `o` instead, so the binding is never replaced
  and the link survives; the new value comes back to `w` through it -- at the
  next recompute, so the same handler reading `w` again (`slider.value = 5;
  total = slider.value * 2`) still reads what it held before: read `o` there.

**Two properties of one component** are linked the same way, with no element
between them: `property int page <=> shown`, or `<=> root.shown`. `page` is the
binding `page: shown`, and whatever is given to `page` -- a handler's
assignment, its Rust setter, a value an instance is given -- is given to `shown`
instead, so the binding is never replaced. That is also what `page <=> me.shown`
means on the root of a component **based on another**, where `page` is the
base's property: the link is the derived component's, as if the base had declared
it. Links may form a chain (`a <=> b`, `b <=> c`); a ring is an error.

A list is linked the same way, and watched by a revision the holder compares
rather than by comparing the list itself every frame. What cannot be linked:
`x`, `y`, `width` and `height` on a built-in element, which the layout decides;
a `readonly` property computed from others (it cannot be written back); a row of a
`model<T>`, which the Rust that owns it changes; and anything that is not a
property -- `<=>` takes a name, `<id>.<name>` or a row, never an expression. A
plain (not `readonly`) property with a binding *is* accepted as the far side, and
the first write coming back through the link replaces that binding with the
written value, as an assignment from a handler would; declare it `readonly` to
have rdilc refuse the link instead.

**A one-way binding on a control is not broken by the control .**
`CheckBox { checked: item.done }` keeps its binding when the person taps the box:
the control's own write changes `checked` for now, and the next time `item.done`
changes the binding pushes it into `checked` again. Elsewhere the tap might have
broken the binding for good. What the tap does *not* do is write `item.done`
back -- that is what `<=>` (or an `onToggled` handler) is for.

A **`default property alias`** says where children written inside an instance go.
They still belong to the component that wrote them — they read its state and write
it back — they are just placed inside the named container:

```dil fragment
Card { Text { text: "{root.taps} taps"; onClicked: root.taps += 1 } }
```

**`Connections`** gathers handlers for a component held elsewhere in the tree,
instead of writing one on each instance. **`Binding`** writes a property while a
condition holds, and puts back what the element says for itself when it stops —
both compiled in, so the restore is exact and happens in the same frame:

```dil
Picker : Rectangle {
    signal picked(int which)
    onClicked: { picked(1) }
}

Screen : VerticalLayout {
    id: root
    property int   last:   0
    property bool  alarm:  false
    property color accent: "#7a5af0"

    Picker { id: left; height: 40 }
    Connections { target: left;  onPicked: { root.last = which } }

    Rectangle { id: band; height: 40; color: root.accent }
    Binding { on: band.color; value: "#ff0000"; when: root.alarm }
}
```

Neither is an element: they have no runtime object and take no room. A `Binding`
depends on the slot it overrides, so it is re-applied whenever that recomputes,
and the property it writes must have a value of its own — that is what `when`
going false goes back to. `on:` may also name the component's own property or
alias through its root's id (`on: root.title`): while `when` holds the Binding
wins; when it stops, a property with a binding gets its binding back, and a plain
one (or an alias, which writes what it points at) the value it had.

A function taking a `MouseEvent` takes the handler's event itself:
`function decide(mouse: MouseEvent) { mouse.accepted = false }` called as
`onPressed: (mouse) => decide(mouse)` lets the press through. Only the handler's
event, a `let` or another MouseEvent parameter is passed to one.

**`Timer`** is written in the tree, but takes no room, paints nothing
and takes no share of a layout's spacing; the only thing the tree does with it is
tick it:

```dil
Clock : Item {
    property int seconds: 0
    Text { text: "{seconds} s" }
    Timer { id: clock; interval: 1000; repeat: true; running: true
            onTriggered: seconds += 1 }
}
```

`interval` is milliseconds, not a length, so density never scales it.
`triggeredOnStart` fires once as it starts as well. Statements call
`clock.start()`, `clock.stop()` and `clock.restart()`. It is driven by the frame
clock, at most once a frame, and it keeps its beat: a tick found a little late
by its frame does not push the next one back, so `interval: 40` at 60 Hz comes
25 times a second (frames 3, 5, 8, 10...), not every third frame. If a frame
stalls past a whole interval the missed ones are dropped and the next is timed
from now — a timer that caught up would fire a burst of handlers
nobody asked for. `crates/rdil-ui/src/timer.rs` is its own
translation unit, so a screen with no Timer links none of it.

### Components inside components

A file reaches another file's components with `import`, whose path is relative to
the importing file:

```dil fragment
import "stat_card.dil"

MainScreen : VerticalLayout {
    id: root
    property int taps: 0
    StatCard { id: first; label: "taps"; value: "{root.taps}"; pad: 6 }
    Text { text: "{first.label} is {Math.round(first.width)} dp wide" }
}
```

An import brings that file's components, enums, structs and globals. A component
can hold any component that was imported, or declared earlier in the same file;
holding one declared later is an error, which is also what makes a cycle
impossible. Every `.dil` still has to be listed in `rdilc::build::app()` — an import
tells rdilc what a component costs, but that component is compiled in its own module.
Each file is written as the module `<name>`, so two of the app's files with one name
in two directories (`a/util.dil` and `b/util.dil`) are refused: they would both be the
module `util`; rename one.

An instance is an entry in the context's component store that the component holding it
names by a `Handle` (8 bytes), and the code for a component exists once however many instances there are. Setting
a property on an instance compiles to its generated setter, so what depends on it
*inside* that component is recomputed exactly as usual; reading one compiles to
its getter. An instance's resolved geometry — `first.width` and the rest — is read
like any other element's, and costs a layout pass the same way.

```rust
// in a native body: instances with an id get <id>_with()
self.first_with(|k, cx, c| k.set_label(cx, c, "from Rust".to_string()));
```

rdilc checks an imported component too, and keeps a summary of it: how many layout
passes its own bindings need, and which of its properties can change its size.
That is what keeps the guarantees whole across the boundary — the holder's pass
count covers what it holds, and a property that cannot change a card's size does
not invalidate the layout when it changes. What a parent sees of an instance is
its root element: writing children inside one is an error until `default property`
arrives.

### A component that is another component

A component can be based on a control, or on any component of its own, instead of
on an element: `Name : Base { }`, where `Base` is a component rdilc can find — one in
the same file or an import, or a control such as `Dialog`, `Button` or `MenuItem`.
What it writes is added to what `Base` is.

```dil
LibraryDialog : Dialog {
    id: root
    property string libraryId: "none"
    title: "Edit library"
    standardButtons: Dialog.Ok | Dialog.Cancel
    onAccepted: { root.libraryId = "accepted" }

    Label { text: "library {libraryId}" }
}

// Based on the one above: everything it has, plus more.
ConfirmedDialog : LibraryDialog {
    id: me
    property int taps: 0
    title: "Confirm"
    onRejected: { me.taps = me.taps + 1 }
    Label { text: "taps {taps}" }
}
```

It is done when the file is compiled, on the syntax tree, so `ConfirmedDialog` is
one component like any other: no second object, no virtual call, and nothing about
`LibraryDialog` is left to do at run time. A component that is based on one that is
itself based on another works, to any depth. What this means:

- **The properties, signals, functions, slots and constants** of the base are the
  component's own, and the ones it declares itself are added. Declaring one the
  base already has is an error.
- **`override function name(...) { }`** on the root is the exception: it takes
  the place of the base's function of that name, for the base's own calls of it
  too -- how a base leaves a step for what is based on it to say (`CheckBox`
  says what a click does to its state, inside the press handling every button
  shares). It must be called as the base's is: the same parameter types and
  return type. One based on the result overrides it again only by saying
  `override` again; a `property function` is given a body as a value instead.
- **A value written on the root** replaces the base's: `title: "Confirm"`. A
  property that is an alias goes to what it stands for; a readonly one is an error.
- **What is written inside** goes where the base puts what is written inside an
  instance of it, its `default property`. `header: Item { }`, `footer:`,
  `contentItem:` and the other slots take the place of what the slot held.
  Anything the base's own code names by id is kept out of sight instead of removed.
- **Both names of the root work.** The base calls its root `control`, yours `root`;
  each may be written where its author wrote it, and ids elsewhere in the two trees
  cannot collide (rdilc says which one when they do).
- **A handler on the root** of a signal the base declares runs *after* the base's
  own, with variables of its own; an `on<Signal>` a component writes on its own
  root is otherwise an error, and here it is what makes a derived component
  useful. Each handler is a body of its own: a `return` leaves that one and the
  next still runs, and any of them, at any level, may be native Rust (all but `Keys.on...`: rdilc does not
  emit those native yet). Three
  events have a rule of their own:
  - `onBackPressed` and `onClosing` answer something, so they are asked in that
    order until one takes the key or refuses to close; the rest are not asked. A
    native one returns a bool: from `onBackPressed`, whether it took the key; from
    an ApplicationWindow's `onClosing`, whether it *refuses*; from a Window's,
    whether the window *may* close.
  - `Keys.on...` handlers all run, and share the event: what one did to
    `accepted` the next one sees.
  - `Component.onDestruction` runs the other way round, the derived's *first*, as
    C++ destructors do: it still finds the base whole.

  A function given as a value (`textFromValue: function(value) { ... }`) is an
  answer rather than an event: a base and what is based on it cannot both give one.
- **States and animation**: a component has one set; a base that has states and a
  derived that adds some is an error.

An instance sets what the derived component declares and what the base does, in one
`ConfirmedDialog { title: "Other" }`, and reads and writes it through the same
accessors as any other component.

### Repeating an element

```dil
Rows : VerticalLayout {
    id: root
    property int   rowCount: 20
    property int   taps: 0
    property color accent: "#7a5af0"

    Text { text: "header" }

    for i in 0..root.rowCount {
        HorizontalLayout {
            height: 44
            Rectangle { width: 4; color: root.accent }
            Text { text: "Row {i + 1}"; onClicked: root.taps = i }
        }
    }

    Text { text: "footer" }
}
```

The count is live: `rowCount` is an ordinary property, and copies are created and
destroyed as it changes, in place among the container's other children. A block
holds exactly one element, and its bindings may read the loop variable, the
component's own state, and anything else a binding may read; its handlers write
back to the component as any handler does.

Each copy is an object holding that block's elements and its own dirty bits over
**the same slot table** as the component, so the masks rdilc computed are shared
rather than duplicated, and what changes outside is pushed into each copy before
it recomputes. A change outside a copy recomputes only the bindings in it that
read what changed. Copies are the one thing in rdil that is allocated, because
their addresses have to survive the run growing and shrinking; a copy that goes
away is destroyed at once, and the next one is built in its memory, so a block
allocates only when it grows past a size it has had before.

A block can hold blocks of its own, to any depth: each copy of the outer block has
its own copies of the inner one, and the inner copies read the outer copy's index,
row and elements as their own.

```dil
struct Group { title: string, size: int }

Groups : VerticalLayout {
    id: root
    property list<Group>  groups: [{ title: "a", size: 2 }, { title: "b", size: 3 }]
    property list<string> tags:   ["red", "green"]

    for g[gi] in groups {
        VerticalLayout {
            id: group
            Text { text: "{gi}: {g.title}" }
            for k in 0..g.size {
                Row {
                    for t in root.tags { Text { text: "{g.title} {k} {t}"; width: group.width / 4 } }
                }
            }
        }
    }
}
```

An element inside a block is there once per copy, so it can only be named from
inside that block -- an id there belongs to the block, and a block's elements may
reuse an id from outside it, which they then hide. A ListModel cannot be written
inside a block.

### If

```dil
Modes : Column {
    id: root
    property int mode: 0

    if root.mode == 0 {
        Text { text: "nothing yet" }
    } else if root.mode == 1 {
        Text { text: "one" }
    } else {
        Text { text: "{root.mode} of them" }
    }
}
```

Each branch is a block with a copy while its condition holds, and only then: a
branch that stops holding destroys what it made, and one that starts makes it
anew. A branch holds one element, as a repeated block does, and sits among the
container's other children where it is written.

### A delegate's own properties

The element a block makes can declare properties, one of each per copy -- the
state a delegate keeps for itself:

```dil
People : Column {
    ListModel {
        id: people
        ListElement { name: "Ada" }
        ListElement { name: "Grace" }
    }

    Repeater {
        model: people
        delegate: Rectangle {
            required property string name     // the row's `name`
            required property int index
            property bool open: false
            height: open ? 60 : 30
            Text { text: "{index}: {name}" }
            onClicked: open = !open
        }
    }
}
```

They are read and written by name from anywhere inside the block, and as
`<id>.<name>`. A property with a value that reads anything is computed, as a
component's is, and cannot be assigned. In a Repeater's delegate, a `required`
property named `index`, `modelData` or after one of the row's fields is given
that; anywhere else a required property has nothing to fill it and is an error.
The copy keeps its own values while rows are inserted and removed around it.

**Any element may declare properties** -- a child, an instance of a
component, an element deep inside a delegate:

```dil fragment
Row {
    AbstractButton {
        id: swatch
        property bool picked: false            // on an instance of a component
        readonly property color ink: picked ? "white" : "transparent"
        onClicked: picked = !picked
        contentItem: Rectangle { border.color: swatch.ink }
    }
}
```

Each is read and written by its bare name inside the element that declares it --
its bindings and handlers -- and as `<id>.<name>` wherever that
element can be named. Its value is checked where it was written, so its own bare
names mean what they would on that element. It is stored in the component (one
per copy when it is inside a repeated block) under a name of its own, which is how
the Rust API shows it. It cannot shadow a property the element already has, a
component's included; `required` stays for a component and for the element a
block makes, which have something to fill it; alias, default, persist and bind are
a component's.

Its `on<Name>Changed` is written beside it, on the element that declares it -- an
instance of a component included (`Button { property int taps: 0; onTapsChanged:
... }`), per copy inside a repeated block.

An instance also hears what every item has, as a built-in element does:
`onActiveFocusChanged`, `onFocusChanged`, `onVisibleChanged`, `onEnabledChanged`,
`onOpacityChanged`, `onWidthChanged`, `onHeightChanged`, `onXChanged`,
`onYChanged`, `onZChanged`, `onScaleChanged`, `onRotationChanged`, `onClipChanged`
and the implicit sizes', on a `TextField` or a `Button` anywhere -- in a `for`, an
`if`, a delegate or a `Component` too, each copy hearing its own.

### Component

A `Component` is an element written once and made wherever its id is used:

```dil
Cards : Column {
    id: root
    property bool wide: true

    ListModel { id: people;  ListElement { name: "Ada" } }
    ListModel { id: friends; ListElement { name: "Alan" } }

    Component {
        id: card
        Rectangle {
            required property string name
            height: 30
            Text { text: name }
        }
    }
    Component { id: banner;  Text { text: "everyone" } }
    Component { id: compact; Text { text: "..." } }

    Repeater { model: people; delegate: card }
    Repeater { model: friends; delegate: card }
    Loader { sourceComponent: root.wide ? banner : compact }
}
```

It is compiled where it is used, as if its element were written there, so it
reads the component around it and the block it is used in exactly as an element
written there would. `delegate: Component { Text { } }` is the same, written in
place. A Component holds one element and is used by its id.

### Loader

```dil
Panels : Column {
    id: root
    property bool shown: true
    property bool wide:  false
    property int  loads: 0

    Component { id: big;   Rectangle { height: 80; color: "#7a5af0" } }
    Component { id: small; Rectangle { height: 20; color: "#39394a" } }

    Loader {
        id: panel
        active: root.shown
        sourceComponent: root.wide ? big : small
        onLoaded: root.loads += 1
    }
    Text { text: panel.status == Loader.Ready ? "shown" : "hidden" }
}
```

A Loader is an Item holding the element its `sourceComponent` names: the id of a
Component, or a choice between ids, as `wide ? big : small` is, or a `Component`
written in place. Each Component it can name is a block with a copy while it is
the one named and `active` holds; changing the choice destroys one element and
makes the other. `status` is `Loader.Ready` while it holds one and `Loader.Null`
otherwise, and `onLoaded` runs once a new element has been made. Unless it is
given a size a Loader is as big as its element; given one on an axis, the
element takes it. `asynchronous` is accepted and changes nothing: the element is
made at once. `source`, a file loaded while running, is not there: everything a
Loader can show is compiled in. `item` is a handle
to the element it holds -- see [Creating while running](#creating-while-running)
-- typed when every Component it can name makes the same component, and an
`Item` handle otherwise; a handler reads it, a binding cannot.

### Instantiator

```dil
Alarms : Item {
    id: root
    property bool armed: true
    property int  armedCount: 0
    property int  rung: -1

    function ring(which: int) { rung = which }

    ListModel {
        id: alarms
        ListElement { ms: 500 }
        ListElement { ms: 1500 }
    }

    Instantiator {
        model: alarms
        active: root.armed
        delegate: Timer {
            interval: model.ms
            running: true
            onTriggered: root.ring(index)
        }
        onObjectAdded: root.armedCount += 1
        onObjectRemoved: root.armedCount -= 1
    }
}
```

A block whose copies are nobody's children: they take no room and are not drawn,
and are there for what they do -- a Timer, a Connections. The component ticks
them itself. `active: false` leaves it with none.

A Repeater's `onItemAdded` and `onItemRemoved`, and an Instantiator's
`onObjectAdded` and `onObjectRemoved`, run where the block is written, after
the recompute that made or removed the copy, with its `index` in scope. The
added ones are also given the copy, as `item` or `object`: a handle, typed when
the delegate is an instance of a component. A copy is its block's, so
`destroy()` on one does nothing; the model decides how many there are.

The preview's inspector lists every block with how many copies it has, how many
its pool keeps for later, how many it has made and dropped, and what a copy
weighs; `--dump-inspect` writes the same as `block` lines.

### Creating while running

`createObject`, typed and without strings: a statement creates an instance
of a component, or of an inline `Component`, into a container, and gets a
handle to it.

```dil
Card : Rectangle {
    required property int serial
    property string title: "note"
    property int    taps: 0
    signal closed()
    function bump(by: int) -> int { taps += by; return taps }
    function label() -> string { return "{title} {serial}" }
    width: 96; height: 40
    Text { text: label() }
}

Board : VerticalLayout {
    property Card       last
    property list<Card> kept
    property int        made: 0

    function add() {
        made += 1
        last = Card.create(board, { serial: made, title: "new" })   // at the end
        Card.create(board, { serial: 0 }, 0)                         // or at an index
        last.closed.connect(onClosed)
        kept.append(last)
    }
    function onClosed(sender: Card) { sender.destroy() }

    Text { text: "{board.count} cards" }          // a binding may read these two
    Flow { id: board }
    Row { id: shelf }

    Text {
        text: "tidy"
        onClicked: {
            for c in board.children { c.title = c.label() }
            if last.valid { last.parent = shelf }
            let any: Item = board.children[0]
            let card = any as Card
            card.bump(1)
        }
    }
}
```

**Creating.** `Card.create(container, { ... }, index)` -- or the spelling,
`Card.createObject(container, { ... })`, which is the same call -- makes a Card, gives it
the properties the literal names -- checked against Card's, and every
`required` one has to be there -- and puts it into `container`, which is an
element with an id that holds children: an Item, a Rectangle, a layout, a
positioner, a Flickable or a ScrollView. Without an index it goes at the end of
the container's children, and with one at that place among all of them. It is
created from a handler or a function a handler calls, never from a binding. The
container owns it from then on: it is laid out, painted, ticked and tapped as
what was written there is, and destroyed with the container's scope.

**Handles.** What `create` returns is a handle, typed by the component's name:
`Card` is a type, for a `let`, a parameter, a property or a `list<Card>`; `Item`
is a handle to any instance. A handle is a slot and a generation, so one kept
past its instance names nothing: `h.valid` is false, reading a property gives the
type's default, and writing one or calling a function does nothing. Through a
typed handle a statement reads and writes the component's properties and calls
its functions; an `Item` handle has `valid`, `destroy()` and `parent`, and is
cast with `h as Card`, which is a handle naming nothing when it is another type.
Handles compare with `==` and `!=`.

**An instance as a handle.** An element written in the tree that is an instance
of a component is a handle to itself wherever one is wanted, which is how a
control is handed the group it belongs to: `group: sizes`, where `sizes` is a
`ButtonGroup` written in the same screen. Its type is that component's, so
`property ButtonGroup group` takes it.

**Bindings.** A binding cannot read through a handle -- nothing would tell it
that what the handle names changed -- and a function that reads through one
cannot be called from a binding. What a binding can read is a container's
`count`, how many were created into it, and `children`, those instances as a
list of handles, typed when rdil creates only one type into it. Both are source
slots, polled once a frame, like a scroll position.

**Destroying and moving.** `h.destroy()` takes the instance out of its container
at once, so `count` and `children` no longer include it, and destroys it at the
end of the frame, so a handler that is running when it is asked never sees it
go. `h.parent = shelf` moves it into another container, which owns it from then
on.

**Signals.** `h.closed.connect(f)` connects a signal of the instance to `f`, a
function of the component that connects. `f` takes what the signal
carries -- `function onClosed(why: string)` -- or, one parameter longer, the
sender's handle first: `(sender: Card, why: string)`, `(sender: Item, why:
string)`. The same works on an instance written in the file, by its id
(`card.closed.connect(f)`), on the component's own signal (`picked.connect(f)`,
`root.picked.connect(f)`), and on a global's (`UI.toast.connect(f)`, whose
function takes only what it carries). `f` can also be a signal to emit with
what this one carries, a signal into a signal: one of the
component's own (`card.closed.connect(relayed)`) or a global's
(`card.closed.connect(UI.note)`), taking the first of its arguments, of the
same types. Connecting the same thing twice connects it once; `disconnect(f)`
undoes it, and either end going away drops it. Emitting costs a test until
something is connected. A built-in element's signals (a MouseArea's `clicked`)
are heard with `onClicked:` or a `Connections`, and an instance inside a
repeated block through a handle or its own handlers.

**Inline Components.** A `Component { id: note; Rectangle { ... } }` that some
statement creates, as `note.create(board, { body: "x" })`, is compiled once,
where it is written, and `note` is its handle type. Its element's own
properties are what a handle to it reads and writes; it has no functions or
signals. Like a delegate it reads the component, and the block it is written
in, so it can only be created from inside that block and into a container
inside it.

**Memory.** Instances come from a pool per type, which keeps the memory of the
ones destroyed for the next ones: creating and destroying the same number over
and over allocates nothing after the first time.

**From Rust.** Every container with an id has an accessor, and a component
creates into one with `create<T>()`:

```rust
let card: Handle<Card> = Card::create(cx, None);   // in the context's store
// (a handler's `Card.create(board, {...})` also puts it in `board`)
card.try_update(cx, |c, cx| { /* the Card, while it lives */ });   // None once it is destroyed
cx.tree.destroy_instance(Some(card_root));          // what a handle's destroy() does
```

A handle to a copy of an inline Component is a `Handle` of the block's type
(`RepN`). The preview's inspector counts what was created while running, by
type, in the screen and in what it created; `--dump-inspect` writes the same as
`created` lines.

### ListView and GridView

A view is a Flickable whose content is the rows of a model, with an element only
for the rows in view and within `cacheBuffer` of it. Written that way, or
with a block inside, which is the same view:

```dil
struct City  { name: string, country: string }
struct Photo { url: string }

Views : VerticalLayout {
    id: root
    property list<City>   cities: [{ name: "Lisbon", country: "Portugal" },
                                   { name: "Porto",  country: "Portugal" },
                                   { name: "Vigo",   country: "Spain" }]
    property list<string> tags:   ["red", "green", "blue"]
    property list<Photo>  photos: [{ url: "images/photo.jpg" }, { url: "images/logo.png" }]
    property bool         busy:   false

    ListView {
        id: cityList
        height: 400
        cacheBuffer: 80
        model: root.cities                      // an int, a list, a ListModel or a model<T>
        reuseItems: true
        currentIndex: 0
        highlight: Rectangle { color: "#2f2f3c" }
        header: Rectangle { height: 24 }
        section.property: "country"
        section.labelPositioning: ViewSection.InlineLabels | ViewSection.CurrentLabelAtStart
        section.delegate: Rectangle { height: 28; Text { text: section } }
        add: Transition { NumberAnimation { property: "opacity"; from: 0; to: 1; duration: 150 } }
        displaced: Transition { NumberAnimation { properties: "x,y"; duration: 150 } }
        delegate: Item {
            height: 44
            width: ListView.view.width
            Text { text: model.name; color: ListView.isCurrentItem ? "#f0c040" : "#e8e8ee" }
            onClicked: cityList.currentIndex = index
            ListView.onRemove: { ListView.delayRemove = root.busy }
        }
    }

    ListView {
        height: 40
        orientation: ListView.Horizontal
        for t[i] in root.tags { Text { text: "{i} {t}" } }
    }

    GridView {
        height: 240
        cellWidth: 90; cellHeight: 110
        flow: GridView.FlowLeftToRight
        model: root.photos
        delegate: Image { source: model.url; width: GridView.view.cellWidth }
    }
}
```

**Rows.** A row's size along the view is measured the first time it has a copy
and remembered. A row never measured counts as the average of those that were,
so `contentHeight` is an estimate until every row has been seen; when
a measurement differs from the estimate, the row at the top of the viewport
keeps its place and the content moves around it. Copies follow their rows
through inserts, removals and moves. `count` is the model's; `spacing`,
`orientation` and `cacheBuffer` are accepted, and so are `topMargin` and
`bottomMargin` (`leftMargin` and `rightMargin` along a horizontal one): room
before the first row and after the last, the header after the first and the
footer before the last. The other two do nothing, where a margin
across the view is the origin of a content that cannot move that way. A view's
`contentY` counts from where the margin starts, not where the rows do.

**Right to left.** `layoutDirection: Dil.RightToLeft` -- or `LayoutMirroring`,
which turns it over again -- lays a horizontal list out from the right, item 0
against the right edge and the rest running leftwards, and fills each line of a
GridView from the right, against the right edge; a vertical list's
rows stay where they are. A finger dragging right moves on towards the end, the
arrow keys swap, and `contentX` reads follows: the content's start
is x 0 and it runs into negative x, so `contentX` starts at minus the view's
width, `originX` is minus the content's width, `indexAt(x + contentX, y)` finds
the row under a point, and `atXBeginning` is the left end. As with `contentY`,
a header counts as part of the content.

**Reuse.** With `reuseItems: true`, a copy that scrolls away is set aside and
given the next row that comes into view: `ListView.onPooled` runs as it is set
aside and `ListView.onReused` as it is taken back, with its `index` and row
already the new ones. A removed row's copy is set aside too, once its `remove`
transition has played and nothing delays it, with the opacity, scale and
rotation it had when the row went. Without `reuseItems`, a copy that goes is
destroyed and its memory kept for the next.

**Rows changing.** A change to a view's rows touches only the rows' copies and
the view: copies below an insert are told their new index, and the view places
its content again in the same frame -- the screen is not laid out for it, and a
copy whose content changed size asks its view, not the screen. Section labels
follow their rows the same way. A view whose rows changed after the frame's
tick -- a timer's handler -- places them before it paints.

**The current row.** `currentIndex` is -1 for none; a view with rows and no
`currentIndex` written makes the first current. It follows its row, and changing
it moves the view, gliding, until the row shows -- or, with
`highlightRangeMode: ListView.ApplyRange`, until it lies between
`preferredHighlightBegin` and `preferredHighlightEnd`.
`ListView.StrictlyEnforceRange` keeps a row at the range's beginning: the row
there is the current one while the content moves, and a flick comes to rest with
one there. Arrow keys move it when the view has focus
(`keyNavigationEnabled`, `keyNavigationWraps`); `incrementCurrentIndex()`,
`decrementCurrentIndex()` and `currentItem`, a handle, are there too. A
`highlight` is placed under the current row, as big as it, and moves to it at
`highlightMoveVelocity` dp a second or over `highlightMoveDuration` ms.

**Snapping, positioning.** `snapMode: ListView.SnapToItem` brings a flick to rest
with a row at the start; `SnapOneItem` moves one row at most.
`positionViewAtIndex(i, ListView.Beginning / Center / End / Visible / Contain /
SnapPosition)`, `positionViewAtBeginning()` and `positionViewAtEnd()` -- which
include the header and footer -- `indexAt(x, y)` and `itemAtIndex(i)` are called
from handlers.

**Header and footer.** Elements, or Components by id, before the first row and
after the last. `headerPositioning` and `footerPositioning` are
`ListView.InlineHeader` (scrolling with the rows), `OverlayHeader` (held at the
viewport's edge) and `PullBackHeader` (going as the rows move on, coming back as
they move back), and the same for the footer.

**Sections.** `section.property` names a field of the rows -- a string, an enum
or an int -- as a literal, which rdilc checks. `section.criteria:
ViewSection.FirstCharacter` groups by its first character. A label -- a copy of
`section.delegate`, which reads `section` -- goes before each section's first
row with `ViewSection.InlineLabels`; `CurrentLabelAtStart` holds the current
section's label at the viewport's start until the next pushes it off, and
`NextLabelAtEnd` shows the next section's at its end. A delegate reads
`ListView.section`, `ListView.previousSection` and `ListView.nextSection`.

**Transitions.** `add`, `remove`, `move`, `displaced`, `addDisplaced`,
`removeDisplaced`, `moveDisplaced` and `populate`, as a positioner's are: played
for each row, moving its x, y, opacity, scale and rotation, and reading
`ViewTransition.index`. A row inserted plays `add` from where it goes; the rows
it pushes along play `addDisplaced`, or `displaced` when that is not written. A
removed row's copy stays while `remove` plays, and while
`ListView.delayRemove` -- written in its `ListView.onRemove` -- holds it.
`ListView.onAdd` runs for a copy made for an inserted row. Both run after the
recompute that changed the rows.

**GridView** is the same view of cells `cellWidth` by `cellHeight`, 100 dp each
when not written, as many across as fit: `flow: GridView.FlowLeftToRight` fills
lines down a vertical view, `FlowTopToBottom` columns along a horizontal one.
Arrow keys move along a line and a line at a time. It has no sections, spacing
or orientation. Its delegate's attached names are `GridView.*`.

The preview's inspector lists a view's delegate as a block, with its live copies
-- a screenful and the cache -- and its section labels as another.

### PathView

A PathView places its rows along a path -- the elements a `ShapePath` takes --
each copy centred on its point. A finger drags them along the path and flicks
them; `PathAttribute`s written between the elements give each copy numbers that
change with where it is, and `PathPercent` bunches the rows up or spreads them
out:

```dil fragment
PathView {
    id: carousel
    height: 200
    model: 12
    pathItemCount: 7                        // rows on the path at once; the rest have no copy
    preferredHighlightBegin: 0.5            // the current row rests half way along
    preferredHighlightEnd: 0.5
    path: Path {
        startX: 0; startY: 120
        PathAttribute { name: "itemScale"; value: 0.55 }
        PathQuad { x: carousel.width / 2; y: 96; controlX: carousel.width / 4; controlY: 90 }
        PathAttribute { name: "itemScale"; value: 1.0 }
        PathPercent { value: 0.5 }
        PathQuad { x: carousel.width; y: 120; controlX: carousel.width * 0.75; controlY: 90 }
        PathAttribute { name: "itemScale"; value: 0.55 }
    }
    delegate: Rectangle {
        width: 110; height: 150
        scale: PathView.itemScale
        z: PathView.itemScale * 10
        border.width: PathView.isCurrentItem ? 3 : 0
        onClicked: carousel.currentIndex = index
    }
}
```

**Where rows are.** `offset` is in rows: raising it moves every row forward
along the path. With `highlightRangeMode: PathView.StrictlyEnforceRange` -- the
default -- the row at `preferredHighlightBegin` is the current one while the
rows move, a flick comes to rest with a row there, and `currentIndex` written
eases the rows round to it over `highlightMoveDuration`, the shorter way unless
`movementDirection` is `PathView.Positive` or `Negative`.
`incrementCurrentIndex()` and `decrementCurrentIndex()` go round the end.
With `PathView.ApplyRange` the rows move only when the new current row is
outside the range -- to its end when the row went forward, to its start when it
went back -- and with `PathView.NoHighlightRange` only when it is not on the
path at all (`pathItemCount` below the row count), which brings it to the
path's end or start the same way. `positionViewAtIndex(i,
PathView.SnapPosition)` puts row `i` at the range's start, where the current
row rests; `Beginning` is the path's own start.
`snapMode`, `interactive`, `dragMargin`, `flickDeceleration`,
`maximumFlickVelocity`, `cacheItemCount`, `moving`, `flicking` and `dragging`
are the usual ones, except that how far a flick carries is now Android's fling curve's
to say, as it is for a [Flickable](#flickable), and the ride onto the row it
lands on is worked back from that -- so `flickDeceleration` is taken and no
longer read; `positionViewAtIndex(i, PathView.Beginning / Center / End /
Contain / SnapPosition)`, `indexAt(x, y)` and `itemAtIndex(i)` are called from
handlers. A `highlight` sits at the range's start, or moves to the current row
when no range is enforced.

**Attributes.** Each `PathAttribute`'s name is one a delegate reads as
`PathView.<name>`, a real, checked: an attribute has its value where it is
written, moves linearly between those points by length along the path, starts
at 0 where the path starts unless written there, and comes back to its first
value by the end when not written last. `PathView.onPath` says whether a copy is
on the path rather than waiting in the cache. A copy's attributes are computed
again as it moves, before it is measured, so what they size shows in the same
frame.

### TableView, HorizontalHeaderView and VerticalHeaderView

A TableView is a Flickable of cells, with a copy of its delegate only for the
cells in view. Over rows of a struct it names the fields its columns show; over
single values it has one column; over a `table<T>` from Rust the columns are the
model's:

```dil
struct City { name: string, country: string, people: int }

CityTable : VerticalLayout {
    id: root
    property list<City> cities: [{ name: "Lisbon", country: "Portugal", people: 545000 },
                                 { name: "Vigo",   country: "Spain",    people: 293000 }]
    property string sortKey: "name"

    function widthOf(column: int) -> real { return column == 0 ? 120 : 96 }

    SortFilterModel { id: sorted; model: root.cities; sortBy: root.sortKey }

    HorizontalHeaderView {
        height: 34
        syncView: cityTable                     // its titles: the table's columns
        delegate: Rectangle {
            implicitHeight: 34
            Text { text: display }
            onClicked: root.sortKey = display
        }
    }

    TableView {
        id: cityTable
        stretch: 1
        model: sorted
        columns: ["name", "country", "people"]  // fields of City, checked
        columnSpacing: 1
        columnWidthProvider: widthOf            // a function of the component, in dp
        delegate: Rectangle {
            implicitWidth: 100; implicitHeight: 32
            color: row % 2 == 0 ? "#24242e" : "#1c1c24"
            Text { text: display }              // the column's field, as text
        }
    }
}
```

**Cells.** A delegate reads `row`, `column`, `display` -- its column's field as
text -- and `model.<field>`, `modelData` and `index`, the row. A column is as
wide as `columnWidthProvider` says, or `setColumnWidth(column, width)` set, or --
neither, or the provider answering less than 0 -- the widest implicit width of
its cells in view when the column first came into view; 0 hides it. Rows
likewise, with `rowHeightProvider` and `setRowHeight`. Those sizes stay while the
table is scrolled, so scrolling never makes a column jump. Rows
that come, go or move (and a model given anew) size the columns again by the
cells then in view -- a row appended with a longer text widens its column, as
a rebuild happens; a cell that changes its own size where it stands waits for
`forceLayout()`. A provider is asked again when anything it reads changes. Cells leaving the view are
reused (`reuseItems`, true by default), with `TableView.onPooled` and
`TableView.onReused`.

**Methods.** From handlers: `positionViewAtCell(column, row, mode)`,
`positionViewAtRow` and `positionViewAtColumn`, with `TableView.AlignLeft |
TableView.AlignTop` and the rest; `columnWidth(c)`, `rowHeight(r)` and their
explicit and implicit forms, in dp, -1 for none; `isColumnLoaded`,
`isRowLoaded`, `clearColumnWidths`, `clearRowHeights`, `cellAtPosition(x, y)` --
a point, column and row -- and `itemAtCell(column, row)`. `rows` and `columns`
are read by bindings.

**Selection and editing.** The view holds the current cell and the selection.
`selectionBehavior` (`TableView.SelectCells`, `SelectRows`, `SelectColumns`,
`SelectionDisabled`) and `selectionMode` (`SingleSelection`, `ContiguousSelection`,
`ExtendedSelection`) say what a tap or an arrow key selects; Shift extends and Ctrl
toggles, and Ctrl+A selects all. Page Up and Page Down move by the rows in
view; Home and End go to the row's first and last cell, and with `SelectRows` (or
Ctrl) to the first and the last row; with no current cell yet a page key pages
from the first row. A delegate reads `selected`, `current`, `editing`
and `alternate` (with `alternatingRows: true`); `currentRow`, `currentColumn`,
`selectionCount` and `editingRow` are read by bindings, and `onCurrentChanged(row,
column, previousRow, previousColumn)`, `onSelectionChanged`, `onEditStarted` and
`onEditFinished(row, column, committed)` are signals, and so is `onActivated(row,
column)`: a cell tapped twice, or Return or Enter with it current, when no edit
began from it (`activated`; what opens a row of a file list), and
`onCellTapped(row, column, wasSelected)`: every tap on a cell, `wasSelected` true for a
plain first tap on a cell selected already (a file list's slow second click). Handlers call `select(row,
column)`, `toggleSelected`, `extendSelection`, `selectRange`, `selectAll`,
`clearSelection`, `setCurrentCell`, `isSelected`, `isRowSelected`,
`isColumnSelected`, `edit(row, column)`, `commit()` and `closeEditor()`.
`TableView.editDelegate: TextField { text: display; TableView.onCommit: { ... } }`
in the delegate is shown over the cell while it is edited (`editTriggers`:
`DoubleTapped | EditKeyPressed` by default, also `SingleTapped`, `SelectedTapped`,
`AnyKeyPressed`); Return or a tap elsewhere commits, Escape gives up. A header with `resizableColumns: true` takes a drag on a column edge.

**Headers.** A `syncView` takes the other view's column widths, spacing and
horizontal position (`syncDirection: Dil.Horizontal`), its rows' (`Dil.Vertical`),
or both, and moving either moves both. A HorizontalHeaderView without a model
shows its table's column names, or numbers the columns from 1; a
VerticalHeaderView numbers the rows; without a delegate each title is a Text.

### TreeView

A TreeView is a TableView over a tree: the top level, and after each expanded
node its children. The tree is a `tree<T>` from Rust, or a list property of a
struct whose children are a list of itself:

```dil
struct Node { name: string, size: int, children: list<Node> }

Files : Item {
    id: root
    property list<Node> nodes: [{ name: "src", size: 0,
                                  children: [{ name: "main.cpp", size: 12, children: [] }] }]

    TreeView {
        id: files
        width: fill; height: fill
        model: root.nodes                       // list<Node>, or a tree<File>
        columns: ["name", "size"]
        delegate: Rectangle {
            property string sign: hasChildren ? (expanded ? "v" : ">") : " "
            implicitHeight: 24
            Text { x: isTreeNode ? depth * 16 : 0; text: "{sign} {display}" }
            onClicked: files.toggleExpanded(row)
        }
    }
}
```

A delegate reads `depth`, `expanded`, `hasChildren` and `isTreeNode` -- whether
it is in the first column -- besides a table's names. `expand(row)`,
`collapse(row)`, `toggleExpanded(row)`, `isExpanded(row)`, `depth(row)`,
`hasChildren(row)`, `expandRecursively(row, depth)` and
`collapseRecursively(row)` -- row -1 for every top-level node -- are called
from handlers. Which nodes are expanded is the view's, kept by path: it outlives
a list changing or a tree reset, for the nodes still at the same place; with
`expandKey: "name"`, for the nodes whose keys from the top are the same, so a
list sorted again keeps them open, and a `tree<T>` whose app says
`moved(from, first, last, to, child)` keeps a moved node open. `onExpanded(row,
depth)` and `onCollapsed(row, recursively)` are said by the view's methods and
keys; Left and Right close, open and climb. `expandToPath([2, 0])` opens what is
above a node, and `rootPath: [2]` shows only that node's children as the top
level. A delegate reads `selected` and `current` as a table's does.

### DelegateChooser and ObjectModel

A view's -- or a Repeater's -- delegate can be a DelegateChooser, which makes
each row with the first `DelegateChoice` that matches it: `roleValue` against
the row's field `role` names (or `modelData`, without one), `index`, `row` and
`column`; a choice with none of them matches every row.

```dil
struct Message { kind: string, url: string, text: string }

Chat : Item {
    id: root
    property list<Message> messages: [{ kind: "text",  text: "Look" },
                                      { kind: "photo", url: "images/photo.jpg" }]

    ListView {
        width: fill; height: fill
        model: root.messages
        delegate: DelegateChooser {
            role: "kind"
            DelegateChoice { roleValue: "photo"; Image { source: model.url } }
            DelegateChoice { Text { text: model.text } }
        }
    }
}
```

A row whose field changes is made again with the choice that matches it now. The
chooser is a Loader underneath: the row's element is its child, sized by it.

An ObjectModel's items are elements of the component shown as a view's rows, as
these are: made once and kept, whatever scrolls, with `ObjectModel.index` in
each. A ListView, GridView or PathView over one has no delegate.

```dil
Pages : Item {
    ObjectModel {
        id: pages
        Rectangle { width: 300; height: 400; Text { text: "page {ObjectModel.index}" } }
        Rectangle { width: 300; height: 400; color: "#39394a" }
    }
    ListView {
        width: fill; height: fill
        model: pages; orientation: ListView.Horizontal; snapMode: ListView.SnapOneItem
    }
}
```

### Models

A block can run over a model instead of a range: `for c[i] in m { }` names each
copy's row `c` and its index `i`, and `for c in m { }` leaves the index unnamed.
`Repeater` is the same block written as an element, whose delegate reads
`model.<role>`, `modelData` and `index`:

```dil as=contacts_screen.dil
struct Contact { name: string, phone: string, star: bool }

Screen : VerticalLayout {
    property model<Contact> contacts bind "crate::app::contacts(cx)"   // Rust owns the rows
    property list<string>   tags: ["red", "green"]

    ListModel {
        id: basket
        ListElement { name: "Apples"; amount: 3; tint: "#e05a5a" }
        ListElement { name: "Kiwis";  amount: 5; tint: "#5ae07a" }
    }

    for c[i] in contacts {
        Text { text: "{i + 1}. {c.name}"; color: c.star ? "#f0c040" : "#e8e8ee" }
    }

    Repeater {
        id: fruit
        model: basket
        delegate: Rectangle {
            height: 36
            color: model.tint
            Text { text: "{model.name} x {model.amount}" }
            onClicked: basket.remove(index)          // removes its own row
        }
    }

    Row { for t in tags { Text { text: t } } }
    Row { Repeater { model: 5; Rectangle { width: 8; height: 8 } } }
    Text { text: "{contacts.count} contacts, {fruit.count} kinds, first {contacts.get(0).name}" }
}
```

The rows Rust owns are one model the app makes on first use and keeps on the context
(`rdil_ui::model::app_model`); `contacts(cx)` hands its id to the binding, and what the
app does to the rows (`app_model(cx, &M).push(..)` and the rest) reaches the copies:

```rust file=app.rs
use crate::contacts_screen::Contact;
use rdil_ui::model::{app_model, AppModelSlot, ModelId};

thread_local! {
    static M: AppModelSlot<Contact> = const { std::cell::Cell::new(None) };
}

pub fn contacts(cx: &mut rdil_ui::Cx) -> Option<ModelId<Contact>> {
    app_model(cx, &M).id()
}
```

A Repeater's `count` is how many copies it has, and `itemAt(i)` is the copy at
`i` as a handle to what it makes -- none out of range, which `if (rep.itemAt(i))`
asks.

What a model can be, and what a change to it does:

| model | what a change does |
|---|---|
| an `int` | makes or removes copies at the end, as a range does; `modelData` is the index |
| a `list<T>` property | `append`, `insert`, `removeAt`, `xs[i] = v`, `xs[i].f = v` and `clear` add, remove or change exactly that row; assigning the whole list, from rdil, from Rust or by its binding, starts the copies again |
| any other list | worked out as a binding is, and the copies start again when it comes out different |
| a `ListModel` | its methods add, remove, move and change exactly those rows |
| a `model<T>` property | whatever its Rust says, row by row; a different model starts the copies again |

Copies follow their rows. A row inserted or removed makes or drops one copy and
the others keep theirs, with `index` renumbered; a moved row's copy moves with
it; a changed row recomputes only the bindings in its copy that read the fields
the change names. So a delegate's own state -- an animation, a pressed button, a
text being edited -- stays with its row.

A block's model is followed through a queue: the model says what changed, and
the copies change at the start of the next recompute, where no handler is
running. That is what lets a delegate's handler remove its own row: the copy
goes away after the handler has returned. Past a few hundred notices in one
frame the queue gives up on them and starts the copies again, which is cheaper.

In a Repeater's delegate, `model.name` reads a role, `model.index` and `index`
the index, and `modelData` the whole row, which is what a model of plain values
has. Roles are never names on their own, so they cannot hide the component's
properties. A delegate that is a component is given its `required` properties
from the row: `required property string name` takes the
row's `name`, and `required property int index` the index. A Repeater with an
id has `count`, how many copies there are.

A native handler inside a block sees what one outside sees -- `self` is the
component, and elements by their ids, the copy's own included -- and the
copy's index and row by the names the block gives them.

#### ListModel

A ListModel is data, not something drawn: where it is written does not matter,
and it needs an id, or to be written as a Repeater's `model: ListModel { }`.
Its rows are a struct rdilc makes from the roles its ListElements write, named
`<Component>_<id>Row`: a whole number is an `int` unless some row writes a real,
`Math.PI` is a `real` and `Dil.AlignLeft` an `int`; a string is a
`string` -- also one that looks like a colour, `"#101"`, and a string is never taken as a
string for a colour by itself; a `color` property it is given turns it into one.
`true` and `false` are a `bool`, and `Mood.Calm` is that enum (an enum the file
declares). A role a row leaves out is the type's default. ListElements hold
literals only -- `dTr("Apple")` counts as one, translated as the rows are made.
With `rowType: Fruit`, a ListElement role that is not a field of `Fruit` is an
error.

What the file writes into it counts too: every `append`, `insert`, `set` and
`setProperty` on it, wherever it is written, adds the roles it gives as literals
-- so a ListModel with no ListElement at all, filled while running one often
are, has its rows (`m.append({ label: "a", score: 2 })`), and a role the
ListElements leave out can come from a write. A role only ever given something
that is not a literal says nothing of its type, and is an error that says to name
the struct: `rowType: Fruit` makes the rows that struct, and so does an
`append(Fruit { ... })` in a model with no ListElement.

A role can hold a list. A list of ListElements is a nested model -- its rows a
struct of their own, `<Component>_<id>_<role>Row` -- and a list of plain values a
`list<int>`, `list<real>`, `list<bool>` or `list<string>`:

```dil
Shelves : Item {
    ListModel {
        id: shelves
        ListElement {
            title: "Top"
            tags: ["new", "fiction"]
            books: [ ListElement { t: "Dune"; pages: 412 }, ListElement { t: "Emma"; pages: 300 } ]
        }
    }
    Text { text: shelves.get(0).books.count + " books, first " + shelves.get(0).books.get(0).t }
}
```

A nested model is read as any list is -- `count`, `get(i)`, as any list also
takes now, and as a delegate's `model:` -- and changed by setting the role
(`setProperty(i, "books", newList)`): `get(i)` gives a copy of the row, so
changing what it holds changes nothing in the model.

| | |
|---|---|
| `count` | how many rows, readable in a binding |
| `get(i)` | row i, readable in a binding; out of range is a default row |
| `append(row)`, `insert(i, row)` | a row, written as `{ name: "Fig", amount: 1 }` or as the struct |
| `remove(i)`, `remove(i, n)` | |
| `move(from, to)`, `move(from, to, n)` | `to` is where the first row ends up |
| `set(i, { amount: 9 })` | the roles written; the rest keep their values |
| `setProperty(i, "amount", 9)` | one role, named by a literal |
| `clear()` | |

Everything but `count` and `get` changes the model, so only handlers, and
functions only handlers call, may use them. A ListModel no statement changes is
compiled as a table of its rows; one that is changed is a `rdil_ui::model::VecModel`
started from that table.

`{ name: "Fig" }`, a struct literal without its type's name, is accepted
wherever the struct it must be is known: a method's argument, a property of
that struct type, an element of a typed list.

#### A model from Rust

A `model<T>` property is a model id (`Option<ModelId<T>>`) that Rust hands over, with
`set_<name>()` or `bind`; `rdil_ui::model::app_model()` keeps one an app fills. Its rows are a rdil `struct`, and rdilc gives the
generated Rust struct one flag per field, `T::F_<field>`, for saying which fields
a change touched:

```rust
use rdil_ui::model::{app_model, AppModelSlot, ModelId};

thread_local! {
    static BOOK: AppModelSlot<Contact> = const { std::cell::Cell::new(None) };
}

/// What `bind "crate::app::contacts(cx)"` reads.
pub fn contacts(cx: &mut Cx) -> Option<ModelId<Contact>> {
    app_model(cx, &BOOK).id()
}

let mut m = app_model(cx, &BOOK);
m.insert(0, c);                                    // each change says what it touched
m.edit_row(2, Contact::F_name, |r| r.name = "Ada".into()); // only what reads `name` is recomputed
m.move_rows(4, 0, 1);                              // row 4 now at 0
m.assign(rows);                                    // everything replaced
```

Notices come after the change. A model can be changed at any time, between
frames or in a handler; the notice asks for a frame (see
[When to draw the next frame](#when-to-draw-the-next-frame)). A model destroyed
while a screen follows it tells the screen, which then has no rows.

A frame's notices are applied together, and a burst merges: rows inserted one
at a time at the same place, or appended one after another, are one insert;
rows removed one at a time at the same index, or walking backwards, are one
removal; touching changes are one change. Only a burst of scattered notices
past 4,096 in a frame is taken as a reset, which makes every copy again.
`rdil_ui::model::VecModel<T>` is a model that announces its own changes -- `append`,
`insert`, `remove`, `move`, `set`, `edit` and `changed`, `clear`, `assign` --
and `row(i)` reads a row safely (`None` past the end).

In a binding, `contacts.count` and `contacts.get(i)` depend on what the model
holds: the component compares the model's revision, which every notice bumps,
once before and once after each frame's work. A model<T> cannot be written in
the .dil, held in a list, a struct, a `let`, a signal or a function, or changed
from rdil; Rust owns it. Its `bind` is read in preview builds too, since the
panel cannot edit a model: the preview's harness supplies what it names.

#### SortFilterModel

A SortFilterModel is another model's rows in an order of their own, without the
ones its filter leaves out. The source is never changed, and a view over it
follows each change of the source as one row inserted, removed, moved or
changed, so it keeps its copies:

```dil
struct Person { name: string, age: int }

Adults : Item {
    id: root
    property list<Person> people: [{ name: "Ada", age: 36 }, { name: "Tom", age: 9 }]
    property int    minAge: 18
    property string key:    "name"
    property bool   rising: true

    function adult(p: Person) -> bool { return p.age >= root.minAge }

    SortFilterModel {
        id: grownUps
        model: root.people                      // a model<T>, a ListModel, a list property, another one
        sortBy: root.key                        // a field's name; "" keeps the source's order
        ascending: root.rising
        filter: adult                           // a function of this component, taking a row
    }
}
```

`sortBy` written as a literal is checked against the rows' fields; a number, a
string, a bool or an enum sorts, and ties keep the source's order. What the
filter reads is followed: when it changes the rows are filtered again. The model
has `count`, `get(i)`, `mapToSource(i)` and `mapFromSource(i)`.

#### DelegateModel

A DelegateModel is a model with groups, whose delegate is the one the view
over it shows. Each row is in `items`, and in each `DelegateModelGroup` it
joined -- when it arrived, with `includeByDefault`, or since -- and the view
shows `filterOnGroup`'s rows:

```dil
struct Person { name: string, age: int }

Picker : VerticalLayout {
    id: root
    property list<Person> people: [{ name: "Ada", age: 36 }, { name: "Tom", age: 9 }]
    property bool onlyChosen: false

    DelegateModel {
        id: picker
        model: root.people
        groups: [ DelegateModelGroup { id: chosen; name: "selected" } ]
        filterOnGroup: root.onlyChosen ? "selected" : "items"
        delegate: Text {
            text: model.name
            color: DelegateModel.inSelected ? "#f0c040" : "#e8e8ee"
            onClicked: DelegateModel.inSelected = !DelegateModel.inSelected
        }
    }
    ListView { height: 200; model: picker }
    Text { text: "{chosen.count} chosen" }
}
```

A delegate reads `DelegateModel.in<Group>` and `DelegateModel.<group>Index`, and
assigns `in<Group>`. A group, by its id or as `picker.items` (or
`picker.persistedItems`), has `count`, `get(i)` and -- from handlers --
`remove(i, n)`, `addGroups(i, n, groups)`, `removeGroups` and `setGroups`, the
groups named as literals, and:

| | |
|---|---|
| `get(i)` | the item object: `model` (the row), `groups` (their names), `isUnresolved`, and `in<Group>` and `<group>Index` for every group |
| `move(from, to, n)` | rows of the group to another place in it; every group's rows follow one order, which this changes |
| `insert(i, row, groups)` | a row of the DelegateModel's own at `i` of the group (`insert(row)` at its end), in it, `items` and the groups named: an unresolved item |
| `resolve(from, to)` | the unresolved row at `from` gives way to the model's row at `to`, which takes its place |
| `create(i)` | the row's delegate, made now by the view and kept, as a handle: the row joins `persistedItems` |
| `onChanged` | on a DelegateModelGroup, with `removed` and `inserted`, each a `list<GroupChange>` of `index` and `count` |

`persistedItems` is every DelegateModel's own group: a view keeps the delegate of
a row in it when the row leaves the view. Over a `tree<T>`, a
DelegateModel shows the children of `rootIndex` -- a path, `[]` for the top --
and `modelIndex(i)` and `parentModelIndex()` give the paths to go down and up:

```dil fragment
DelegateModel { id: folder; model: root.files; rootIndex: root.at; delegate: Text { text: model.name } }
Button { text: "Open"; onClicked: { root.at = folder.modelIndex(0) } }
Button { text: "Up";   onClicked: { root.at = folder.parentModelIndex() } }
```

A DelegateModel's delegate goes to the one view whose model it is; written in
place, as a view's `model: DelegateModel { }`, it needs no id. A delegate that is a
`Package` has parts, each element in it naming its own with `Package.name`, and a
view whose model is `picker.parts.<name>` shows that part (each view has a
delegate of its own; see the limits).

#### table<T> and tree<T>

A `table<T>` property is a table model's id (`rdil_ui::tablemodel`), rows and columns
of cells, a TableView's model; a `tree<T>` property is a tree model's
(`rdil_ui::treemodel`), a TreeView's.
Both are handed over as a model<T> is, and announce their changes:

```rust
use rdil_ui::tablemodel::TableModel;
use rdil_ui::treemodel::TreeModel;

struct Sheet { rows: Vec<Vec<Cell>> }
impl TableModel<Cell> for Sheet {
    fn count(&self) -> i32 { self.rows.len() as i32 }                        // rows
    fn column_count(&self) -> i32 { 4 }
    fn cell(&self, row: i32, column: i32) -> &Cell { &self.rows[row as usize][column as usize] }
}
let sheet = cx.add_table_model(Sheet { rows });  // what a table property is given
cx.with_table_model(sheet, |s: &mut Sheet, log| {
    s.rows.insert(3, new_row);
    log.inserted(3, 3);                          // row notices, as a model's; columns changing is a reset
});

struct Files { /* ... */ }
impl TreeModel<File> for Files {
    fn child_count(&self, node: &[i32]) -> i32 { /* &[] is the top */ 0 }
    fn node(&self, path: &[i32]) -> &File { /* ... */ unimplemented!() }
}
let files = cx.add_tree_model(Files { /* ... */ });
cx.with_tree_model(files, |f: &mut Files, log| {
    log.inserted(&[2], 0, 1);                    // node {2} has two new children, first
    log.removed(&[], 4, 4);                      // the fifth top-level node went
    log.changed(&[2, 0], File::F_name);
});
```

A TreeView follows each notice as the rows it adds, removes or changes, so the
copies of rows elsewhere stay.

### Animation and states

A property animates when it says so, beside it:

```dil
Band : Item {
    property bool open: false

    Rectangle {
        width: open ? 240 : 64
        height: 40
        color: open ? "#7a5af0" : "#2a2a34"
        animate width, color { duration: 250ms; easing: ease-out }
        onClicked: open = !open
    }
}
```

Every change to an animated property moves from the value on screen to the new
one: its binding recomputing, a handler assigning it, a `Binding` or a state
switching it, a Rust setter. Anything that reads the property sees it on its way,
so a label bound to `band.width` counts along with it. A change while one is
running starts again from where the value is, with the whole duration. Nothing
animates into the first frame: the first value a property is given is a jump.

What animates is any `real` or `color` — an element's, `width` and `height`
included, or a component's own declared property. Animated geometry lays the
screen out on every frame it runs, which the inspector shows. `duration` is
required and takes a unit, `ms` or `s`, so a bare number cannot mean the wrong
one; `easing` is `linear` (the default), `ease-in`, `ease-out` or `ease-in-out`,
the CSS curves, or any of the curves below. Colours move premultiplied, so fading in from transparent does
not darken on the way. A width going from `content` or `fill` to a length starts
from the size layout last gave it; going the other way is a jump.

Slint's other options come with it: `delay: 150ms` waits before moving,
`iteration-count: 3` moves three times (`-1` for ever), and `direction` is `normal`,
`reverse`, `alternate` or `alternate-reverse`. `easing` takes every Slint name —
`ease`, `ease-in-quad` through `ease-in-out-circ` for quad, cubic, quart, quint,
expo, sine, back, elastic, bounce and circ — `cubic-bezier(0.68, -0.55, 0.27, 1.55)`,
and `Easing.OutBack` and the rest; the elastic and bounce curves are in
both spellings.

The clock is real time, advanced by each frame's `dt`, so an animation takes as
long at 120 Hz as at 60. Each animated property is a member of the component,
advanced first thing in a frame, which writes where it got to and dirties what
reads it: a running animation is an ordinary slot that re-dirties itself until
it arrives, so the dependency graph and the layout pass count are still the ones
rdilc computed. The runtime is `crates/rdil-ui/src/anim.rs`, which a UI that
animates nothing does not link.

A component can have **states**, written on its root element:

```dil
Panel : VerticalLayout {
    id: root
    property bool alarm: false

    states [
        open : {
            drawer.height: 72
            drawer.color: "#221d38"
            in  { animate drawer.height, drawer.color { duration: 350ms; easing: ease-out } }
            out { animate drawer.height { duration: 200ms; easing: ease-in } }
        }
        ringing when root.alarm : { pulse.color: "#e05a5a" }
    ]

    Rectangle { id: drawer; height: 24; color: "#2a2a34"; onClicked: state = open }
    Rectangle { id: pulse;  height: 24; color: "#39394a" }
}
```

`state` is a property of the component whose type is an enum of the state names
plus `base`, the state with none of them active: `MainScreenState` in Rust. The
first state, in the order written, whose `when` holds is active; while none does,
the state a handler last assigned is — `state = open`, `state = base`, or
writes them, `state = "open"` and `state = ""` -- or a conditional between names,
`state = state == open ? base : open`, which is the `if`/`else` assigning each.
Assigning a state that has a `when` is a compile error, because its condition
decides it, and so is a name that is not a state, or a state read from a value.
`state` reads like any enum property: `state == open`, `"{state}"`,
`onStateChanged`, and `card.state == CardState.lit` from outside.

A state changes elements' properties, named by id. Each property any state
changes gets one slot, which writes the active state's value, or what the element
says itself when none is active: its own binding, recomputed, or the value it was
built with, or what a handler has written since. So leaving a state restores
exactly. A state can also change the component's own properties, named alone
(`glow: 1`), and an instance's (`card.level: 0.5`). One state can build on another:
`open extends lit : { }` changes everything `lit` does, and what `open` says itself
wins; it does not take `lit`'s `in` and `out`.

`in { }` and `out { }` say how properties move when the state is entered or
left, and take over from a property's own `animate` for that one change; entering
wins over leaving when both name a property. They can name any animatable
property, not only the ones the state changes, which is how `glow` above moves
with the state. Outside a state change a property uses its own `animate`, or
jumps if it has none.

The element form of states is below, under States as elements. Inside a repeated block an
`animate` works, once per copy, but a state or a transition cannot name what is in
one.

### Animation elements

Animation elements:

```dil
Pulse : Item {
    property string note: ""
    property int    pulses: 0

    Rectangle {
        id: stage
        width: 300; height: 120
        onClicked: { if beat.running { beat.stop() } else { beat.start() } }

        Rectangle { id: square; x: 16; width: 60; height: 60; color: "#7a5af0" }
        Rectangle { id: badge; x: 270; width: 20; height: 20; color: "#f0c040" }

        // A value source: runs from the start, and moves what it is written on.
        NumberAnimation on rotation { from: 0; to: 360; duration: 2s; loops: Animation.Infinite }
    }

    SequentialAnimation {
        id: beat
        loops: Animation.Infinite
        onStopped: { note = "stopped" }

        ParallelAnimation {
            NumberAnimation { target: square; property: "x"; to: 250; duration: 700
                              easing.type: Easing.InOutCubic }
            ColorAnimation  { target: square; property: "color"; to: "#e05a5a"; duration: 700 }
        }
        PauseAnimation  { duration: 200 }
        ScriptAction    { script: { pulses += 1 } }
        PropertyAction  { target: badge; property: "visible"; value: pulses % 2 == 1 }
        NumberAnimation { target: square; property: "x"; to: 16; duration: 900
                          easing.type: Easing.OutBounce }
    }
}
```

| | |
|---|---|
| `NumberAnimation`, `ColorAnimation` | move numbers (an `int` is rounded) and colours from `from` to `to` |
| `RotationAnimation` | a NumberAnimation with `direction`: `RotationAnimation.Numerical`, `Clockwise`, `Counterclockwise` or `Shortest` |
| `PropertyAnimation` | either of the first two, by what it names |
| `RotationAnimator`, `ScaleAnimator`, `OpacityAnimator`, `XAnimator`, `YAnimator` | Animators: one property each of `target` (or of what they are written `on`), no `property`. The first three run in fast frames ("Fast frames" in `crates/rdil-ui/`, docs/ANIMATION.md 9.1), as does any NumberAnimation on an item's `rotation`, `scale` or `opacity` |
| `SequentialAnimation`, `ParallelAnimation` | their children one after another, or all at once |
| `PauseAnimation` | waits `duration` |
| `PropertyAction` | sets `value` at its place in a group; any type |
| `ScriptAction` | runs `script: { … }`, statements as a handler's are |

What an animation moves is `target` or `targets: [a, b]` with `property` or
`properties: "x, y"` — literal names, which rdilc resolves: an element's property, an
instance's declared property, or the component's own on its root. A name that does not
exist, or a property that is not a number where a NumberAnimation expects one, is a
compile error, not a warning at run time. Written `on` a property, an animation moves
that property of the element it is written in and starts by itself, as a value
source does; the animations in a group written `on` one move it too.

`from` and `to` are in the property's own units — dp for a length — and can be
bindings; `from` left out is wherever the property is when a pass starts. `duration`
is milliseconds, written bare or with a unit, `0.3s`. `loops` counts
passes, `Animation.Infinite` for ever. `running` and `paused` can be bound, and read
back; `start()`, `stop()`, `restart()`, `pause()`, `resume()` and `complete()` are
called from handlers, on the animation at the top of a group. `alwaysRunToEnd` lets a
stopped animation finish the loop it is in. `onStarted`, `onStopped` and `onFinished`
— `finished` only when it ran to its end by itself.

`easing.type` takes every curve, `Easing.InQuad` to `Easing.CosineCurve`, with
`easing.amplitude`, `easing.period` and `easing.overshoot`; `Easing.Bezier` takes
`easing.bezierCurve: [x1, y1, x2, y2, x, y, …]`, six numbers a segment ending at 1, 1.
Each curve draws the standard line for the same numbers: rdil's tests hold every one,
at every setting, to within 2e-4 of the reference tables.

None of these is an item. Each is a member of the component, ticked at the top of every
frame with that frame's time, and what it moves became a pair of generated functions
that write the property as a binding would and dirty what reads it. An animation's
writes leave a binding in place: the binding takes over again when what it
reads changes. So a running animation is one more source of writes, and the dependency
graph and pass counts rdilc computed hold; one moving geometry lays the screen out on
every frame it runs.

`start()` asks, and the next frame begins: the pass takes its `from`, says `started`
and counts that frame's time. An animation started while the component is being built
waits for its bindings to be computed once. Signals are said at the top of a frame,
never in the middle of a recompute.

The runtime is `crates/rdil-ui/src/animation.rs` for the clock, with a translation unit
per kind (`crates/rdil-ui/src/animation.rs`, `anim.rs`) and the curves in `easing.rs`. An animation element cannot be written inside a
repeated block.

### Behavior, springs and smoothing

A `Behavior` is another way of writing what `animate` does, and it is the same thing:

```dil
Grow : Item {
    property bool wide: false
    Rectangle {
        width: wide ? 300 : 100
        height: 40
        Behavior on width { NumberAnimation { duration: 250; easing.type: Easing.OutBack } }
        onClicked: wide = !wide
    }
}
```

A Behavior holding one `NumberAnimation` or `ColorAnimation` that says nothing but
a constant `duration` and `easing` compiles to exactly the code `animate width
{ duration: 250ms; easing: Easing.OutBack }` does. Anything else in a Behavior — a
spring, a smoothed move, a group, a handler, `enabled` — runs as that animation, and
the animations in it that name no target move the Behavior's property:

```dil
Springs : Item {
    id: root
    property bool on:     false
    property bool shown:  true
    property bool smooth: true

    Rectangle {
        id: ball
        x: on ? 250 : 30
        width: 40; height: 40
        Behavior on x { SpringAnimation { spring: 2; damping: 0.2; epsilon: 0.25 } }
    }
    Rectangle {
        y: 60; width: 40; height: 40
        opacity: shown ? 1 : 0
        Behavior on opacity {
            enabled: root.smooth
            SequentialAnimation { PauseAnimation { duration: 100 }  NumberAnimation { duration: 200 } }
        }
    }
}
```

Every change to the property — its binding recomputing, a handler, a state, Rust —
starts the animation again from where the value is, towards the new value. The first
value a property is given is a jump, as with `animate`. A state's transition that
names the property takes over for that change; `enabled: false` makes changes jump.
A property has one Behavior or one `animate`, not both.

`SpringAnimation` pulls the value to its target: `spring` is the pull, `damping`
the drag (at most 1), `mass` divides both, `epsilon` is how close counts as at rest,
`velocity` limits its speed, and `modulus` wraps it — 360 for an angle goes the short
way round. It is rdil's own continuous spring, solved exactly for each frame, so
every frame rate traces the same motion. The numbers are stated per 16 ms, and
rdil turns them into rates a second that decay and ring the same way: the same
numbers overshoot, peak and settle, to within a few milliseconds,
though not frame for frame. It keeps its speed when its target changes while it
moves, which is what makes it good at following a finger. With no `spring` it
moves at `velocity`, and with neither it jumps.

`SmoothedAnimation` eases up to `velocity` units a second, cruises, and eases onto
its target; `duration` caps how long a move takes and `maximumEasingTime` how long
easing in and out may — half of it easing in, half easing out; `0` is a steady
speed all the way — and `reversingMode` — `SmoothedAnimation.Eased`,
`Immediate` or `Sync` — says what happens when the target moves the other way. Both
also work as ordinary animation elements, with a `target` and a `to`.

The runtime is `crates/rdil-ui/src/spring.rs` (springs and smoothed followers) and the
animation module for a Behavior's tree. Not yet: a
Behavior inside a repeated block — `animate` works there — and `targetValue`.

### States as elements

States can be written as elements, with transitions as animation
elements:

```dil
Card : Rectangle { property real level: 1 }

Screen : Item {
    id: root
    property real wide:   300
    property int  opened: 0
    property bool alarm:  false

    state: "lit"
    states: [
        State { name: "lit"; PropertyChanges { target: band; color: "#7a5af0" } },
        State {
            name: "open"
            extend: "lit"
            PropertyChanges { target: band; width: root.wide }
            PropertyChanges { target: band; height: root.wide; explicit: true }
            PropertyChanges { target: card; level: 0.5 }
            PropertyChanges { target: tag; visible: false }
            AnchorChanges { target: tag; anchors.left: undefined; anchors.right: parent.right }
            ParentChange { target: chip; parent: dock }
            StateChangeScript { name: "count"; script: { root.opened += 1 } }
        },
        State { name: "ringing"; when: root.alarm; PropertyChanges { target: band; opacity: 0.25 } }
    ]
    transitions: [
        Transition {
            from: "*"; to: "open"; reversible: true
            SequentialAnimation {
                NumberAnimation { properties: "width"; duration: 300; easing.type: Easing.InCubic }
                PropertyAction { target: tag; property: "visible" }
                ColorAnimation { duration: 200 }
                ScriptAction { scriptName: "count" }
            }
        }
    ]

    Rectangle { id: band; width: 100; height: 40 }
    Card      { id: card; y: 50; width: 80; height: 40 }
    Rectangle { id: tag;  anchors.left: parent.left; y: 100; width: 40; height: 20 }
    Rectangle { id: dock; y: 200; width: 200; height: 60 }
    Rectangle { id: chip; width: 20; height: 20 }
}
```

A component's root has one form or the other. A `StateGroup` — anywhere in the
component, with an id — has a set of its own, written as elements, with its own enum
and its own `state`: `mood.state = "busy"` in a handler, `mood_state()` in Rust. Both
forms follow the rules above: `when` in order, else the state last assigned; one slot
per changed property, so leaving restores exactly; names checked when the .dil is
compiled. A state's name becomes a Rust enum value, so it is letters, digits and
`_`, and not one of Rust's own words (`auto`, `default`, `delete`, …); `base` and
`state` are taken. Printed -- `"mode: " + root.state`, `"{grp.state}"` -- a state is
its name, and the state with no name is `""`. `state = busy ? "loading" : state` keeps the state when the
condition is false. An instance's own states are set from its holder as
`card.state = "lit"`.

`PropertyChanges` names its target, or writes `band.height: 60` without one. It
changes an element's property, an instance's or the component's (`target: root`).
`explicit: true` takes the value once, when the state is entered, instead of
following its binding; `restoreEntryValues: false` leaves the value in place when
the state is left. A handler that writes a property while a state holds it writes
what the property goes back to: the state's value shows until the state is left.
`extend: "lit"` takes everything `lit` changes.

`AnchorChanges` sets or, with `undefined`, removes the edges and centres of a child
of an Item, a Rectangle, a MouseArea or a Flickable; `fill` and `centerIn` are not
among them. Every state's anchors are checked for cycles. `ParentChange`
moves an element that is not anchored into another of those four, named by id: with
`x` and `y` (and `width`, `height`, `rotation`, `scale`) it takes those; without, it
keeps its place on the screen. Both jump, unless the transition that runs has an
AnchorAnimation or a ParentAnimation, below.

`StateChangeScript` runs its `script` when the state is entered. A named one is
left to the transition when the transition that runs has a `ScriptAction {
scriptName: }` naming it, which then runs it in its place in the sequence.

A state change picks the transition that matches it best: `from` and
`to` are state names, lists of them (`"lit, ringing"`) or `"*"`; a name scores more
than `"*"`; `reversible: true` also matches the change the other way, and then the
transition runs backwards — its groups last to first, every curve mirrored, so what
went in last comes out first. `enabled` can be bound. Inside, an animation with no
`target` moves every property the change moves that it names in `properties`, or,
naming none, every one of its type; with no `to` it goes to the state's value. A
`PropertyAction` holds back what it names until it runs. A change while a
transition runs stops it and starts the next one from where the values are.
Properties no animation moves jump when the state changes.

Each Transition is a member of the component, like every animation element, and
starts in the frame after the state changes.

`AnchorAnimation` and `ParentAnimation` go in a state's Transition. An
AnchorAnimation moves what an AnchorChanges moves — every item the states anchor anew,
or those in `targets` — from where it was towards where its anchors put it, with
`duration` and `easing`; the container places it on the way, so what is anchored to it
follows. A ParentAnimation runs the animations inside it together, and those that move
x and y move them from where the item was on the screen; with `via: someItem` the item
is held there while they run — drawn with its children, above what it holds — and goes
into its new parent when they are done. `target` narrows it to one item.

```dil fragment
transitions: [
    Transition {
        AnchorAnimation { duration: 300; easing.type: Easing.OutCubic }
        ParentAnimation {
            via: card
            NumberAnimation { properties: "x,y"; duration: 300 }
        }
    }
]
```

### Positioner transitions

A Row, a Column, a Flow or a Grid can move its items into place instead of putting
them there:

```dil
Shelf : Item {
    property int count: 3

    Row {
        spacing: 8
        add: Transition {
            NumberAnimation { properties: "y"; from: -30; duration: 450; easing.type: Easing.OutBack }
            NumberAnimation { property: "opacity"; from: 0; duration: 450 }
        }
        move: Transition {
            NumberAnimation { properties: "x"; duration: 450; easing.type: Easing.OutCubic }
        }
        for i in 0..count { Rectangle { width: 36; height: 36 } }
    }
}
```

`add` runs for an item that appears — a new copy of a repeated block, or a child whose
`visible` turns true — `move` for one that the others push somewhere else, and
`populate` for every item the first time the positioner is laid out. The transition is
played for each item on its way, each at its own time, and moves that item's `x`, `y`,
`opacity`, `scale` and `rotation`: `x` and `y` when an animation names nothing, and
nothing else. `x` and `y` are from the positioner's corner; without `to` they go where
the positioner puts the item, and the other three to the item's own value. An item is
laid out where it is shown, so a binding reading its `x` follows it; opacity, scale and
rotation are drawn over the item's own until it arrives. A new item starts at the
positioner's corner, so an `add` usually says `from`.

`ViewTransition.index`, `ViewTransition.destination` (a point) and
`ViewTransition.targetIndexes` can be read in the values of the animations inside, as
in `PauseAnimation { duration: ViewTransition.index * 30 }`; each is worked out for the
item being moved. Because the transition is played again from its start for each item,
it holds NumberAnimation, PropertyAnimation, RotationAnimation, PauseAnimation,
PropertyAction and the two groups, with no handlers, and it is never started, stopped
or read by name. The runtime is `crates/rdil-ui/src/view_transition.rs`, which a screen
without positioner transitions does not reach.

### Controls

`controls/` holds controls written in rdil rather than hosted on a widget from
the toolkit underneath: they obey the same layout model as everything else, they
are read the same way, and they are themed by setting properties.

A .dil that writes `Button { }` gets the control without importing anything; one
that never mentions a Button never opens the file. A component the app declares
itself, or imports, wins over the shipped one of the same name, and then the
shipped one is left out of the build entirely, so there is one class of that name
rather than two. What is compiled is a .dil like any other, so the class exists
whether it is used or not and the linker drops what nothing reached.

#### Styles

Controls come in **styles**, chosen when the app is built:

```rust
// build.rs
rdilc::build::app(&["ui/main_screen.dil"], &rdilc::build::Options::default());   // Material, the default
rdilc::build::app(&["ui/main_screen.dil"], &rdilc::build::Options { style: "simple".into(), ..Default::default() }); // flat and violet, dark by default
```

The preview takes the same style (`tools\preview.ps1 -Style`, or the app's `build.rs`).
Only the chosen style is generated and linked. `controls/common/` holds what every style shares -- each control's
behaviour, its states and the holders its artwork goes in -- and
`controls/<style>/` the style's artwork (small components such as
`ButtonBackground`) and its `Theme`. A file in the style's directory wins over
one of the same name in `common/`, so a style can also ship a whole control of
its own. rdilc takes `--controls <dir> --style <name>` and looks in
`<dir>/<style>`, then `<dir>/common`; the build passes both.

| style | looks like |
|---|---|
| `material` | Material 3's baseline scheme, light by default; a Button is tonal, filled with the accent when `highlighted`, text only when `flat` |
| `simple` | flat, rounded, a violet accent, dark by default; a Button is filled with the accent |
| `material2` | Material 2, from its specification: its baseline colours, type scale and component sizes, the press ripple, elevation shadows and the dark theme's elevation overlays. See [Long names and the material2 style](#long-names-and-the-material2-style) |
| `fluent` | Windows 11 (WinUI 3's Fluent Design). See [The fluent style](#the-fluent-style) |
| `cupertino` | iOS (Apple's Human Interface Guidelines). See [The cupertino style](#the-cupertino-style) |
| `materialyou` | Material 3 Expressive with dynamic colour: the phone's wallpaper colours on Android 12+, a scheme made from a seed everywhere else. See [The materialyou style](#the-materialyou-style) |
| `neu` | a neumorphic material: soft raised and carved surfaces lit by one lamp, every colour worked out from one surface colour. See [The neu style](#the-neu-style) |

#### The materialyou style

`STYLE materialyou` is Material You: Material 3 Expressive's controls (2025),
coloured by dynamic colour. Where `material` has Material 3's fixed baseline
colours, this style works its colours out while running:

- **On an Android 12+ phone** they are the phone's own, made from its wallpaper
  and its "Wallpaper & style" choices -- from Android 14 the roles themselves
  (`system_primary_light` and the rest), on 12 and 13 a scheme laid on the
  system's tonal palettes. `Screen.dynamicColors` is non-zero when there are
  some, and changes when they do.
- **Everywhere else**, or when the app gives a colour of its own, a scheme is
  made from a **seed**: `Theme.seedColor`, else `Material.primary` or
  `Material.accent` on the ApplicationWindow, else Windows' accent colour, else
  Material's baseline purple, `#6750A4`. Setting any of them opts out of the
  wallpaper's colours; `Theme.useSystemColors: false` does too.
- **`Theme.variant`** shapes a seed's scheme as Android's styles do:
  `"tonalSpot"` (the default), `"neutral"`, `"vibrant"`, `"expressive"`,
  `"fidelity"`, `"content"`, `"monochrome"`, `"rainbow"`, `"fruitSalad"`.
  **`Theme.contrastLevel`** runs from -1 (reduced) through 0 (standard) and 0.5
  (medium) to 1 (high). **`Theme.specVersion`** is 2025, Material 3 Expressive's
  colour rules, or 2021, Material You's first; the 2025 rules cover tonal spot,
  neutral, vibrant and expressive, and the other variants use 2021's either way.
- Every Material 3 colour role is a Theme property: `primary`,
  `onPrimaryContainer`, `surfaceContainerHigh`, `tertiaryFixedDim`,
  `inverseSurface` and the rest, and `Theme.m3("secondary_container")` reads one
  by its Material name.

The schemes come from `rdil_color` (`crates/rdil-color/`), a Rust
translation of Google's Material Color Utilities on its Rust HCT core
(`third_party/mcu`, Apache 2.0). DIL's `tools/materialyou/scheme-check.ps1` holds
it to the Java library: every role of 7,200 schemes -- 40 seeds, 9 variants,
light and dark, 5 contrast levels, both specs -- comes out identical. An app may
call `rdil_color::make_scheme()` itself; an app on another style links none of it.

The controls are Material 3 Expressive's:

- A Button is the filled tonal button (secondary container), `highlighted` the
  filled one (primary), `flat` the text button, `checked` a selected toggle
  (primary). They are 40 dp pills whose corners **morph** a little under the
  finger -- to `Theme.buttonPressedShape` (0.7) of their radius, so 20 dp becomes
  14 -- on a springy curve, and back.
- The Switch is 52 x 32: off, an outlined track with a 16 dp thumb; on, a primary
  track with a 24 dp thumb carrying a tick; 28 dp while pressed. The thumb lands
  with a slight bounce.
- The Slider has a 16 dp track split by a 4 dp **bar handle**, 44 dp tall, with a
  6 dp gap either side and a stop dot at the far end (a dot per step when it is
  discrete); the bar narrows to 2 dp while held. The RangeSlider has two.
- The ProgressBar is 4 dp with a 4 dp gap between the done and the rest, and a
  stop dot. `wavy: true` (or `Theme.progressWavy` for every one) makes the done
  part Material 3 Expressive's wave -- linear and circular, determinate and
  indeterminate -- with `Theme.progressAmplitude` and `Theme.progressWavelength`;
  a BusyIndicator takes `wavy` (`Theme.busyWavy`) the same way.
- `LoadingIndicator { running: loading }` is the shape-morphing loading indicator:
  seven shapes, one into the next as it turns, 48 dp, `contained: true` for its
  round container. Every style has it, coloured from `Theme.loadingColor`,
  `loadingContainedColor` and `loadingContainerColor`; stopped, it draws nothing
  and asks for no frames.
- The CheckBox's tick and the RadioButton's dot spring in.
- A TextField is Material 3's filled field: rounded top corners, an indicator
  line along its foot that thickens to 2 dp in primary with focus.
- Menus are 16 dp cards on surface container low with rows highlighted in
  12 dp rounded shapes; dialogs are 28 dp; the drawer has 16 dp end corners;
  menus, popups and dialogs cast Material's soft key shadow.
- Keyboard focus is Material 3's focus ring: 3 dp in `secondary`, 2 dp outside.

**Motion** is Expressive's springs, drawn with the easing curves closest to
them: `OutBack` with Material's overshoot for what moves or changes shape, and
`OutCubic` for colour and opacity. `Theme.motionFastSpatial` and its kin hold the
times. **Dark mode** follows the system (`Theme.followSystemDark` is true).

**The face** is the platform's -- Roboto on a phone -- unless the app packs
**Roboto Flex**, which the style then draws in everywhere. It is opt-in: list the
folder with the app's fonts (about 290 KB; see `crates/rdil-test/fonts/roboto-flex/README.md`):

```toml
# Cargo.toml
[package.metadata.rdil]
fonts = ["../../controls/fonts/roboto-flex"]
```

```rust
// build.rs
rdilc::build::app(&["ui/main.dil"], &rdilc::build::Options { style: "materialyou".into(), ..Default::default() });
```

`samples/materialyou` is the showcase: the controls gallery under a card that
changes the seed, the variant, the contrast and the spec while running.

#### The cupertino style

`STYLE cupertino` draws the controls the way UIKit does. The colours are iOS's
semantic colours (`systemBlue`, `label`, `secondaryLabel`, `systemFill`,
`separator`, `systemGroupedBackground`, ...) in their light and dark variants;
the blur of bars and sheets is replaced by the solid colour it settles to.
Sizes are the HIG's on every platform: 44 dp targets, 17 sp body text, 10 dp
corners on fields and cells and 14 dp on menus and alerts.

- A Button is the *tinted* one: the tint at 15% behind tint-coloured text.
  `highlighted` makes it the filled button, `flat` the plain one. A press dims
  the button; there is no ripple, rim or shadow.
- The Switch is a 51 x 31 UISwitch, green when on, with a white shadowed thumb
  that stretches under a finger.
- The CheckBox is SF Symbols' `checkmark.circle`, a 22 dp circle filled with
  the tint and a white tick when on; the RadioButton is the same circle with a
  ring and dot.
- The Slider has a thin track and a 28 dp white thumb with a soft shadow.
- A TextField is a 10 dp rounded well of the tertiary system fill with no rim.
- List rows are grouped-table cells: they turn grey under a finger and are
  separated by a hairline that starts 16 dp in from the left.
- Menus, popovers and alerts have 14 dp corners, no rim and a wide soft shadow.
  The page is the grouped background and the tool and tab bars the bar fill.
- Keyboard focus, which iOS has only with a hardware keyboard, draws a soft
  outline of the tint outside the control.

**Dark mode** follows the system like `fluent` (`Theme.followSystemDark` is true
and the root ApplicationWindow keeps `Theme.dark` in step). **The tint** is
`systemBlue`, `#007AFF` light and `#0A84FF` dark; `Material.accent` or
`Material.primary` on the ApplicationWindow give an app's own colour, which stays
the same in both appearances. `Theme.tint` reads it.

The text is the platform's own face, since San Francisco cannot be bundled.
`Theme.desktopScale` is 0.8 as in the other touch-sized styles.

#### The neu style

`STYLE neu` is a neumorphic material: every control is the page's own surface,
raised out of it or carved into it, and lit by one lamp. It is a port of
[neu](https://neu.beyondtheinnovation.com), a theme for React (MIT; its notice
is `controls/neu/LICENSE-neu.txt`), and keeps that theme's rule: **one colour is
the whole input.**

- **The surface.** `Theme.surfaceLight` and `Theme.surfaceDark` are the surface
  in each mode. The shadow pair, the faces, the edges and the text are all
  worked out from the one in use, in OKLCH and by contrast (`Dil.oklch`,
  `Dil.contrasting`): text is the surface blended towards black or white until
  it stands 7 to 1 against it, quiet text 4.5 to 1. Set the two and the whole
  app is reskinned, its hue kept. Dark mode is the other surface and nothing
  else.
- **The lamp.** `Theme.lightAngle` is where it stands, in degrees clockwise
  from the top: 315, the top left, unless written. Every shadow and every
  face's gradient follows it, and it may change while the app runs.
- **The depth.** `Theme.depthDistance` (12 dp) and `Theme.depthBlur` (24 dp)
  are how far a full-depth shadow is thrown and how soft it is; a control
  takes a share of them (a key all of it, a text box a third, a check box a
  quarter). `depthShade`, `depthAlpha`, `highlightAlpha`, `faceShade` and
  `glintAmount` tune the pair, the faces and the lit hairline a dark surface
  gets.

What the controls are:

- A Button is a domed key made of the surface, with a dark shadow away from
  the lamp and a lit one towards it. Held or checked it sinks: the pair turns
  inside the shape and the face turns over, quickly down and slowly up. Depth
  is the state, so nothing changes colour to say "pressed". `highlighted`
  fills the key with the accent; `flat` has no face until it is pressed.
- A TextField, a CheckBox and a RadioButton are wells: an inset pair, with a
  tonal line round it. The tick and the radio's dot rise out of the well when
  it is on. The wells are 26 dp: smaller, and the carving stops reading.
- The Switch is a light cap riding in a groove that fills with the accent.
- A Slider and a ProgressBar are a carved track filled with the accent; the
  slider's handle is a bead of the surface with a pip of the accent.
- A Dial is a domed knob of the surface inside a ring that fills with the
  accent, a pip near its rim saying where it points.
- A ComboBox's box is a key, raised like a Button: it is pressed, not typed
  in. A SpinBox is a well with its - and + at the ends, and a Tumbler turns
  in a recess, with a band where the current row stops.
- A Frame and a GroupBox are slabs raised half as high as a key, told from
  the page by their shadows rather than a rim. A SegmentedButton is a carved
  tray with the chosen segment a key raised inside it.
- Popups, menus and dialogs float: the surface colour, a line round it, and
  one dark shadow cast away from the lamp, with no light.
- Keyboard focus is a ring of the accent 2 dp clear of the control: an
  outline, never a shadow, so it shows on any surface. Hover is a faint tint.

Laying out for it:

- A raised key's shadows reach well past its box. Give keys 16 to 24 dp
  between them rather than a flat style's 8, and keep them that far from the
  edge of anything that clips (a Flickable, `clip: true`).
- The page has to be the surface colour, which an ApplicationWindow's is. The
  shadows are see-through, so a key on a card of another colour tints the card
  instead of looking raised from it.
- The shadows are `RectangularShadow`s, the carved ones `inset`: a few quads a
  control and no layer, so an idle screen of them costs what any other does.

**The accent** is `Theme.accentLight` / `accentDark`, a blue at the surface's
own hue; `Material.accent` on the ApplicationWindow gives an app's own. What
is written in the accent reads `Theme.accentInk`, a shade that stands 4.5 to 1
as text. **Dark mode** follows the system like `fluent`. `Theme.desktopScale`
is 0.8 as in the other touch-sized styles. `samples/neu` is its gallery, with
a slider that walks the lamp round the window.

#### The fluent style

`STYLE fluent` draws the controls the way WinUI 3 does. The colours are WinUI's
theme resources, with Mica and acrylic replaced by the solid colours Windows uses
when those effects are off. Corners are 4 dp on controls and 8 dp on flyouts
and dialogs. A standard Button has a 1 dp rim and a darker bottom edge,
`highlighted` makes it the accent button, and `flat` makes it the subtle button.
The other controls follow WinUI too:

- The Switch is a 40 x 20 ToggleSwitch.
- The CheckBox is a 20 dp box, and the RadioButton an accent disc with a dot.
- The Slider has a thumb with an accent dot.
- A TextField gets an accent line along its bottom while it has focus.
- A selected list row shows the accent pill.
- Hover and press change the fill rather than drawing a ripple, and keyboard
  focus draws WinUI's two-tone ring outside the control.

The style follows the system in three ways, and a screen or app can override
each one:

- **Dark mode.** `Theme.followSystemDark` is true in this style, so the root
  ApplicationWindow writes `Screen.darkMode` into `Theme.dark` at start and on
  every change. A screen that wants its own mode sets
  `Theme.followSystemDark = false`. Every style declares `followSystemDark`
  (false in the others). An app whose root is not an ApplicationWindow has no
  one to keep `Theme.dark` in step, so it sets `Theme.dark` itself, as the
  samples do.
- **Accent.** On Windows the accent is the one chosen in Settings, and the
  shades are the ones Windows computed from it (the registry's `AccentPalette`),
  with the fill in Dark1 when light and Light2 when dark. Where there is no system
  accent (Android, the preview), it is Windows' default blue `#0078D4`.
  `Material.accent` or `Material.primary` on the ApplicationWindow, or
  `Theme.accentLight` / `Theme.accentDark`, supply an app's own colour. The
  shades of such a colour are worked out in HSL (`rdil_ui::screen::accent_shade()`).
  `Theme.accentLight1`..`accentLight3` and `accentDark1`..`accentDark3` read
  them.
- **Density.** `Theme.compact` is true in a Windows build and gives WinUI's own
  mouse-sized metrics: 32 dp buttons, text boxes and check box rows, and
  40 dp list rows. On Android and in the preview it is false, and the same look
  grows to touch targets of 40-44 dp.

**Size on a Windows display.** Every style declares `Theme.desktopScale`, the
size of a dp as a share of 1/96 inch. The Windows scale factor (125%, 150%...)
multiplies it, and the Accessibility text-size setting enlarges text on top. The
other styles use 0.8, because their metrics are a phone's touch sizes. Fluent
uses 0.95, a touch tighter than WinUI's own 1.0. The Windows host reads the
value every frame, so a screen can write `Theme.desktopScale = 1.0` while the
app runs, and the window lays out again as it does when moved to a monitor
with another DPI. The value is clamped to 0.25..4. It has no effect on Android
or in the preview.

On Windows the text is Segoe UI Variable, with Segoe UI Semibold for weight 600.
Windows 10, which has no Segoe UI Variable, uses the classic Segoe UI files.
Other platforms keep their own face.

WinUI's token names are available as Theme properties for a screen that wants
to match:

- fills: `controlFill` and its `Secondary`/`Tertiary`/`Disabled`, `subtleFillSecondary`
- the accent: `accentFill`, `accentText`, `textOnAccent`
- text: `textPrimary`..`textDisabled`
- surfaces: `cardFill`, `flyoutFill`, `layerFill`, `windowFill`
- strokes: `controlStroke`, `controlStrongStroke`, `dividerStroke`
- radii: `controlRadius`, `overlayRadius`

These names exist only in this style.

#### Theme

Each style declares one `global Theme` with the **same properties**, so a screen
that reads Theme compiles under every style. A screen reads it without importing
anything (a name read as `Theme.x` is looked for among the controls too), and so
it cannot declare a global called `Theme` of its own while it uses the controls.

- **Set:** `dark`, and the accent for each mode: `accentLight`, `accentDark`,
  `onAccentLight`, `onAccentDark`. From Rust with `crate::theme::Theme::set_dark(cx, true)`,
  or from a handler with `Theme.dark = true`. Every style declares the four
  accent properties, but `fluent`, `materialyou` and `material2` work them out
  from `Material.accent` / `Material.primary`, so there they can be read and not
  assigned. `Material.accent` and `Material.primary` on the ApplicationWindow
  split in every style: the accent is what the controls are drawn in
  (`highlight`, `link`, checked indicators, switches, sliders, indicators,
  highlighted buttons, the focus line, the tab underline, the time picker's
  hand), with `onAccent` for the ink on it; the primary is the tool bar's
  (`material2`) and the rest of `primary`'s roles. The accent falls back to
  the primary, so an app that writes only `Material.primary` sees it
  everywhere.
- **Palette roles**, worked out from those: Material 3's names (`primary`,
  `onPrimary`, `primaryContainer`, `secondaryContainer`, `surface`,
  `onSurface`, `surfaceVariant`, `surfaceContainer`..., `outline`, `error`,
  `scrim` and the rest) and the window ones (`accent`, `window`, `windowText`, `base`,
  `text`, `button`, `buttonText`, `highlight`, `highlightedText`,
  `placeholderText`, `toolTipBase`, `toolTipText`, `link`, `mid`,
  `midlight`), plus `disabledText` and `disabledContainer`, and the state-layer
  opacities `hoveredOpacity`, `focusedOpacity` and `pressedOpacity`.
- **Sizes**, in dp: `spacing`, `padding`, `radius`, `smallRadius`,
  `controlHeight`, `touchTarget`.
- **Type**, in dp: `fontSize`, `smallFontSize`, `largeFontSize`,
  `labelFontSize`, `titleFontSize`, `headlineFontSize`.
- **Per control:** what each control's look defaults to, such as
  `buttonColor`, `highlightedButtonColor`, `buttonRadius` and
  `buttonHorizontalPadding`.
- **The read-only Material palette**, which `Material.foreground`,
  `Material.hintTextColor` and their kin compile to: `foreground`,
  `background`, `primaryTextColor`, `secondaryTextColor`, `hintTextColor`,
  `dividerColor`, `iconColor`, `dialogColor`, `rippleColor` and the rest. In
  every style they are laid on its roles
  (`foreground` is `onSurface`, `hintTextColor` is `placeholderText`, ...), so a
  screen written for material2 builds under any style.

A ScrollBar or a ScrollIndicator written on a screen that has the Theme takes
`scrollBarColor`, `scrollBarPressedColor` and `scrollBarTrackColor` from it
unless the screen says otherwise, so what scrolls matches the controls without
a word being written; a ScrollView's own bars are the same ones.

Switching `dark` recolours every control, and everything else that reads the
Theme, in the same frame:

```dil
Rectangle { color: Theme.window
    Button { text: Theme.dark ? "Light" : "Dark"; onClicked: { Theme.dark = !Theme.dark } } }
```

#### States

Every control reports its state the same way, and its artwork draws from these:

| | |
|---|---|
| `pressed` | a finger or the mouse is down on it; read only |
| `down` | drawn pressed; follows `pressed` unless given a value |
| `hovered` | a mouse is over it; read only, and always false on a touch screen |
| `visualFocus` | it has keyboard focus; read only |
| `checked` | on, for a checkable control |
| `enabled` | every element's: a disabled control hears nothing and draws greyed |

#### Customizing

A control is restyled in two ways, which cost nothing where they are not used.

**Properties.** Every colour and size a control draws with is a property that
defaults to a Theme property. Giving one a value replaces that default for this
control alone (see [Properties](#properties)).

**Slots.** A control's `background:` and `contentItem:` take an element, which
is drawn instead of the style's: the background fills the control, and the
content fills it less its padding. The element belongs to the screen that wrote
it -- it reads the screen's state, and the control's through the control's id:

```dil fragment
Button {
    id: save
    text: "Save"
    background: Rectangle { color: save.down ? "#333333" : "#555555"; radius: 4 }
    contentItem: Text { text: save.text; color: "#ffffff"; verticalAlignment: "center" }
}
```

`background:` given a colour, as in `background: "#b3261e"`, is Button's colour
property; given an element it is the slot. What reads like a struct literal --
`Rectangle { color: "#333", radius: 4 }` -- is an element when the name is a slot.

A component of the app's own declares its slots the same way the controls do,
naming a container it holds; that container's children are the default, and an
element given to the slot takes their place:

```dil
Badge : Rectangle {
    property string label: ""
    radius: 8
    Text { text: label }
}

Card : Item {
    slot header: top
    StackLayout { id: top; width: parent.width; height: 40
        Text { text: "default header" } }
}

Screen : Item {
    Card { header: Badge { label: "3" } }
}
```

A slot is held by a container inside the component that is not in a repeated
block; a StackLayout is the usual holder, since it sizes its child to itself. An
instance gives each slot at most one element. The default children stay members
of the component, unused, when replaced.

#### The rest of the basic controls

Each takes the usual properties and reports the states above. What every one of them
draws comes from the Theme and can be set per control, and each has the slots
its artwork lives in.

| | |
|---|---|
| `ToolButton` | a Button for a tool bar: flat, tight, square-ish corners; `Material.foreground` sets what its icon and text are drawn in (white on a primary-coloured bar) |
| `AbstractButton` | a button with no look of its own: what a press, a hold, a key and a tap do, `checkable`, the states, and empty `contentItem:` and `background:` slots |
| `ToastManager` | toasts shown inside its own box rather than over the screen: `show(text, Toast.Short)`, `clear()`, `busy`, `count`; queued one at a time as the builtin's are (a repeat of the one showing keeps it up, a repeat of the last waiting is dropped, at most five wait) -- see [Toasts](#toasts) |
| `RoundButton` | a Button as a circle: `size` and `radius`; paddings, `down`, `released`, `doubleClicked` and `canceled` as a Button has them |
| `DelayButton` | held before it counts: `delay` (ms), `progress`, `checked`, `activated`. a full hold says `activated`, the release that ends it checks it, the next click unchecks it and the progress springs back; a checked one held down starts nothing |
| `CheckBox` | `text`, `checked`, `autoExclusive`, `group`; `clicked`, `toggled`, `click()`, `toggle()`. The checked one of an exclusive set (an exclusive ButtonGroup, or `autoExclusive`) stays checked when tapped -- so does a checkable Button, Switch or CheckDelegate |
| `RadioButton` | a CheckBox that is exclusive by default and does not turn off by being tapped again |
| `Switch` | `text`, `checked`, and `position`, which runs from 0 to 1 as the thumb slides; `visualPosition` is where that is drawn, which right to left runs the other way (on is the left-hand end) |
| `ButtonGroup` | `exclusive`, `checkedButton` (a handle), `checkState` (0 none, 1 some, 2 all), `clicked(button)`, `checkAll()`, `uncheckAll()` |
| `Slider` | `from`, `to`, `value`, `stepSize`, `snapAlways` (or `snapMode: Slider.SnapAlways`), `orientation` (`Dil.Vertical`; or rdil's `vertical: true`); reports `position` and `ticks` (a discrete slider's step marks, by a fixed rule, which the material2 style draws); `moved`; `increase()` and `decrease()` |
| `RangeSlider` | `first.value`, `second.value` and their `position`s; neither handle passes the other |
| `Dial` | `from`, `to`, `value`, `stepSize`: a value turned rather than slid; `increase()` and `decrease()` |
| `SpinBox` | `from`, `to`, `value`, `stepSize`, `editable`; `valueModified`; `increase()` and `decrease()`; `from` may be more than `to`, and up then counts down toward `to`; its buttons repeat while held. The style decides its look (`Theme.spinBoxOutlined`): rdil's styles draw a row of buttons on a filled box, material2 --the number in a text field's outline with a - and + square at each end. `stacked: true` puts the + above the number and the - below it, the box as narrow as the number (a compact box for a tight row) |
| `ProgressBar` | `from`, `to`, `value`, `indeterminate` |

Slider, RangeSlider, Dial, SpinBox and ProgressBar keep `value` inside the
range: a value written past an end -- by the screen, or
by `from` or `to` moving under it -- is brought back to that end (RangeSlider's
first and second also never pass each other). A binding of the screen's on
`value` stays, overruled only until what it reads changes.

A label is cut with an ellipsis once its control is given less room than it
wants -- a Button, ToolButton, RoundButton, DelayButton, CheckBox, RadioButton,
Switch, CheckDelegate, ItemDelegate or TabButton narrower than its text -- as
IconLabel elides it; the size a control asks for is still its whole label.
| `BusyIndicator` | `running`: a turning ring, which asks for frames only while it runs |
| `Label` | a Text on the theme's colour and size |
| `Pane` | a surface with padding (`padding`, `horizontalPadding`, `verticalPadding` and the four sides); what is written inside goes in a column |
| `Frame` | a Pane with a rim |
| `GroupBox` | a Frame with a `title` over it; its `label:` slot takes an element in place of the title, shown whatever `title` says (a checkable group: `label: CheckBox { text: "Sync" }`) |

```dil
Settings : Column {
    property bool wrap:   true
    property bool radio:  false
    property real volume: 40
    property int  copies: 1

    CheckBox { text: "Wrap lines"; checked: true; onToggled: { wrap = checked } }
    RadioButton { text: "Small"; checked: true }
    RadioButton { text: "Large" }
    Switch { text: "Wi-Fi"; onToggled: { radio = checked } }
    Slider { from: 0; to: 100; value: 40; stepSize: 5; onMoved: { volume = value } }
    SpinBox { from: 1; to: 9; editable: true; onValueModified: { copies = value } }
    GroupBox { title: "Network"; Switch { text: "Bluetooth" } }
}
```

**One of a set.** Checkable controls that are siblings and say `autoExclusive`
answer for each other -- a RadioButton does by default. Controls written apart
join a `ButtonGroup`, in either spelling:

```dil
Sizes : Column {
    property int picks: 0

    ButtonGroup { id: sizes; onClicked: { picks += 1 } }
    CheckBox { text: "S"; ButtonGroup.group: sizes }
    CheckBox { text: "M"; group: sizes }          // the same property
    Text { text: "{sizes.checkState}, {picks} picks" }
}
```

`ButtonGroup.group: sizes` is the control's own `group` property written with
the type that fills it, which is how it is attached; `sizes` is the group
written in the tree, read as a handle to it. Keeping one of them checked is
`crates/rdil-ui/src/checkgroup.rs`: two controls of different types are two Rust
classes with nothing in common, so each tells that registry what it is and how
to uncheck it. A screen with no checkable control links none of it.

**Material's ripple.** In the Material style a press opens a circle of the
content colour from where the finger landed and fades it out; hover and focus
are a flat veil of it. That is `StateLayer`, which every piece of the style's
artwork puts over itself. The Simple style's StateLayer is the veil alone. A
ripple is clipped to the control's box, so at its widest it can show in the
corners of a rounded control for the moment before it fades.

#### Calling a control

A handler calls a function a component declares through the instance's id, as
`toggle.toggle()`, `saveButton.click()`. The call is a statement --
a binding cannot make one -- and counts as a write.

#### Button

Button:

```dil
Buttons : Column {
    property bool valid: true
    property bool on:    false
    property int  count: 0
    property int  saves: 0

    function save() { saves += 1 }

    Button { text: "Save"; highlighted: true; enabled: valid; onClicked: { save() } }
    Button { id: t; text: t.checked ? "On" : "Off"; checkable: true; onToggled: { on = t.checked } }
    Button { text: "+"; autoRepeat: true; onClicked: { count += 1 } }
}
```

It takes `text`, `flat`, `highlighted`, `checkable`, `checked`, `autoRepeat`,
`autoRepeatDelay` and `autoRepeatInterval`; reports the states above; has
`clicked`, `toggled`, `pressAndHold`, `doubleClicked`, `released` and
`canceled`; and `click()` and `toggle()`. A tap clicks it, and so does Space
while it has keyboard focus; it is in the tab chain. A long press is a click
too, unless the screen listens for `pressAndHold` (`onPressAndHold`, or a
Connections), which then says it and no click. A checkable button changes
`checked` before it says `toggled` and then `clicked`. With `autoRepeat`, holding
it clicks after `autoRepeatDelay` ms and every `autoRepeatInterval` ms after
that, and letting go does not click once more.

Its label is an **IconLabel**: a picture, a text, or both. `icon.source` is a
picture like any Image's, drawn `icon.width` wide and tinted with `icon.color`,
which defaults to whatever the label is drawn in; a fully transparent
`icon.color` leaves the picture's own colours alone. `display` is written
`Display.IconOnly`, `Display.TextOnly`, `Display.TextBesideIcon` (the default) or
`Display.TextUnderIcon`.

`icon.glyph` (rdil's own) is a glyph of an icon font drawn in the picture's place:
`icon.glyph: ""; icon.family: "SegoeIcons"` on a Button, a MenuItem, an
ItemDelegate or any control with the icon group. Its box is `icon.width` by
`icon.height`, it takes `icon.color` (the label's colour while that is fully
transparent), and a picture given as well wins. A label without one pays nothing
for it: the glyph's Text is made only when there is a glyph.

Its look: `background`, `textColor`, `disabledBackground`,
`disabledTextColor`, `outline`, `outlineWidth`, `cornerRadius`,
`contentPadding` and `fontSize` -- rdil's own names -- and
`horizontalPadding`, `verticalPadding`, `leftPadding`, `rightPadding`,
`topPadding` and `bottomPadding`. `shownBackground` and `shownTextColor` read
back what is drawn. It is as wide and as tall as its label plus the padding, and
at least what the style asks for (40 dp tall in Material); give it a `width`, a
`height` or a `stretch` to say otherwise.

#### Text fields

```dil
Form : Column {
    property string name: ""
    property bool   open: false

    function unlock(code: string) { open = code == "1234" }

    TextField { placeholderText: "Name"; text: name; onTextEdited: { name = text } }
    TextField { id: pin; maximumLength: 4; onAccepted: { unlock(pin.text) } }
    TextArea { placeholderText: "Notes"; height: 120 }
}
```

A **TextField** is one line to type in, a **TextArea** any number. The editing is
rdil's TextInput and TextEdit -- the caret, the selection, the handles, the phone's
keyboard -- and what is around it is the style's `TextFieldBox`: Material's
filled box with a line under it that thickens and takes the accent colour while
it is focused, Simple's outlined one.

Both take `text`, `placeholderText`, `readOnly`, `cursorPosition`,
`selectByMouse` and `persistentSelection`, and a TextField also `maximumLength`,
`autoScroll` and `passwordCharacter`. They report `length`, `selectedText`,
`selectionStart`, `selectionEnd`, `preeditText`, `inputMethodComposing`,
`canUndo`, `canRedo`, `canPaste`, `contentWidth`, `hovered` and `visualFocus`;
a TextField also `displayText` and `acceptableInput`, a TextArea `contentHeight`
and `lineCount`. A TextField says `accepted`, `editingFinished` and `textEdited`,
a TextArea `editingFinished`. Both have their editor's methods, as the
editor: `clear()`, `selectAll()`, `select(start, end)`, `deselect()`, `cut()`,
`copy()`, `paste()`, `undo()`, `redo()`, `insert(position, text)`,
`remove(start, end)` and `positionAt(x)` (a TextArea's `positionAt(x, y)`, in
the control's coordinates); a TextArea also `append(text)`, a new paragraph at
the end. A press
anywhere in the box puts the caret in the text. Their colours are
`textColor` and `placeholderColor`, their size `fontSize` and `padding`, and
their slots `background` and `contentItem`. What is written inside a TextField
is its own child, drawn over the box and placed against the field with
anchors -- a clear button at its right end -- and takes presses before the field
does.

A TextArea is as tall as its wrapped text plus its paddings, so a read-only one
in a ScrollView is a document that scrolls (`readOnly: true; background: Item {}`
is a licence text); a read-only editor never raises the keyboard, but still
selects and copies.

`echoMode`, `wrapMode` and the alignments are enums, and here they are strings
holding the name written after the dot -- `echoMode: "Password"`,
`wrapMode: "WrapAnywhere"`, `horizontalAlignment: "center"` -- which is how an
enum passes through a component (see **Enums through a component**). A value
that has to be a mask, such as `inputMethodHints`, is still written on a
TextInput of its own, put in the `contentItem` slot.

#### ComboBox and Tumbler

```dil
Pickers : Column {
    property string       size:  "Small"
    property list<string> hours: ["07", "08", "09", "10", "11", "12"]

    ComboBox { model: ["Small", "Medium", "Large"]; onActivated: { size = currentText } }
    Tumbler { model: hours; currentIndex: 3 }
}
```

A **ComboBox** is one of a list, picked from a list that opens over the screen.
It takes `model` (a list of strings), `currentIndex`, `rowHeight` and
`maxPopupHeight`; a list with more rows than it shows has the style's scroll bar, up for as long as it is open (none on one that shows every row); Space opens and closes it from the keyboard; reports `count`, `currentText`, `displayText`, `opened`,
`pressed`, `hovered` and `visualFocus`; says `activated(index)`; and has
`open()`, `close()` and `pick(index)`. A new `model` keeps `currentIndex` while
it still names a row, and puts it at the first row when it falls off the end
(-1 when the model is empty), so a `currentIndex:` binding worked out with the
model is never overridden. `editable: true` makes the box a text field
: `editText` is what it holds -- the current row's text until something is
typed -- and Return makes current a row whose text is the one typed, ignoring
case, then says `accepted`; the chevron still opens the list. `activated` is said after the recompute
that follows the pick, in the same frame, so its handler reads the row just
picked in `currentText` and `currentValue`, even when the
screen binds `currentIndex`. Tapping it opens the list under the box,
or over it when there is no room below; tapping a row picks it; tapping anywhere
else, or the back key, closes it without picking. Tapping the box itself while
the list is up closes it, as Android's Spinner does: the press that dismisses a
popup is spent on the dismissal and never reaches the control it was opened
from. The style decides how the list looks (`Theme.comboPopup*`): rdil's styles
put a tinted card of inset rounded rows under the box, the current one tinted;
material2 a raised card of full-width rows under the box, the current one's text in the accent.

`delegate:` gives each row an element of the screen's own, with `index`
the row, and its `clicked` picks the row:

```dil
ThemePicker : HorizontalLayout {
    property list<string> names:    ["Ocean", "Forest"]
    property list<color>  swatches: ["#1e88e5", "#2e7d32"]

    ComboBox {
        id: theme
        model: names
        delegate: ItemDelegate {
            highlighted: theme.highlightedIndex == index
            contentItem: HorizontalLayout {
                stretch: 1                   // fill the row's holder
                Rectangle { width: 16; height: 16; radius: 8; color: swatches[index] }
                Label { Layout.fillWidth: true; text: names[index] }
            }
        }
    }
}
```

That is a **repeated slot**, which a component of the app's own can declare
too: `slot delegate: rowHolder clicked pick`, where `rowHolder` is a holder
inside a `for` block that runs `0..<count property>` and `pick` is the function
a row's `clicked` calls with its index. rdilc compiles what an instance gives
once per row, in a block of its own beside the instance, so the instance must
sit in a layout of its own (not be a block's or a Component's only element).

A **Tumbler** is a column of rows that scrolls, with the one in the middle
picked: `model`, `currentIndex`, `visibleItemCount`, `rowHeight` and `wrap`,
reporting `currentText` and `count`. It settles on a row when the flick stops.
It wraps round (a PathView) whenever it has at least
`visibleItemCount` values unless `wrap: false` says otherwise, Up and Down step
it, and left to itself it is 60 wide.

#### TimePicker

```dil fragment
TimePicker { id: picker; hour: 7; minute: 30; onEdited: { alarm.set(picker.hour, picker.minute) } }
Button { text: "Type it"; onClicked: { picker.inputMode = "keyboard" } }
```

A **TimePicker** is Material's time picker: a clock face the hour is pointed
at and then the minute, the two numbers above it being the buttons that switch
between the two (`mode`, `"hour"` or `"minute"`), AM and PM beside them in
12-hour mode, and a keyboard mode with two spin boxes (`inputMode`, `"dial"`
or `"keyboard"`; the control draws no toggle, the screen puts its own button).
`hour` is 0 to 23 whichever the mode; `is24Hour` follows the system's setting
unless written, and in 24-hour mode the dial has an inner ring, 00 and 13 to
23. A tap picks where it lands, a drag follows the finger (a press alone picks
nothing; once it is a drag the dial keeps it from a page that scrolls), and
letting go in hour mode moves on to the minute, as
Material does. `edited` says a person changed the time; writing `hour` or
`minute` does not. Its colours and sizes are the style's `Theme.timePicker*`
(`timePickerDialSize`, 256 by default).

#### TimeSpinner

```dil fragment
TimeSpinner { id: t; hour: 14; minute: 2; second: 5; onEdited: { save(t.hour, t.minute, t.second) } }
```

A **TimeSpinner** is a time of day in spin boxes -- hour, minute and second
(`showSeconds: false` leaves the seconds out) -- the plain, keyboard-first
sibling of TimePicker's dial, for desktops and dense forms. Each box is a
SpinBox of the style, editable and a Tab stop, and goes round on its own: 59
up is 00 and 00 down is 59, without moving the box before it; in 12-hour mode
the hour goes 12, 1 ... 11, and an AM/PM button beside the boxes switches the
half of the day (its words are `dTr("AM")` / `dTr("PM")`). Minutes and
seconds are written with two digits, the hour with two in 24-hour mode.
`hour` is 0 to 23 whatever is shown; `is24Hour` follows the system's setting
unless written, as TimePicker's does; `boxWidth` is each box's width (144, or 64 when `stacked`);
`stacked: true` gives the boxes SpinBox's compact look (+ above, - below).
`edited` says a person changed the time; writing `hour`, `minute` or `second`
does not (out of range, they are read clamped).

#### DatePicker, DateRangePicker

```dil fragment
DatePicker { id: due; selectedDate: task.due; maximumDate: Date.today(); onEdited: { task.due = due.selectedDate } }
DateRangePicker { id: stay; minimumDate: Date.today(); onEdited: { if stay.valid { quote(stay.startDate, stay.endDate) } } }
```

A **DatePicker** is a calendar to pick a day in, built on MonthGrid and
DayOfWeekRow: the month's name with arrows to page through the months (a click
on the name opens a page of years), the weekdays, and six weeks of days, today
ringed, the neighbouring months' days faded. `selectedDate` is a `date`,
midnight of the day picked; `showTime: true` adds a TimeSpinner under the grid
and keeps its time in the date (`showSeconds`, `is24Hour`). `minimumDate` and
`maximumDate` (whole days; an invalid date is no limit) grey out the days
outside them, which cannot be picked, typed or reached by the keys, and the
arrows stop at their months. `adjacentDaysSelectable: false` keeps the
neighbouring months' days from being picked (picked, they turn to their month).
A pencil button (`showModeToggle`) switches `inputMode` between `"calendar"`
and `"keyboard"`, where the date is typed in `inputFormat` (`yyyy-MM-dd`, with
the time when `showTime`, 24-hour or with AM/PM as `is24Hour` says; number
fields and AP); `inputError` says why a text is not taken. A typed text is
taken when its field is left or Return is pressed, not on each key: no error
shows while typing, but `valid` is false while it would not be taken. The
calendar is a Tab stop: the arrows move a day or a week, Page Up and Page Down
a month (Shift: a year), Home and End the month's ends; on the page of years
the arrows walk the years, Page Up and Page Down a page, Return or Space takes
one and Escape goes back. The month arrows take the keys' day along. Given
less width than seven `cellSize`s (a phone), the days shrink to fit and the
time's boxes go compact. A **DateRangePicker** (`range: true`) picks
`startDate` then `endDate`, the days between banded; a day before the start
starts again from it, and typed ends never cross. `valid` says the
answer is whole; `edited` says a person changed it. `shownMonth`/`shownYear`
are the month on screen, `showDate(d)` turns to one. Sizes are `cellSize` and
`fontSize`, colours the style's `Theme.datePicker*`.

#### DatePickerDialog, DateRangePickerDialog

```dil fragment
DatePickerDialog { id: pick; selectedDate: book.finishedOn; maximumDate: Date.today(); onAccepted: { save(pick.selectedDate) } }
Button { text: "Finished on"; onClicked: { pick.open() } }
```

A **DatePickerDialog** is a DatePicker in a Dialog: `title` small over the
picked date written large (`showHeadline`), the picker, a Today button (Now
with `showTime`; `showToday`, `todayText`) and OK and Cancel (`okText`,
`cancelText`). The dates follow the picking while it is open and go back to
what they were when it is rejected (Cancel, Escape, a press outside, Back); OK
is greyed while the answer is not whole. Enter is OK, as in any Dialog, with
what was typed in the time boxes taken first; OK takes a typed date still in
its field too. Every DatePicker property is passed through; each opening
starts in the app's `inputMode`, its typed fields written from the dates, and
on a narrow screen the picker is given the dialog's width. A **DateRangePickerDialog** is the range version. Each is a 0
by 0 element: written where it belongs, it takes no room.

#### List delegates

```dil
Settings : Column {
    property bool flight:   false
    property int  archived: 0
    property int  opened:   0

    ItemDelegate { text: "Wi-Fi"; onClicked: { opened += 1 } }
    CheckDelegate { text: "Aeroplane mode"; onToggled: { flight = checked } }
    SwipeDelegate { text: "Archive me"; onOpened: { archived += 1 } }
}
```

A delegate is a row of a list: as wide as it is given, one touch target tall,
with the style's `DelegateBackground` under it and an IconLabel at its left, so
`text`, `icon.source` and `icon.color` are a Button's, and each reports
`pressed`, `down`, `hovered` and `visualFocus`. **ItemDelegate** clicks and says
`pressAndHold`; `checkable: true` makes a tap turn `checked` over and say
`toggled` (AbstractButton), a checked row drawn as a highlighted one. Its label is cut short, with an ellipsis, to the row's width;
`elideText: false` -- rdil's own name -- leaves it whole, for a delegate that is as
wide as its label, as one in a horizontal ListView is, where the width it had is
no limit on the width it should have.
**CheckDelegate** is an ItemDelegate that checks: `checked`, `autoExclusive`,
`group`, `clicked`, `toggled`. **SwipeDelegate** slides aside to show what is
behind it -- `swipe.position` from -1 to 1, `swipe.left` and `swipe.right` to put
something there, `opened` and `closed` -- and follows the finger one for one,
with only the settle animated. It settles open past `swipeThreshold` (half the
way, as Android's), or at any distance when the finger lifted faster than
`escapeVelocity` (120 dp a second, Android's), and shuts otherwise. Inside a
list that scrolls, the gesture goes to whichever of the two the finger has gone
furthest along at the touch slop, and a row that wins holds the point so the
list cannot take the swipe back halfway through -- `ItemTouchHelper`'s rule; see
[Flickable](#flickable). A tap on a row that is open closes it rather than
clicking it, and opening one closes whichever was open, which is
`crates/rdil-ui/src/swipe.rs`: the same kind of registry the check groups use, for
the same reason.

#### The overlay

Something that has to be drawn over the rest of the screen -- a combo box's list
now, a Popup or a Menu later -- says so on the element:

```dil fragment
ScrollView {
    id: list
    overlay: true
    ...
}
```

`overlay: true` takes the element out of its parent: the parent neither places
nor paints it, and it is not clipped by whatever it sits in. Who does place it is
whoever opens it, through `rdil_ui::popup::Popup` in `crates/rdil-ui/src/popup.rs`:

```dil fragment
function open() native {
    let (me, list) = (self.dil_root_item(), self.list_item());
    let p = rdil_ui::popup::popup_of(self.cx(), me);
    p.content = Some(list);
    p.anchor = Some(me);
    let id = rdil_ui::popup::popup_for(self.cx(), me);
    rdil_ui::popup::open(self.cx(), id);
}
```

A Popup measures its content, puts it under the anchor in the screen's own
coordinates -- over it when there is no room below -- clamps it to the screen,
and then arranges, ticks and draws it after everything else. (A desktop host
may instead show it in a window of its own, placed the same way but clamped to
the monitor rather than the window: see `rdil_ui::popup::PopupHost` in `crates/rdil-ui/src/popup.rs` and
"More than one window" under [Building for Windows](#building-for-windows).) A press outside it
closes it, and so does Back on the phone or Escape on a keyboard: those go
through rdil's own key routing (`crates/rdil-ui/src/focus.rs` asks the overlay
before the tree sees the key) and are taken, both halves of the press, so the
app does not leave as well. The flag is written literally, so what is in the
overlay is known when the screen is compiled.

A **component's root** may carry the flag too, and then every instance of it is
in the overlay: that is what a Popup is. It is written where it belongs in the
screen and drawn wherever it is opened, so the layout it sits in is as if it
were not there -- and it remembers where it was written, which is where it opens
against. In Rust that is `dil_overlay_parent_`, filled in by rdilc; in rdil it is
why a Menu written inside a button opens under that button.

#### Popup, Dialog, Drawer, Menu and ToolTip

```dil
Button {
    text: "Save"
    onClicked: { sheet.open() }

    Popup {
        id: sheet
        modal: true
        Label { text: "Saved." }
        Button { text: "Close"; onClicked: { sheet.close() } }
    }
}
```

Each of these is written inside the thing it belongs to and drawn over the
screen. All of them take `open()` and `close()`, report `opened`, and close on
a press outside and on Back or Escape; `closePolicy` is as usual
(`Popup.CloseOnEscape | Popup.CloseOnPressOutside` by default, `Popup.NoAutoClose`
for neither), and `closeOnPressOutside` and `closeOnEscape` are the older
spelling of the same two bits, both on. A press inside one that
lands on nothing at all is not a press outside, so a dialog's own padding does
not dismiss it -- and it is the popup's, modal or not: nothing under the popup
hears it, a mouse over the popup is not over the page, and a popup opened
before the one pressed stays up. What the `opened()` and `closed()` signals is
`onOpenedChanged` here (see **Watching a property**).

| | |
|---|---|
| `Popup` | in the middle of the screen, as wide as it is given (`width`) or as the screen allows, and as tall as what is in it. `modal` keeps every press from what is under it, `dim` paints the scrim over it (`scrimOpacity`), and are off: not modal unless it says so |
| `Dialog` | a Popup with a `title` over what it holds and the buttons under it: `standardButtons` (`Dialog.Ok \| Dialog.Cancel`, laid out as Android does, each with its English text or the app's `okText`, `cancelText`, `saveText`... and `disabledButtons` to grey some out), or rdil's older two, named by `acceptText` and `rejectText`, either written `""` left out. `accept()` and `reject()` close it and say `accepted` or `rejected`, and a press outside, Escape or Back rejects it; Discard, Apply, Reset and Help say `discarded`, `applied`, `reset` and `helpRequested`. `onAboutToShow` and `onAboutToHide` run before it goes up and before it goes away, by `open()` and `close()` or by a press outside or Back (a Popup has them too). Given a `height` of its own, it does not stretch its content between the title and the buttons; the content asks for the room with `implicitHeaderHeight` and `implicitFooterHeight`: `contentItem: ScrollView { height: dlg.height - dlg.implicitHeaderHeight - dlg.implicitFooterHeight - dlg.topPadding - dlg.padding }`. A `contentItem:` or `footer:` goes inside the dialog's own padded holder, so it takes no padding of its own; a footer layout that should fill the row says `stretch: 1`. **Keyboard:** on Windows and Linux the accepting button (`acceptText`'s, or the first of Ok, Save, Open, Yes...) has the keyboard as it opens, unless something in it asked for focus; Enter presses the focused button, or the accepting one from a field; Left/Right and Up/Down walk the buttons, round and round, from a button or the dialog itself; a button text's `&` mnemonic (`"&Delete"`, `&&` a plain `&`) is pressed by Alt+D, or by D alone when no field takes the letter, and underlined while Alt is held (`IconLabel.showMnemonic`). A phone gives no button focus on open; the Mac and iOS have no mnemonics. |
| `MessageDialog` | A message box: `title`, `text`, `informativeText`, `detailedText` and `buttons` (`MessageDialog.Ok \| MessageDialog.Cancel`, as flags, laid out as a Dialog's standard buttons; none is OK alone). A button says `buttonClicked(button, role)` -- its flag and ButtonRole (`MessageDialog.AcceptRole` ... `ApplyRole`) -- then `accepted` or `rejected` by that role, and closes it; a press outside or Back says `rejected`. A 0 by 0 element that opens a Dialog |
| `FileDialog` | A file dialog on the platform's own: the system document picker on Android, the common Open/Save dialog on Windows ([picking files](#picking-files-filedialog-and-the-camera)). `fileMode` (`FileDialog.OpenFile`, `OpenFiles`, `SaveFile`), `title`, `nameFilters` (`"Zip files (*.zip)"`), `defaultSuffix` (the rule: a bare name gets the chosen filter's extension), `selectedFile`, `selectedFiles`, `errorString` (why a `rejected` was not a cancel), `accepted`/`rejected`, `open()`. Opening, `selectedFile` is a local path -- on Android a copy in the cache; `OpenFiles` puts every file in `selectedFiles`. Saving: set `sourceFile`, which is copied to the place chosen (the one way on Android); without it the desktop hands back the place for the app to write. `currentFolder` is accepted and ignored. A 0 by 0 element |
| `ColorDialog` | A colour picker in the Material way: a saturation and lightness square, a hue strip, an alpha strip with `options: ColorDialog.ShowAlphaChannel`, the colour typed as Hex, RGB, HSV or HSL, and a swatch with Cancel and OK. `selectedColor` follows the picking and is what it opens on; rejected (Cancel, Escape, a press outside) it goes back to what it was at open; `accepted` and `rejected`. The hex field also reads `ff0000`, `#f00` / `#8f00` and the SVG colour names. A 0 by 0 element that opens a Dialog, so it takes no room where it is written; the eye-dropper is not made, as Android has none |
| `ColorPicker` | The ColorDialog's body as an element of its own, for a colour picked in place: the square, the hue strip, an alpha strip with `showAlpha`, and the typed Hex/RGB/HSV/HSL row (`showInputs: false` leaves it out). `selectedColor` in and out; a person's pick says `edited`. The square is `squareHeight` (200) tall, 12 dp in from the sides and top so its handle stays inside. Arrows step 10 %, Shift+arrow 1 % (a degree of hue), Page Up/Down 10 %, Home/End to the ends. The ColorDialog is built on it |
| `ColorPickerPalette` | A colour picked from swatches -- by default a button (the colour, a chevron) opening a menu of them (a pick closes it; `placeholderText` while nothing is picked); `inlineMode: true` lays them out in place: `colors`, or `preset` -- "simple" (12), "good" (20, the default), "lightgood", "pastelgood". `columns` (0: as many as the width takes), `shape` ("circle" or "square"), `swatchSize` (32), `spacing` (8); inline it keeps 4 dp round the swatches for their ring (8 dp wider and taller than they are). The picked one is ticked (a ring and a check; the keyboard's ring is the accent), a swatch under the mouse is veiled; a tap or the arrow keys pick and say `edited`. `allowCustom` adds a "+" that opens a ColorDialog and keeps what it accepts (`customColor`, held while `hasCustomColor`). `leadingColors` / `trailingColors` add the app's colours before / after the preset. Transparent is a colour like any other; `hasSelection: false` ticks none |
| `Drawer` | a panel in from an `edge` ("left", "right", "top" or "bottom"), `drawerWidth` wide -- `drawerHeight` tall for a top or bottom one. It is always there: a strip `dragMargin` wide takes a drag -- along the screen's edge while it is shut, along the panel's inner edge once it is in -- and letting go finishes the way the finger was going, by position or by speed. `position` runs 0 to 1 and everything it draws comes from that, so a screen can follow it; `interactive: false` leaves open() and close(). `aboutToShow` is said as it sets off in (open() or a drag), `aboutToHide` as it sets off back out |
| `Menu` | a list of `MenuItem`s and `MenuSeparator`s; picking an item closes that menu, whatever its `closePolicy`. `open()` puts it under whatever it is written inside, over it when there is no room below; `popup(x, y)` puts it at a point in the coordinates of the element it is written in, (`menu.popup(mouse.x, mouse.y)` from a MouseArea it sits in), and `popup(item, x, y)` at a point in `item`'s, which is what a press and hold wants. `aboutToShow` and `aboutToHide` come before it goes up and away, a pick, a press outside or Back included. `menuWidth` is its width. A `Menu { title: ... }` written inside it is a submenu, a row with an arrow; `cascade` (default `Theme.menuCascade`: on a desktop yes, on a phone no) says how it opens. Cascading, it opens beside its row, flipped to the other side at the screen's edge and `overlap` dp over the menu (`Theme.menuOverlap`), the menu staying up under it: resting the pointer on a row for `Theme.menuShowDelay` ms (Windows' MenuShowDelay, else 400) opens that row's submenu or closes another's, a pick closes them all, Escape and Left only the submenu, the menu then having the keyboard again. Not cascading, it opens in the menu's place, centred over it, and Left brings the menu back. rdil's `openBeside()` opens a Menu written inside a row of another menu that way, whatever that menu's `cascade`: a row's own context menu |
| `MenuItem` | one row: `text`, `icon.source`, `checkable`, `checked`, `highlighted`; `triggered` and `toggled`; `autoExclusive` and `group` (`ButtonGroup.group: sort`) make checkable items radio choices, the checked one staying checked when picked again. Picking one closes the menu it is in, --before `triggered`, so a dialog its handler opens stays up. Its `indicator:` slot takes an element to draw in place of the check mark. Its paddings (`padding`, `leftPadding` ...) are its own, so what is written inside reads them |
| `MenuSeparator` | a line between groups of rows |
| `MenuBar`, `MenuBarItem` | a row of names, each opening the Menu written inside it. The long form, `MenuBar { Menu { title: "&File" ... } }`, is the same thing: rdilc writes each titled Menu as a MenuBarItem named by the title that opens it. `MenuBarItem.menu` has no spelling here, so the item's `onClicked` opens it |
| `ToolTip` | a word about the control it is written in, under it: `text`, `delay`, `timeout`. On a phone there is no hovering, so a press and hold is what shows one -- `onPressAndHold: { tip.show() }` -- and it goes away by itself after `timeout` ms. `show(text, timeout)` (both may be left out: the words it has, its own `timeout`), `open()`, `close()` and `hide()`; `showDelayed()` waits `delay` ms first, which is what a mouse wants. From a handler, the attached `ToolTip.show(text, timeout)` and `ToolTip.hide()` say it with the window's shared tip, about the element the handler is on |

A drag on a Drawer's strip belongs to the drawer, so a press within
`dragMargin` of that edge does not reach what is under it; `dragMargin: 0`
turns the gesture off.

Everything here is `rdil_ui::popup::Popup` underneath (`crates/rdil-ui/src/popup.rs`), which
places what it is given in the frame's own coordinates -- under an anchor, in
the middle, at a point, or over the whole screen for a drawer -- clamps it to
the screen, and arranges, ticks and draws it after everything else. A modal one
also says `blocks()`, and routing then keeps the press from the tree beneath
it.

#### Long names and the material2 style

A screen written for another toolkit's controls carries over with the names it already
has. This is what the `material2` style and the controls it shares with the others
take, beyond what the sections above list:

- **The Material attached properties.** `Material.theme`, `Material.primary`,
  `Material.accent`, `Material.foreground`, `Material.background` and
  `Material.elevation` are written on any element. rdilc works them out while it
  compiles, in the file that writes them: a write passes to the elements beneath
  it (never `elevation`, which is one element's), a read -- `Material.accent`, its
  `.r`, `.g` and `.b`, `root.Material.accent` -- gives the nearest write above it
  in the file, and on the root `ApplicationWindow` the write is the Theme's own, so
  it reaches every control on the screen. Nothing of it exists while running.
- **The read-only palette.** `Material.hintTextColor`, `dividerColor`,
  `secondaryTextColor` and the rest are read as the style's Theme properties of the
  same names.
- **JavaScript's `===` and `!==`**, which mean `==` and `!=`: a rdil value has one type
  and is never converted to compare.
- **`font.pointSize`**, written or read, is `font.pixelSize`: on Android this draws a
  point as a dp of em (measured: `font.pointSize: 17` in Open Sans is 47 device px at
  2.75).
- **`font: control.font`**, a whole font, is its parts -- `font.family`,
  `font.pixelSize`, `font.weight`, `font.italic`, `font.bold` -- each read from the
  same part of the value: a control's own `font.*` properties, or a `font` value's
  fields. Parts the element does not take are left out.
- **`Label.ElideRight`, `Text.WordWrap`, `Text.AlignHCenter`** where a control takes
  the name as a string -- Label's `elide`, `wrapMode` and alignments -- are that
  string, an alignment as rdil's word for it.
- **Anchors on a child of what places its children itself**:
  `anchors.fill: parent` on the content of a ToolBar or a Pane (a row, a column
  here; a plain Item elsewhere) is `Layout.fillWidth` and `Layout.fillHeight`, and in a
  slot's holder -- a button's `contentItem` -- nothing, as it fills already;
  `anchors.centerIn: parent` is `Layout.alignment: Dil.AlignCenter` with
  `Layout.centerIn: true`, which puts a layout's children in the middle of the room
  they leave along its axis; `anchors.verticalCenter` across a row (to the parent's,
  or to a sibling's -- the label beside a SpinBox) and `horizontalCenter` across a
  column are that alignment. An anchor along the axis the container places, a
  margin, or an anchor to anything else is still an error.
- **`RowLayout` and `ColumnLayout`** space their children 5 dp apart unless told, as
  They do; rdil's own `HorizontalLayout` and `VerticalLayout` still put none.
- **`contentItem:`** on Switch, CheckBox and RadioButton spans the box less the
  padding with the indicator over its leading edge; the default label pads
  itself clear of it, and a replacement reads `control.indicator.width`,
  `control.spacing`, `control.mirrored` (a mirrored layout, or a right-to-left language) and
  `control.font` to do the same. Given a width, a wrapping content item wraps in it
  and the control is as tall as its lines. Their `font.family` is the style's face
  by name, so a label that copies `control.font` keeps it rather than taking the
  app font.
- **`AbstractButton`**: a button with no look of its own -- a press, a hold, a key
  and a tap, `checkable`, the states, empty `contentItem:` and `background:` slots,
  and padding. **ToolButton** is a Button (`ToolButton : Button`), so it takes
  `contentItem:` and `background:` as a Button does.
- **A ToolBar's `Material.background`** is its colour, as a tool bar colour follows
  it; `color` follows it until a screen sets that instead.
- **Alpha-first colour order.** `argb_colors: true` in `rdilc::build::Options` (DIL's
  `COLORS argb`) reads a colour string
  with an alpha pair, `"#aarrggbb"` and `"#argb"`, in the app's own
  files; without it, and always in the controls rdil ships, it is CSS's
  `"#rrggbbaa"` and `"#rgba"`.
- **font sizes.** rdil measures a font size as the height of the line; other toolkits
  measures it as the em, which in Roboto is a sixth smaller and in Open Sans more
  than a third. The material2 style always reads a size as the em. On any other
  style, `em_font_sizes: true` in `rdilc::build::Options` (DIL's `FONT_SIZES em`)
  does the same for a ported app, so
  its `font.pixelSize` and `font.pointSize` come out as they did before. The
  style's own type sizes (`Theme.fontSize` and the rest) go through
  `Theme.textSize()`, so the controls do not change with it: in `material` and
  `materialyou` those sizes are Material 3's type scale, which is the em (body
  medium is 14sp on a 20sp line), and the function draws them at that em
  either way; in `simple`, `fluent` and `cupertino` they are line heights, and
  the function gives the em that draws the style's face at the same glyphs.
- **Flag sets.** `|` and `&` join whole numbers (and still alignments), folded when
  the operands are constants; a hexadecimal literal is `0x400`. An enum is declared
  inside a component -- `enum ClosePolicy { NoAutoClose = 0  CloseOnEscape = 16 }` --
  and read, `Popup.CloseOnEscape`, `Dialog.Ok`, `Slider.SnapAlways`.
- **Controls.** `hoverEnabled` on every control that draws hover. Popup and Dialog
  `closePolicy`; Dialog `standardButtons`. Slider and RangeSlider `snapMode`. ToolBar
  `position`. ComboBox `textRole` and `valueRole` -- string literals, read where the
  model is written, over a list of structs, a ListModel or a `model<T>` (whose
  changes the box follows) -- with `currentValue`, and `displayText` as a property the app can
  write. StackView `pushEnter`, `pushExit`, `popEnter` and `popExit` as transitions
  that see the page entering or leaving. SplitView's attached `SplitView.preferredWidth`,
  `minimumWidth`, `maximumWidth`, `fillWidth` and the rest, and a `handle:` element.
  A ScrollView's `contentWidth`, `contentHeight` and `clip` are read, checked and
  dropped: it always clips, and the one-axis view sizes its content to itself.
- **The attached ToolTip.** `ToolTip.text`, `ToolTip.visible`, `ToolTip.delay` and
  `ToolTip.timeout` on any element show one tip, the window's, which a
  `ToolTip { shared: true }` written in the `ApplicationWindow` and in every
  `Window` element provides: an item's tip is shown by its own window's, so each
  window of a multi-window app has tips, and closing one leaves the others theirs.
  An app none of whose own .dil files writes `ToolTip.*` has no shared tip at all:
  `rdilc::build::app()` reads them as it builds and leaves the windows' tips out (about
  18 KB of a blank Windows app).
- **The attached EditableToolBar.** `EditableToolBar.key`, `.action`, `.text`, `.glyph`,
  `.family`, `.icon`, `.deletable`, `.pinned`, `.enabled` and `.overflow` on a child of an
  `EditableToolBar` say which piece of the bar it is and what the bar's menus call it
  (docs/controls/editable-toolbar.md). rdilc keeps them in a `ToolPieceAttached`
  (`crates/rdil-ui/src/toolbar.rs`) beside the element, found by the item in a side
  table -- no field on the item -- and writes them by a call; they are never read back
  as expressions. The bar orders its row through `BoxLayout::order_fn` and
  takes pieces out of it at the width it has through `BoxLayout::fit_fn` / `aside`.
- **Sizes and fonts.** `fontSize: 14` is `font.pixelSize`, the em, in this style
  (the other two measure the height of the line, a sixth more): choosing `material2`
  turns `rdil_render::font::set_em_sizes(true)` on as the program starts. Where a phone ships
  one variable Roboto, the medium weight (500) is drawn as a one-step thickening of
  the regular face, so Button, TabButton and the delegates look. The ripple
  is the state layer's own colour at material2's alpha.
- **An instance's own size beats the component's.** A component that binds a property
  of its root while running -- ComboBox's `width`, computed from the widest row --
  gives it up when the instance writes it: `ComboBox { width: 86 }` is 86 wide, and
  so is any other root property the component computes. It is the same rule as for a
  component's own properties, which an instance's value replaces.
- **What is left out.** ColorDialog has no eye-dropper.

The colour picker's parts are controls in their own right, for an app that draws
its own: `SaturationLightnessPicker` (one hue, lightness running across and
saturation down, a fragment shader and a ring; `picked(sat, light)`), `PickerSlider`
(a 20 dp strip with a handle, whatever track the app draws, `picked(value)`; it
writes nothing itself, so its `position` can be bound), `PickerHandle`,
`Checkers` (the tiles behind a translucent colour) and `ColorInputs` (the Hex, RGB,
HSV or HSL box and its fields; `colorModified(h, s, l, a)`). A TextField takes
`filledContainer: true` for the filled box ColorInputs use; the other two styles
accept it and draw what they always draw. The colour arithmetic they share is
`crates/rdil-ui/src/colorpick.rs`, header only.

**Typing in a popup.** What is being typed into inside a Popup, a Dialog or a Menu is
in the popup's own tree, so the keys -- a hardware key, and the Backspace and Enter a
soft keyboard sends as keys -- go there while a field in it has focus, Tab included.
When the popup closes, every editor in it lets go of the keyboard and its handles
(`Item::blur()`), and comes back with focus when the popup opens again. A popup
that centres itself lays out in what the soft keyboard leaves, so a Dialog moves up
to sit above it: see [Keyboard avoidance](#keyboard-avoidance).

#### Watching a property

`on<Property>Changed` runs when a property really changed. On the component's
own root element it watches one of its own properties; on an **instance** it
watches one of that component's, as change signals do:

```dil
Sheet : Column {
    property real volume: 40
    property int  saves:  0
    property string name: ""

    function save() { saves += 1 }

    Popup { id: sheet; onOpenedChanged: { if !sheet.opened { save() } } }
    Slider { onValueChanged: { volume = value } }
    TextField { onTextChanged: { name = text } }
}
```

A handler runs once the frame's bindings have settled, for the value its
property came to. A property that is a binding -- `readonly property int total:
count + list.total` -- is worked out again when what it reads moves, sometimes
twice in one frame (its own state first, then what an instance made of the
same state): its handler is run once, for the last of them, and not at all when
that is the value it was last run for. A property handlers assign is told once
for a frame in which an assignment changed it, whatever it ends at -- `busy =
true; busy = false` in one handler still runs `onBusyChanged`.

What sees it is the poll the holder already looks at the instance with, so the
handler runs in the frame the value moved in, and nothing has to read the
property for it to fire. An **alias** is watched the same way, through its
getter: a TextField's `text` is an alias of the TextInput inside it, and
`onTextChanged` on the field -- or a binding reading `field.text` -- sees each
key typed into it. An alias onto the geometry inside an instance is the
layout's rather than a value, so it has no change handler; a binding reads it.

A **built-in element** has one for what the runtime keeps by itself and the
frame already looks at -- what a handler or a control *reports*, as against what
a screen writes: a pinch's `activeScale`, a drag's `active`, a MouseArea's
`pressed`, an Image's `status`, and a Flickable's `contentX` and `contentY`:

```dil
Zoomer : Item {
    property real zoom: 1
    PinchHandler {
        id: pinch
        target: null
        onActiveScaleChanged: { zoom = pinch.activeScale }
    }
    Flickable {
        id: fl
        contentHeight: 900
        onContentYChanged: { zoom = 1 + fl.contentY / 900 }
    }
}
```

It runs in the frame the value moved in, after the frame's other work, so what it
reads is already the new value.

**Any other property of a built-in element** can be watched too -- a Rectangle's
`color`, a Text's `text`, an item's `opacity`, and the geometry the layout
decides: `x`, `y`, `width`, `height`, `implicitWidth`, `implicitHeight`,
`visible` and `enabled`:

```dil
Card : Item {
    property int resizes: 0
    property int recolors: 0
    property bool warm: false
    Rectangle {
        id: panel
        width: parent.width / 2
        height: 40
        color: warm ? "#f05a7a" : "#2f7fd6"
        onWidthChanged: { resizes += 1 }
        onColorChanged: { recolors += 1 }
    }
}
```

rdilc gives the component a hidden property bound to `panel.width` and hangs the
handler on that property's change, so it is found the way any binding's change
is: once a frame, after layout, whoever made it -- a binding, a handler, a state,
an animation or the layout itself -- and it runs once however many times the
value moved in that frame. The value the property first settles on is where the
watch starts, not a change. It costs what a readonly property bound to
`panel.width` would; nothing is spent on a property no handler watches. An
element inside a repeated block, a delegate or an inline Component cannot be
watched this way yet: give that block's own element a property bound to it and
watch that.

A Flickable, and a ListView or a GridView, also say when the content starts and
stops moving: `onDragStarted` and `onDragEnded` (a finger has it, or lets go),
`onFlickStarted` and `onFlickEnded` (it is thrown, and comes to rest) and
`onMovementStarted` and `onMovementEnded` (either one).

#### ApplicationWindow, Page, ToolBar

```dil fragment
ApplicationWindow {
    header: ToolBar {
        ToolButton { text: "Menu"; onClicked: { side.open() } }
        Label { text: "Inbox"; stretch: 1; fontSize: Theme.titleFontSize }
    }
    footer: TabBar {
        id: bar
        TabButton { text: "All" }
        TabButton { text: "Unread" }
    }

    StackView { id: stack; initialItem: home; Page { id: home } }
    Drawer { id: side; Label { text: "Folders" } }
}
```

`ApplicationWindow` is the whole screen: `header`, `footer` and `menuBar` are
slots, so an instance hands each one an element of its own and pays for none
it does not write. What is written inside fills the room the bars leave. The
`overlay` is where a popup goes; here a popup says `overlay: true` for itself
and is drawn over the whole screen regardless, so a `Popup` works with no
`ApplicationWindow` at all, and `title` and `visible` are taken and do
nothing -- there is one window on a phone and it is always up.

`Page` is the same shape one size down: a `header` and a `footer` slot around
a column, sized to what holds it -- a `StackView`, a `SwipeView`, an
`ApplicationWindow` -- with the room those leave going to the column rather
than pushing the footer off the screen, which is why a page longer than the
screen is the content's to scroll and not the layout's to get wrong. Its
`title` is kept: nothing draws it, a header reads it
(`text: stack.currentItem.title`).

`ToolBar` is a surface a touch target tall with what is written inside it in a
row; a `Page`'s `header` or `footer` is usually one, but it is just an Item
and goes wherever a screen puts it. Its `position` (`ToolBar.Header` or
`ToolBar.Footer`) says which edge it pads for in an edge-to-edge window.

A ToolBar or a TabBar (or a component based on one) given to an
ApplicationWindow's or a Page's `footer` is a footer, as setFooter makes
it: rdilc writes `position: ToolBar.Footer` on it unless it says a position
itself, so it pads itself clear of the navigation bar, and a TabBar draws its
line along its top.

#### TabBar and TabButton

```dil
TabBar {
    id: bar
    TabButton { text: "All" }
    TabButton { text: "Unread" }
}
```

Every tab is the same width, sharing the bar, with a line under the current
one -- over it for a footer bar (`position: TabBar.Footer`, as Material
draws it). A TabButton takes `font.*` and `icon.color`, `icon.width` and
`icon.height`. Tapping a tab moves `currentIndex`; writing `currentIndex` -- from a
binding, or from a `SwipeView` it is paired with -- checks the tab it names.
A `TabButton` finds the bar it belongs to by being a child of its row, as
`ButtonGroup` finds a control's siblings; written outside a `TabBar` it is a
plain checkable button that answers for nobody.

#### StackView

```dil
StackView {
    id: stack
    initialItem: home

    Page { id: home;   Button { text: "Open"; onClicked: { stack.push(detail) } } }
    Page { id: detail; Button { text: "Back"; onClicked: { stack.pop() } } }
}
```

A page written inside it is named by its id: `push(page)`, `pop()` and
`replace(page)` take an **element** -- `page: element` is rdil's parameter type for
one, resolved to the item itself where the Rust is written.

A page can also be pushed (or replaced in, or pushed at once) by name:
a component's name, a file's name, or an inline `Component`'s id, with the
properties to give it:

```dil fragment
stack.push(SettingsPage, { tab: 2 })        // a component of the app
stack.push("SettingsPage.dil", { tab: 2 })  // the file it is in: the name is what counts
stack.replace(detail, { n: 3 })             // Component { id: detail; ... }
```

The name is a literal, resolved where the Rust is written -- nothing is looked up
while running; anything else is an error that points to the Navigator. The page
is made into the stack as the Navigator makes a page, its properties checked as
`create`'s are (every `required` one given), and the call gives a handle to it.
The stack owns it: once it is popped and has slid out, it is destroyed, and its
memory kept for the next.

Only the pages on the stack are drawn, and while a push or a pop is under way
only the two pages the move is between. Pushing slides the new page in from
the trailing edge over the one below; popping slides the old one back out the
same way, over `transitionDuration` ms (`Theme.transitionDuration`).
`transition: "none"` swaps them instead, and a page that wants its own motion
reads `stack.slide`, which runs 0 to 1 through every move -- this is rdil's
answer to `pushEnter` and `pushExit`, which name animations for the
pages themselves. `depth` is how many pages are on the stack; the back key
pops it, down to the one page that is never popped, before anything else on
the screen hears the key.

`pushImmediate(page)` and `popImmediate()` are `StackView.Immediate`
operation: the same moves with no transition. `insertItem(index, page)` is
6.7's: the page goes in at `index`, bottom first. `indexOf(page)` says where a
page is, or -1 (the attached `StackView.index`). `get(index)` is the page at
`index`, `currentItem` the top one and `empty` says there is none; `clear()`
takes every page off, the first too, at once, and `popToIndex(index)` (
6.7's) pops back down to the page at `index` with the pop's slide --
`popToIndex(indexOf(page))` is `pop(page)`.

A page written inside one StackView can be pushed, inserted or replaced into
another in the same screen. It comes off the first stack, which then shows
what was under it, and its element moves into the second view. From then on
it is laid out, drawn and tapped there. Nothing is created or destroyed:
The equivalent is a pop from one view followed by a push onto the other. This
is how a landscape split keeps a list in one pane and opens its screens in
the pane beside it, and moves the open screens back onto the phone's single
stack when the layout changes:

```dil fragment
function openLog() {
    if desktopLayout { rightPane.push(logScreen) } else { mainStack.push(logScreen) }
}
onDesktopLayoutChanged: {
    if !desktopLayout && rightPane.indexOf(logScreen) > 0 {
        mainStack.insertItem(1, logScreen)   // under a full-screen page that is open
    }
}
```

#### Navigation: routes and the Navigator

A screen cannot reach the StackView that holds it, so an app with more than a
page or two ends up inventing its own way for a page to ask "open the settings":
a signal per screen, a string the shell matches, a counter per page. It can be written
as `stack.push("SettingsPage.dil", { tab: 2 })`, from where
the stack can be named. rdil's answer for the rest is a **route table**, a `.nav`
file the compiler checks, and a **`Navigator`** that turns it into the pushes
:

```nav
// app.nav
routes Nav

route settings()                          -> SettingsScreen
route book(bookId: int)                   -> BookDetailPage   path "book/{bookId}"
route article(slug: string, kind: string) -> ArticleScreen    path "article/{kind}/{slug}"
route logs(ids: list<int>)                -> LogsScreen
```

```rust
// build.rs
rdilc::build::app(&["ui/main.dil"], &rdilc::build::Options { routes: vec!["ui/app.nav".into()], ..Default::default() });
```

```dil fragment
AppShell : Item {
    StackView {
        id: stack
        initialItem: home
        Page { id: home }
        SettingsScreen { id: settingsScreen }   // held: written here, reused
        // BookDetailPage is written nowhere: made when it is opened
    }
    Navigator { routes: Nav; stack: stack }
}

Button { text: "Open"; onClicked: Nav.book(42) }          // from any file
```

```rust
crate::app_nav::Nav::fn_book(cx, 42);   // from Rust: taken at the next frame's start
```

**The table.** `routes Nav` names it -- the name every `.dil` and the Rust call it
by, chosen by the app -- and each `route` line is a name, typed parameters and
the component it shows. A parameter is `bool`, `int`, `real`, `string`,
`color`, `list<int>` or `list<string>` (what a persisted back stack can write
down), and must name a property of the target with the same type: the route
writes it there. Every `.dil` of the app sees the table as a global:

| | |
|---|---|
| `Nav.book(42)` | opens the route: its page gets the arguments and is pushed |
| `Nav.book.push(42)` | the same on a page of its own, even when one is up (below) |
| `Nav.back()` | pops the newest routed page on a shown stack, its page asked first; false when there is none |
| `Nav.current` | the newest routed page on a shown stack, as `Nav.Route.book`; `Nav.Route.none` when only the stacks' own first pages show. A binding may read it -- a rail or a bottom bar |
| `Nav.depth`, `Nav.canGoBack` | how many routed pages are up, across every stack; `depth > 0` |
| `Nav.open(url)` | matches a link against every `path`, in the order declared; false when none matches |
| `Nav.bookUrl(42)` | the link a route with a `path` is opened by: `myapp://book/42` |

`Nav.Route` is an enum (also spelt `NavRoute`), so a function may take one:
`function placeOf(route: Nav.Route) -> element`. A route call is checked like
any call -- `Nav.bok(42)` is an error with a "did you mean" -- and, unlike
other calls, its arguments are not converted: `Nav.book("42")` is an error,
since text is what `Nav.open()` parses. A binding cannot call a route; it is a
write. Called from a handler a route is served at once, in that frame, with the
slide starting; called from Rust between frames it is served at the next frame's
start; asked for before the stacks are built (the link that started the app)
it waits until they are.

**Held or created.** Where the target is written decides. `rdilc --nav-notes`
(or `DILC_NAV_NOTES=1`) prints which for every route (`rdilc: route settings ->
SettingsScreen: held by settingsScreen`); the build itself stays quiet, and the
generated `dilnav_go_<route>` says the same in its first comment:

- *held*: an element of the target's type -- or of a component built on it
  (`MyBook : BookPage { }` holds `-> BookPage`, unless another route shows
  `MyBook` itself) -- written directly inside a stack the
  Navigator manages is that route's page, one instance for the app's life,
  as every page written in a StackView is. Opening it when it is already up
  pops back down to it and writes the new arguments; two held pages of one
  routed type (or two derived from it) is an error.
- *created*: a target written nowhere is made when the route opens it --
  `required` properties must all be parameters -- into the stack's box, owned
  by the component that writes the Navigator (the inspector counts it with the
  other created instances), and destroyed once it has slid out after being
  popped. Each opening is a page of its own: a book page may open another book
  page over itself. The pool keeps one spare per type, so open, back, open
  again allocates nothing after the first time.

`Nav.book.push(42)` opens a fresh, created page even when the held one is up;
a target with a `required` property no parameter gives cannot be created, and
`.push()` then opens the held page as `Nav.book()` does.

Keep a page held when it must hear things while it is not shown -- a list told
a record was deleted -- and let it be created when it only matters while it is
up: a held page's bindings keep being worked out while it is hidden (the
suite's measurement: 1,380 evaluations over 60 ticks of a global a hidden held
page reads, none for the created one).

**Arguments and `routed()`.** The arguments are written through the target's
setters before the push, so `StackView.onActivated` sees them. A page that
must do something each time it is opened -- fetch, scroll to its top -- declares
`function routed()`, with no parameters, and the Navigator calls it after
writing the arguments, every time the route is served: a push, a pop back to it,
a replay. It runs straight after the setters, before the page's next recompute,
so a derived property read inside `routed()` may still hold its old value (its
default, on a page the route has just created); compute from the arguments
themselves there. Do not bind a routed property where the page is written
(`BookDetailPage { bookId: shell.selected }`): the route's write and the
binding would fight.

**Several stacks.** A landscape split shows a list and opens its screens in the
pane beside it; a phone opens them over everything. The Navigator asks:

```dil fragment
Navigator {
    routes: Nav
    stack: mainStackView                       // where a route goes unless placeOf says
    function placeOf(route: Nav.Route) -> element {
        if !desktopLayout { return mainStackView }
        if route == Nav.Route.profileEditor { return landscapeStack }
        return mainStackView
    }
}
```

Every stack a `return` names is managed. For a held page `placeOf` runs after
the arguments are written, so it may read them (an app opens one editor in
the list's own pane by its `useCase`). One back stack covers every managed
stack, newest first; Back and `Nav.back()` pop the newest routed page whose
stack is shown, so a hidden tab's stack keeps its pages. The app may still move
the stacks itself -- `stack.pop()`, an edge swipe, a page pushed from one stack
into another when the layout changes -- and the Navigator follows: a page that
moved is still one entry, and one that left every stack is no longer up.
`Nav.current` follows stack changes; a stack hidden by something else is
noticed at the next change.

**Back.** The Navigator answers Back after popups and swiped rows and before
the StackViews' own: if the newest routed page on a shown stack is its stack's
top, that page's `onBackPressed` is asked first -- true keeps the key, what an
editor with unsaved changes needs -- and then its stack pops, with its slide.
A page the app pushed by hand over it is the stack's own Back's, as before.

**Links.** A `path` is segments split on `/`: a literal must match, a `{name}`
hole binds a parameter and is parsed as its type (an enum by its value's name) -- `int` strictly, `real`,
`bool` as `true`/`false`/`1`/`0`, `color` as `rrggbb` or `rrggbbaa`, `string`
percent-decoded. Every parameter without a default is in the path, so a matched
link opens the route whole; lists have no place in a segment. The query part
(`?page={page}`) holds the optional ones and the flattened structs, in any order. The prefixes are the app's own
the `links` feature words: `myapp:` (with or without the `//`) and
`https://example.com/app` both reach `book`, a bare `book/42` does too, and
the fragment is ignored, and so is a query key no parameter names. `Nav.bookUrl(42)` builds the first form,
and may be called from a binding. One line hands links over:

```dil fragment
Inbound { onLinkOpened: { if !Nav.open(url) { Nav.settings() } } }
```

`samples/links` opens a page from `dillinks://item/42` and copies a page's own
link; `rdil-preview --link <url>` hands the preview one.

**Kept across a kill.** `Navigator { ...; persist: true }` writes the back
stack -- a line per routed page, its route and its arguments escaped -- on every
change, and replays it at start without the slide. On Android it goes into the
activity's saved state: a task the system killed in the background comes back
where it was, one the user swiped away starts fresh. Elsewhere it goes into the
settings file under `dil.nav.<table>`, so the app reopens where it was. A line
whose arguments no longer name anything is the page's to deal with, as
An app's book page closes itself when its book is gone; a line that does not
parse is skipped. A fresh copy (`Nav.book.push(2)`) over a held page is written
as `book+` and comes back as a copy, not onto the held page. `persist` is decided when the app is built: `persist: true`
or `false` as written.

**Reopening a page that is up.** A held page opened again while it is on a
stack is popped back to and its arguments rewritten: nothing slides. When it
should come in as a new page would -- a list beside an editor, where picking
another row loads the editor again -- `Navigator { ...; reload: true }` pops it
at once, with whatever is over it, and pushes it again with the slide.
`routed()` runs either way. A route says it for itself after its page:

```nav
route profileEditor(profileId: int) -> ProfileEditorScreen reload
route settings()                    -> SettingsScreen      keep
```

`reload` slides that route's page in again under a Navigator that does not;
`keep` pops back to it under one that does. A page that is its stack's first
never leaves it, and a persisted stack is replayed without the slide either way.
A created page is a new one each time already, and a popup route takes neither
word. `popup`, `reload`/`keep` and `path` follow the page in any order. A
reload is, in order: the page off its stack (`StackView.onRemoved`), the
arguments and `routed()`, the page pushed again (`onActivated`); the page under
it hears nothing of the round trip. The `--nav-notes` line says `reloaded when
up` for each held route that does, and says so when a `reload`/`keep` has no
held page to act on.

**Enums, structs and optional parameters.** A `.nav` may `import "pages.dil"` for the
types its parameters name. An enum parameter is written in a link by its value's
name (`sorted/ByTitle`); a struct is flattened into query keys, a member at a time
and nested ones dotted (`?f.from=2024&f.tags=a,b`). A parameter given a default
(`page: int = 1`, `sort: Sort = Sort.ByTitle`, `f: Filter = {}`) may be left out of
a call and must sit in the path's query part, where a link may leave it out too:

```nav
route sorted(sort: Sort)  -> SortedPage path "sorted/{sort}"
route search(q: string, page: int = 1, f: Filter = {}) -> SearchPage path "search/{q}?page={page}&f={f}"
```

rdilc checks them against the imported declarations: an enum's default is one
of its values, a struct's is `{}`, a struct goes in the query part and never in
a segment, and a type no import declares is an error at the parameter. The
imported file may itself be one of the routed screens -- `pages.dil` declaring
`enum Sort` and a page that calls `Nav.back()`: the table's global then copies
that file's enums and structs in rather than importing it (which would be a
cycle), the `.nav`'s module declares them, and the file, compiled with `--routes`,
takes them from there.

Two routes may share a path shape when their holes differ in type: an `int`
hole takes only a segment that parses as an int, so `item/{id}` (int) before
`item/{slug}` (string) leaves the second reachable; the other way round, or two
holes of one type, is refused, and so is a `real` hole before an `int` one. A
bare `myapp://` is no segments: it never opens a `path "{x}"` route with `""`.
The lowered global is written beside the output as `<stem>.nav.dil`; a diagnostic that
belongs to no route points at it.

**Popups.** `route confirm(bookId: int) -> ConfirmDialog popup` opens a Popup or a
Dialog over whatever page is on top; Back closes it, and closing it pops its entry.
`popup over book` makes a link to it (`book/7/confirm`) restore the page under it
first. A popup route is a component that is a Popup or a Dialog.

**A Navigator per window.** Each `Window` may have a Navigator of its own. A route
called as `Nav.book(42)` goes to the active window's -- the window the last press
was in, or the main window for a link from outside -- and `Nav.in(win).book(42)`
picks one (`win` is a Window's id); from Rust, `Nav::fn_book_in(cx, win, 42)`.

**Results.** A page that answers -- a colour picked -- emits a global signal
before `Nav.back()`, and whoever opened it hears it through `Connections`:

```dil fragment
global Picks { signal colorPicked(c: color) }

// the picker page
Button { onClicked: { Picks.colorPicked(swatch.color); Nav.back() } }

// whoever opened it
Connections { target: Picks; function onColorPicked(c) { accent = c } }
```

**What it costs.** An app with no `routes` links none of it and generates the
same code, byte for byte. A route is one enum value, one signal, two small
functions and one handler in the Navigator's component; the runtime
(`crates/rdil-ui/src/navigator.rs`) is 2.8 KB on arm64. Idle, a Navigator does
nothing a frame; it works when a route is called or a stack changes.

#### SwipeView and PageIndicator

```dil
SwipeView {
    id: view
    Page { Label { text: "Welcome" } }
    Page { Label { text: "Sign in" } }
}
PageIndicator { count: view.count; currentIndex: view.currentIndex }
```

The pages are written inside and each is given the whole view. A drag follows
the finger the way a `Flickable`'s does, and letting go settles on the
nearest page, or the next one along from wherever it started if the finger
was going fast enough for a flick rather than a nudge -- never more than one
page, whatever the drag itself covered, which matters at either end: a drag
that lands exactly on a page there is a whole number by the time it is read,
which counting from the page it started on tells apart from "not there yet."
`currentIndex` is which page is shown, moved by a drag or written from
outside -- a `TabBar`, a tap on a `PageIndicator`.

`PageIndicator` is one dot per page, the current one filled in; it knows
nothing about the view it is next to, which is what a screen tells it with
`count` and `currentIndex`, which wires the two together.
`interactive: true` makes the dots tappable: the dot pressed becomes
`currentIndex`, so ( `SwipeView { currentIndex: indicator.currentIndex }`
follows it), and `tapped(index)` says which. Right to left, a SwipeView's
pages run the other way: the first is shown first and the next is to its left.
It makes `maximumDots` dots at most (64): with more pages than that it shows a
run of them that keeps the current page in its middle, so a `count` bound to a
long list does not make an element a row. `firstIndex` is the page the first
dot stands for -- 0 unless there are more pages than dots -- and a `delegate`,
whose `index` counts the dots, finds its page as `index + indicator.firstIndex`.

Neither of these binds to the other on both sides -- nothing here does; rdil
has no two-way binding -- so a `TabBar` beside a `SwipeView` is kept in step
by each writing the other's `currentIndex` when its own changes, not by one
binding to the other:

```dil
TabBar  { id: bar;  onCurrentIndexChanged: { view.setCurrentIndex(bar.currentIndex) } }
SwipeView { id: view; onCurrentIndexChanged: { bar.currentIndex = view.currentIndex } }
```

A binding from `view` to `bar` (or back) would leave nothing free for a swipe,
or a tap, to move on its own account: the bound side would be put back
wherever the binding says the next time anything recomputes.

#### SplitView

```dil
SplitView {
    orientation: Dil.Horizontal
    Pane { implicitWidth: 160; minWidth: 80; Label { text: "Folders" } }
    Pane { Label { text: "Messages" } }
}
```

Two or more panes side by side (`orientation: Dil.Vertical` stacks them down
instead), with a handle in each gap, dragged to give one pane room and take
it from the other. On a desktop the pointer over a handle (and through its
drag) is the split cursor, `Dil.SplitHCursor` across, `Dil.SplitVCursor` down. A pane's `implicitWidth` (or `implicitHeight`, down the
other axis) is what it would like, `minWidth`/`minHeight` the least it will
take; what asks for nothing shares what is left evenly. The panes are the
screen's own elements, not a repeated block, so `Layout.preferredWidth` means
nothing here -- there is no layout to attach it to.

Everything from `TabBar` down is `crates/rdil-ui/src/nav.rs`: a `TabButton` finds
its bar, a pane's size and a `StackView`'s stack are kept there rather than on
the control, by the control's own address, the way `crates/rdil-ui/src/checkgroup.rs`
keeps a checkable control's group. A screen with none of these links none of
it.

#### CodeView

```dil fragment
CodeView {
    lines: root.sourceLines           // list<CodeLine>: { text, spans: list<CodeSpan> }
    markers: root.breakpointLines     // list<int>, 1-based: a dot in the gutter
    hollowMarkers: root.unboundLines  // ...drawn as a ring
    currentLine: root.stoppedAt       // an arrow and a highlight; 0 for none
    selectedLine: root.frameLine      // a second, quieter highlight
    onGutterClicked: root.toggle(line)
}
```

Read-only source text with a gutter: line numbers, a marker column and an arrow,
and the text in a fixed-width face (`fontFamily`, `"monospace"` by default),
scrolled sideways when a line is longer than the view while the gutter stays put.
It is what DILdbg shows code in, and fits a diff or a log. It knows no language:
a `CodeLine` is a line's `text` and its `spans`, `{ start, length, color }` in
code points from the line's start, in order and not overlapping, which the app
works out; what no span covers is drawn in `textColor`. A tab runs to the next
multiple of `tabSize` columns (4) and counts as one character in a span.
`revealLine(n)` scrolls
line n into view (a third of the way down when it was not). `gutterClicked`,
`lineClicked` and `lineDoubleClicked` say which line, 1-based.

It takes the keyboard (a click or Tab). Up and Down move `selectedLine`, Page Up
and Page Down a screenful, Home and End to the first and last line, and Left and
Right scroll sideways. A click selects a line. Shift+click or Shift with those
keys makes it a range (`selectionFirst` .. `selectionLast`), Ctrl+A selects every
line, Escape goes back to one, and Ctrl+C copies the selected lines
(`selectedText()`). A `selectedLine` the app writes is one line again. A row is
as wide as its text draws, so a line of wide characters (CJK, emoji) widens the
view as it is drawn and its end can be scrolled to.

Rows are a ListView's, made only for the lines in view, so a long file costs
what a screenful does. The structs are declared in the control's own file
(`controls/common/code_view.dil`): a file that writes `CodeView` can name
`CodeLine` and `CodeSpan`, and its Rust fills them as `CodeLine`. The colours
are Theme's (`base`, `alternateBase`, `text`, `accent`, `highlight`, `error`),
each a property to set.

### Builtins

`Math`, string, number and `Dil` functions, compiled rather than dispatched.
Most become one Rust expression; the rest call `crates/rdil-ui/src/builtins.rs`,
which is a translation unit of its own, so a screen that uses none of them links
none of it.

| | |
|---|---|
| `Math` | `min`, `max` (any number of arguments from one, as JavaScript's), `abs` and `sign` (all four an `int` when their arguments are ints, a whole number written out among them: `Math.min(n, 4)` may end a range or be an index), `floor`, `ceil`, `round`, `trunc` (always `int`; a value past an int's range stops at its end), `sqrt`, `cbrt`, `pow`, `hypot`, `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `atan2`, `log` and `exp` (natural), `log2`, `log10`, `random` ([0, 1), a new one each call), `PI`, `E`, `LN2`, `LN10`, `LOG2E`, `LOG10E`, `SQRT2`, `SQRT1_2` |
| `Toast` | `show(text)`, `show(text, Toast.Long)`: Android's toast -- see [Toasts](#toasts) |
| string | see [Strings](#strings) below: `+`, `length`, `isEmpty`, `characterCount`, cutting, searching, splitting, replacing, padding, case, numbers, comparing, `arg` |
| regexp | `/.../flags`, `RegExp(pattern, flags)`, `re.test(s)`; see [Regular expressions](#regular-expressions) |
| number | `toFixed`, `toLocaleString`, `toString`, an int's `toString(radix)` |
| text | `encodeURIComponent`, `decodeURIComponent`, `Dil.btoa`, `Dil.atob`, `String.fromCodePoint` |
| colour | `Dil.rgba`, `Dil.hsla`, `Dil.hsva` (the alpha may be left out, 1), `Dil.color("red")`, `Dil.colorEqual(a, b)`, `Dil.darker`, `Dil.lighter`, `Dil.tint`, `Dil.alpha`, `Dil.oklch`, `Dil.oklchL`, `Dil.oklchC`, `Dil.oklchH`, `Dil.luminance`, `Dil.contrasting` |
| value | `Dil.point`, `Dil.size`, `Dil.rect` |
| date | `Date.*`, `Calendar.*`, `Dil.formatDate`, `Dil.formatTime`, `Dil.formatDateTime`; see [Dates and calendars](#dates-and-calendars) |
| other | `dTr`, `Dil.callLater` |

`Dil.oklch(l, c, h)` makes a colour from its OKLCH lightness (0 to 1), chroma (0 is
grey; about 0.4 is the most a screen shows) and hue in degrees, with an alpha as a
fourth argument; a chroma sRGB cannot show at that lightness is pulled in, the hue
kept. `Dil.oklchL(color)`, `Dil.oklchC(color)` and `Dil.oklchH(color)` read the three
back, so one colour is made from another the way CSS's relative colours are --
`Dil.oklch(Dil.oklchL(c) - 0.1, Dil.oklchC(c), Dil.oklchH(c))` is `c` a tenth
darker, the same hue. OKLCH's lightness is even to the eye, where `Dil.darker` scales
HSV's value. `Dil.luminance(color)` is WCAG's relative luminance, 0 black to 1 white
(the contrast of two colours is the lighter's plus 0.05 over the darker's plus 0.05),
and `Dil.contrasting(color, ratio)` is a colour to write on `color` with: it blended
towards white or black, whichever is further, by just enough for that ratio -- 4.5 for
body text, 7 for the best -- and all the way where the ratio cannot be had.

```dil
Summary : Text {
    property int  taps: 3
    property int  best: 7
    property real load: 42.5

    function summary() -> string {
        let name  = dTr("  Declarative  ").trim()
        let shout = name.toUpperCase().slice(0, 6)
        return "{shout} {name.length} {Math.max(taps, best)} {load.toFixed(1)}%"
    }

    text: summary()
}
```

Colour components run from 0 to 1. `dTr` looks its text up in the
active language's catalog; see [Translations](#translations).

`Dil.callLater(fn)` names a function of the component that takes no parameters and
runs it **once**, at the end of the frame that asked — however many times it was
asked — after the recompute and before paint, so what it changes is seen in that
same frame. A function it schedules may schedule more, up to eight rounds; what is
left over waits for the next frame. Scheduling work is a write, so only a handler,
or a function only handlers call, may do it.

### Toasts

Android's toast -- a short message at the bottom centre of the screen that goes
by itself -- with no element to write:

```dil
Button { text: "Save"; onClicked: { Toast.show("Saved") } }
Button { text: "Sync"; onClicked: { Toast.show("Syncing in the background", Toast.Long) } }
```

```rust
rdil_ui::toast::show(cx, "Connection lost", rdil_ui::toast::SHORT);   // the frame thread
rdil_ui::toast::show(cx, "Connection lost", rdil_ui::toast::LONG);
// from another thread: post it (rdil_core::PostHost::posted(cx).poster())
```

They queue as `android.widget.Toast` does: one is on screen at a time, for
`Toast.Short` (2 s, the default) or `Toast.Long` (3.5 s), fading in and out, and
the next waits for it to leave. rdil draws it itself, the same on the phone and
in the preview and under every style: Android's dark rounded box with light 14 dp
text in the UI face, 24 dp above the bottom of the room the screen has (the
navigation bar stays clear), over everything -- popups and dialogs included --
and it takes no touch. A toast raised between frames, by a network callback say,
shows in the next frame. The runtime part is `crates/rdil-ui/src/toast.rs`; an app
that never shows one links none of it.

**ToastManager** is the same inside a box a screen chooses -- a pane of a split
view, a card -- with a queue of its own:

```dil
Rectangle {
    width: 320; height: 180
    ToastManager { id: toasts }        // fills the rectangle; write it last
}
Button { text: "Here"; onClicked: { toasts.show("Shown in the card", Toast.Short) } }
```

Its `color`, `textColor`, `fontSize`, `bottomMargin` and `maximumWidth` say how it
looks. An app with a `Toast` or a `ToastManager` of its own -- a ported app's
Toast -- gets its own: the builtin and the control give way.

**SystemToast** is the platform's own toast rather than rdil's drawing of it --
on Android, `android.widget.Toast` itself, which the system draws in its own
style and shows over other apps too:

```dil
Button { text: "Copied"; onClicked: { SystemToast.show("Copied", SystemToast.Long) } }
```

```rust
rdil_ui::screen::notify::system_toast(cx, "Copied", rdil_ui::toast::SHORT);
```

Its Java is embedded in `libmain.so` like `rdil_bt`'s, and only when something
names `SystemToast`, and built only for the `system_toast` feature: without the word
rdil's drawn toast is shown instead. No `classes.dex` either way. Where there is no system toast
(Windows, the preview) it is rdil's drawn one. See
[Notifications and background work](#notifications-and-background-work) for
the system's other way of saying something.

### Strings

A string's functions are JavaScript's, and Slint's where Slint has one JavaScript
lacks. `+` joins strings: when either side is a string, the other is written out
as interpolation would write it, so `"n = " + n` and `count + " items"` both work.

A `{ }` hole holds an expression, which may hold strings of its own: in the
other quote as they are, or in the same quote escaped for the string around
them -- `"{ok ? 'yes' : \"no\"}"`, and `'{ok ? "yes" : \'no\'}'` the other way
round. Those are plain -- a brace in one is a brace, and they do not
interpolate -- so `"{ok ? '{' : '}'}"` picks a brace. A template literal,
`` `${a}:${b}` ``, is the same string with `${ }` for `{ }`.

A string is UTF-8. `\uXXXX`, `\u{X...}` and `\xHH` write a character by its
number, a surrogate pair (`😀`) one character above U+FFFF; half of a
pair on its own is no character and is an error. `\0` is a NUL and stays in the
string, which is as long as it was written.

```dil
Tags : Text {
    property string csv: " red, green ,, blue "
    property int count: 3

    readonly property string cleaned: csv.split(",").join("|").trim()
    readonly property string header: "Tags (" + count + ")"
    readonly property string padded: "7".padStart(3, "0")         // "007"
    readonly property bool   numeric: "3.5".isFloat()

    text: header + ": " + cleaned
}
```

| | |
|---|---|
| measuring | `length` (code points), `isEmpty`, `characterCount` (grapheme clusters: 👨‍👩‍👧‍👦 is one) — all three read without parentheses |
| cutting | `slice(from, to)`, `substring(from, to)`, `charAt(i)`, `at(i)`, `codePointAt(i)` |
| searching | `indexOf(s, from)`, `lastIndexOf(s, from)`, `includes(s)`, `startsWith(s)`, `endsWith(s)`, `search(re)`, `match(re)` |
| splitting and joining | `split(sep, limit)` with a string or a regexp, and a list's `join(sep)` |
| replacing | `replace(what, with)`, `replaceAll(what, with)` with a string or a regexp |
| white space | `trim()`, `trimStart()`, `trimEnd()` |
| padding | `padStart(n, fill)`, `padEnd(n, fill)`, `repeat(n)` |
| case | `toUpperCase()`, `toLowerCase()`, `toLocaleUpperCase(locale)`, `toLocaleLowerCase(locale)`, `equalsIgnoreCase(s)`, `compareIgnoreCase(s)` |
| language order | `localeCompare(s, locale, options)`: see [Sorting by language](#sorting-by-language) |
| normal forms | `normalize(form)`: `"NFC"` (the default) or `"NFD"` |
| numbers | `toFloat()`, `isFloat()`, `toInt()`, `isInt()`; a number's `toString()` and an int's `toString(radix)` |
| formatting | `arg(v)`, which fills the lowest-numbered `%1`…`%9`, so `"%1 of %2".arg(a).arg(b)` fills them in order |
| elsewhere | `String.fromCodePoint(…)`, `encodeURIComponent(s)`, `decodeURIComponent(s)`, `Dil.btoa(s)`, `Dil.atob(s)` |

- **Code points.** Strings are UTF-8, and every index — `slice`, `substring`,
  `indexOf`, `search`, a regexp's matches — counts **code points**, so no cut can
  split a character's bytes. Negative indexes count from the end where
  JavaScript's do (`slice`, `at`); `substring` makes them 0 and swaps its two
  ends when they are the wrong way round, as JavaScript's does.
  `characterCount` counts grapheme clusters by Unicode's rules (UAX #29, emoji
  sequences and flags included), which is what a reader calls characters.
- **Case is the whole of Unicode.** `toUpperCase` and `toLowerCase` use Unicode
  16's full case mapping, not a locale's: `"Straße"` upper-cases to
  `"STRASSE"`, and a capital sigma lower-cases to `ς` at the end of a word.
  `equalsIgnoreCase`, `compareIgnoreCase` and a regexp's `i` compare by
  Unicode's simple case folding, so ß still differs from "ss" there, as in
  JavaScript. The tables are about 12 KB, in `crates/rdil-text/src/unicode.rs`, linked only by a
  screen that uses one of these (a Text's `font.capitalization` keeps its own
  small table). `toLocaleUpperCase` and `toLocaleLowerCase` add the language's
  own rules, as JavaScript's do: Turkish and Azeri `i` ↔ `İ` and `ı` ↔ `I`, and
  Lithuanian's dot kept over `i` and `j` under an accent; the language is the
  active one unless the call names one (about 9 KB with the case tables).
- **Normal forms.** `normalize()` composes (NFC), `normalize("NFD")` decomposes,
  by Unicode 16's tables (about 21 KB, `crates/rdil-text/src/normalize.rs`, linked only when
  called); NFKC and NFKD are not in rdil, and rdilc says so for a literal naming
  one. All of NormalizationTest.txt passes (DIL's `tests/text-strings/normalize-dtest.ps1`).
- **Numbers from text.** The whole string, white space around it aside, must be
  the number. `toFloat` reads the **active language's decimal separator** —
  `"3,5"` in French, `"3.5"` in English — as Slint's does, and a binding using it
  follows a change of language; `toInt` takes digits that fit an int. Anything
  else is 0, and `isFloat`/`isInt` say which it was.
- **Replacements** take JavaScript's patterns: `$$` is a `$`, `$&` the match,
  `` $` `` and `$'` what comes before and after it, and with a regexp `$1`…`$99`
  its groups. `replace` with a string replaces the first occurrence;
  `replaceAll` every one.
- `join` writes each element as interpolation would, so a `list<int>` joins as
  well as a `list<string>`; its separator is `","` when none is given.
- `encodeURIComponent` escapes everything but `A-Z a-z 0-9 - _ . ! ~ * ' ( )`;
  `decodeURIComponent` keeps a `%` that is not followed by two hex digits rather
  than refusing the string. `Dil.btoa` and `Dil.atob` are standard base64 with `=`
  padding over the string's UTF-8 bytes; what is not base64 decodes to `""`.

### Regular expressions

A `regexp` is a value like any other: a literal `/pattern/flags` where a value
starts, or `RegExp(pattern, flags)`. What a string does with one is JavaScript's.

```dil
Search : Item {
    property string query: ""
    property string entry: "call 555-0192 or 555-0142"

    readonly property bool   hasNumber: /\d{3}-\d{4}/.test(entry)
    readonly property string numbers:   entry.match(/\d{3}-\d{4}/g).join(", ")
    readonly property string masked:    entry.replace(/(\d{3})-\d{4}/g, "$1-****")
    readonly property int    firstDigit: entry.search(/\d/)
    readonly property string words:     "one  two   three".split(/\s+/).join(",")
}
```

| | |
|---|---|
| `re.test(s)` | whether it matches anywhere |
| `re.exec(s)` | the first match, as a `RegexMatch` (below) |
| `s.search(re)` | where the first match starts, in code points, or -1 |
| `s.match(re)` | without `g`, the match and each group (`""` for a group that took no part); with `g`, every match; nothing matched is an empty list |
| `s.matchAll(re)` | every match, each a `RegexMatch`; the regexp must have `g`, as JavaScript's must |
| `s.replace(re, with)` | the first match, or every one under `g`; `replaceAll` takes every one whatever the flags. `with` takes `$1`…`$99`, `$<name>`, `$&`, `` $` ``, `$'` and `$$` |
| `s.split(re, limit)` | split at every match, with each match's groups between the pieces |
| `re.source`, `re.flags`, `re.valid`, `re.error` | what it was made from, and whether it is a pattern — see below |
| `re.lastIndex` | where `test` and `exec` start under `g` or `y`, and moved by them — see below |

**A match** is JavaScript's match array, typed: `m[0]` is the match and `m[1]`… its
groups (`""` for one that took no part), `m.length` how many, `m.index` where it
starts in code points and `m.input` the string searched. Nothing matched is a match
whose `index` is -1, which is what `if (m)`, `m != null` and `m == null` ask, as
JavaScript's null does. A named group, `(?<year>\d{4})`, is `m.groups.year` where
the pattern is written out -- a checked field, so a misspelt name is a compile error
-- and `m.group("year")` anywhere, a pattern made while running included.

```dil
function firstDate(text: string) -> string {
    let m = /(?<y>\d{4})-(?<mo>\d{2})/.exec(text)
    if (m) { return m.groups.mo + "/" + m.groups.y }
    return ""
}
```

**Written out, a pattern is compiled.** rdilc parses `/[0-9]+/g`, and
`RegExp("[0-9]+", "g")` when both arguments are string literals, and writes a Rust
function that matches exactly that pattern: a `switch` over its own instructions,
characters and ranges written in. The device carries no parser for it; a bad
pattern is a compile error. The same pattern and flags written twice in a file
share one matcher.

**Built while running, a pattern needs the engine**, and the engine is opt-in:
an app built with the **`regex`** keyword — the `regex` feature — links
the parser and a small backtracking interpreter (DIL's `dil_regex_parse.cpp`,
DIL's `dil_regex_run.cpp`), in the app and in the preview, and rdilc is told so. Without
it rdilc refuses `RegExp(field.text)` and says what to add. A pattern made while
running that is not one gives a regexp whose `valid` is false and whose `error`
says why; it matches nothing, and no handler has to catch anything.

```dil fragment
Filter : Item {
    property string pattern: "b+"
    property regexp re: RegExp(pattern, "gi")      // needs REGEX
    readonly property string shown: re.valid ? "cabbage".replace(re, "_") : re.error
}
```

Both are the same backtracking machine over code points, read by the same
parser, so a literal and a pattern built while running answer alike; both are
checked against JavaScript's answers for the same patterns
(DIL's `tests/text-strings/regex-test.ps1`).

- **Syntax** is JavaScript's: characters and escapes (`\n \t \xHH \uHHHH
  \u{H…}` and escaped punctuation), `.`, classes with ranges and negation, `\d
  \w \s` and their capitals (inside classes too), `^ $ \b \B`, groups, `(?:…)`,
  named groups `(?<name>…)` and `\k<name>`, lookahead `(?=…)` `(?!…)` and
  lookbehind `(?<=…)` `(?<!…)`, `|`, `* + ? {n} {n,} {n,m}` and their lazy
  forms, back references `\1`…`\99`, and `\p{…}` `\P{…}` (below). A lookbehind
  takes any pattern, of any length: it is matched backwards, as V8 matches one,
  so `(?<=(\d+)(\d+))$` on "1053" gives `"1"` and `"053"` as JavaScript does.
- **`\p{…}`** names a Unicode 16 property, in JavaScript's exact spelling:
  a General_Category value (`\p{Lu}`, `\p{Letter}`, `\p{gc=Nd}`), a script
  (`\p{Script=Greek}`, `\p{sc=Grek}`) or its extensions (`\p{scx=Hira}`), or a
  binary property (`\p{Emoji}`, `\p{White_Space}`, `\p{Alphabetic}`…, the ones
  ECMA-262 lists). In a pattern written out it costs only the ranges it names.
  A pattern made while running takes it in an app built with **`regex_unicode`**
  in place of `regex`, which links the property tables (about 50 KB,
  `crates/rdil-text/src/tables/regex_props.rs`); with `regex` alone such a pattern is not one, and its
  `error` names the word.
- **Flags:** `g` (every match), `i` (ignore case), `m` (`^` and `$` at line
  ends), `s` (`.` matches line ends), `y` (a match must start where the search
  does; `split` ignores it, as JavaScript's does) and `u`. rdil always matches
  code points and takes `\p{…}` without `u`; what `u` changes is `i`, exactly
  as in JavaScript. Without it two characters are the same when their upper
  cases are -- unless that upper case is several characters, or ASCII from a
  character that is not, or the character is past the BMP -- so `/s/i` does not
  match `ſ`, `/k/i` not the Kelvin sign `K`, `/ß/i` not `ẞ`. With `u` they
  are compared by simple case folding, all three match, and `\w`, `\W` and `\b`
  count `ſ` and `K` as word characters.
- **`lastIndex` is JavaScript's.** Under `g` or `y`, `test` and `exec` start at
  `lastIndex` and move it past the match, or back to 0 when there is none, so a
  `while (m) { …; m = re.exec(s) }` loop walks the matches; `match` and `replace`
  with `g` start at 0 and leave it at 0, `search` leaves it as it was, and
  `matchAll` starts at it without moving it. Every copy of a regexp value shares
  one `lastIndex`, as every name of a JavaScript regexp does, and a literal is a
  new regexp each time it is evaluated, so `/\d/g.test(s)` always starts at 0.
  A binding that calls `test` or `exec` on a `g` or `y` regexp property gets a
  warning: its answer moves each time it is worked out. Reading `lastIndex` in a
  binding is not followed: the binding sees it as it was when last worked out.
- **A step budget.** A match that backtracks more than four million steps is
  given up as no match, which is what keeps `(a+)+b` on a long line of a's from
  freezing a frame.

### Grouped and attached properties

A property can be written with a dot or as a block, and both
are the same field underneath:

```dil
Rectangle {
    border.color: "#444"
    border.width: 1
}
Rectangle {
    border { color: "#444"; width: 1 }
}
Text { font.pixelSize: 14 }
```

Element kinds are capitalised, so a lower-case name before a `{` is always a
group. The flat spellings — `borderColor`, `border`, `pixelSize` — keep working.

Attached properties are the same idea with a capitalised qualifier. The set today
is `Layout.*` on a child of a `VerticalLayout`, a `HorizontalLayout` or a
`GridLayout`; on anything else it is a compile error, since it would silently do
nothing:

```dil
GridLayout {
    Rectangle { Layout.columnSpan: 2; Layout.minimumWidth: 40 }
}
```

`Layout.columnSpan`, `Layout.rowSpan`, `Layout.minimumWidth`,
`Layout.minimumHeight`, `Layout.maximumWidth` and `Layout.maximumHeight` are
another name for fields the runtime already has. Fill, preferred sizes, margins,
cells and two-axis alignment are layout work: see
[Layout.* and StackLayout](#layout-and-stacklayout).

### Globals

```dil
global Theme {
    property color accent: "#7a5af0"
    property real  radius: 10
}

Swatch : Rectangle { color: Theme.accent; radius: Theme.radius }
```

One static instance per UI, readable from any component in the file and settable
from Rust:

```rust
crate::theme::Theme::set_accent(cx, Color::new(0xFF3050F0));
```

A global's property is a constant or **bound** to other global
properties -- its own by their bare names, another global's by its name:

```dil
global Brand {
    property bool  night: false
    property color seed: "#00658f"
    property color ink: night ? Dil.lighter(seed, 1.6) : seed
}
global Derived { property color edge: Dil.darker(Brand.ink, 1.3) }
```

One that translates -- `property string hello: dTr("Hello")`, or a date written
out by name -- is bound to the language the same way, and follows a switch.
A bound one has no setter, and is worked out again when it is next read after
one of its inputs changed; nothing depends on the order the statics are set up
in, and a cycle is a compile error. Handlers set a global's plain properties as
Rust does: `Brand.night = true` is `Brand::set_night(cx, true)`, a write like any
other. Each property carries a version counter, bumped only on a real change. A component that reads one compares
that counter once a frame, in `sync()`, and dirties exactly the bindings that read
that property — so a global costs one comparison per property actually read, and a
theme change recolours every component that reads it in the same frame.

A `Connections { target: Brand; function onNightChanged() { ... } }` watches the
same counter. Written inside a block's copies (a Repeater's or an Instantiator's
delegate, a view's), each copy keeps the version it last saw and runs its own
handler as itself: the version when the copy is made, or attached again after
being parked, is no change to it.

A global property of type `string` needs a run-time initialiser, as any
`String` static does; the other types are constant-initialised.

`readonly property` is for globals: no handler in a .dil may assign it, and
the app's Rust still sets it (`App::set_theme(cx, ...)`) -- what a Rust service
publishes for the screens to read.

A global declares **signals**, and they are heard the way
a component's are:

```dil
global UI {
    signal settingsRequested()
    signal toast(string text, int severity)
}

Main : ApplicationWindow {
    property int opened: 0
    property string last: ""
    Connections {
        target: UI
        function onSettingsRequested() { opened += 1 }            // the other form
        onToast: { last = text }                                  // and the older one
    }
    Button { text: "Settings"; onClicked: UI.settingsRequested() }
}
```

Calling one -- `UI.settingsRequested()` from a handler or a function, or
`UI::settingsRequested(cx)` from Rust -- runs every live listener's handler at
once, in the order they connected; a component's `Connections` connects when it is
made and disconnects when it goes, so a listener destroyed while the signal is
being delivered is skipped rather than called. A handler runs inside a frame, so a
signal emitted between frames -- from Rust, a network callback -- is held and
delivered as the next frame starts. A binding cannot emit one. Before signals
existed a global said "this happened" with a counter property a
`Connections { onXCountChanged }` watched; that still works, and is still the way to
say "this is now true".

A global's signal reaches every listener. One that is meant for one of them --
the window showing pane 3, the page of one device -- carries who it is for, and
each handler says which it takes with `when (...)` before its body:

```dil fragment
global Fx { signal renameAsked(pane: int, name: string) }

Connections {
    target: Fx
    function onRenameAsked(pane, name) when (pane == win.pane) { rename.open(name) }
}
```

The handler runs only when the test holds; it is the body inside an `if`, so a
listener it is not for costs that one comparison. Any handler written in DIL
takes one -- `onCountChanged: when (count > 10) { warn() }` -- and the signal's
parameters are in scope in it as they are in the body.

#### Reflected globals

```dil
struct IntSetting { key: string, value: int, def: int, min: int, max: int }

global Cfg reflect {
    readonly property IntSetting stackOpenDelay: IntSetting { key: "stackOpenDelay", value: 300, def: 300, min: 0, max: 2000 }
    readonly property bool slowStacks: stackOpenDelay.value > 1000
}
```

The word `reflect` after a global's name hands Rust its property table in every
build -- the table the preview's panel edits globals through, which is otherwise
compiled only into the preview. Rust reaches it as the global's own
`reflection()`:

```rust
// a `global Cfg reflect`: its properties by name (rdil_ui::reflect::PropInfo)
for p in crate::cfg::Cfg::PROPS {
    let v = crate::cfg::Cfg::dil_prop(cx, p.name);   // a Value; a struct: its fields by name
    if let (true, Some(v)) = (p.settable, v) {         // not settable: a derived (bound) property
        crate::cfg::Cfg::dil_set_prop(cx, p.name, &v); // through set_<name>(): a real write
    }
}
```

It is for code that has to go over every property without naming each one: an
app's settings loaded from and saved to its own store, reset, exported. Each
entry's `get` and `set` go through the generated getter and setter, so a write
dirties what reads the property exactly as `set_<name>()` would; a struct, an
enum and a list arrive as `rdil_ui::Value`s with their descriptions (fields and
enum values by name). Only the globals written with `reflect` carry the table
outside the preview, and only they have `reflection()`; a plain `global X { }`
is as it was.

#### Controller globals

```dil
struct PinRef { screen: string, at: int, token: string }

global Pins controller {
    signal nameAsked(ticket: int, heading: string, initial: string)
    function unpin(pin: PinRef)
    function isPinned(screen: string, key: string) -> bool reads()
    function version() -> string reads() native { "1.0".to_string() }
}
```

The word `controller` after a global's name (with or beside `reflect`, in either
order) hands its functions written with no body to an object the app
registers. rdilc writes the interface into the header -- `PinsController`, one
pure virtual per body-less function, named and typed as the .dil declares it,
and `const` for one a binding may call (`reads(...)`) -- and the app's class
derives from it:

```rust
struct PinsApi;

impl crate::pins::PinsController for PinsApi {
    fn unpin(&self, cx: &mut Cx, pin: PinRef) { /* ... */ }
    fn is_pinned(&self, cx: &mut Cx, screen: String, key: String) -> bool { false }
}

crate::pins::Pins::set_controller(cx, Box::new(PinsApi));   // at start, before the first frame
```

It is the boundary of an app's module written as a class: state as members
rather than file statics, and a `rdil_test` can register a fake to see what a
screen asks of it (tests/lang-global-controller). A function with a
`native { }` body keeps it, and the global's properties and signals are as
any global's: Rust still sets `Pins::set_<prop>(cx, v)` and emits
`Pins::nameAsked(cx, ...)`. A call while no controller is registered does
nothing -- a function with a result answers its type's default -- and says so
once in the log. `Pins::set_controller(cx, nullptr)` takes it away again.
Since the interface's methods and parameters carry the .dil's names, a
body-less function or a parameter named with a C++ keyword (`delete`, `new`,
`default`, ...) is an error, as is a property named `controller` (the
global's `controller()` is its accessor).

#### Globals over Rust functions

```dil fragment
global Jobs native "crate::jobs"
{
    function cancel(id: int)
    function isRunning(id: int) -> bool reads()
    function resume(id: int) native "crate::jobs::resume_cut"     // another name
    function label(id: int) -> string native { format!("{}...", crate::jobs::title(cx, id)) }
}
```

```rust
pub mod jobs {
    use rdil_ui::Cx;
    pub fn cancel(cx: &mut Cx, id: i32) { /* ... */ }
    pub fn is_running(cx: &mut Cx, id: i32) -> bool { false }
    pub fn resume_cut(cx: &mut Cx, id: i32) { /* ... */ }
}
```

`native "crate::jobs"` after a global's name says where its functions written
with no body are: each is one direct call of the app's Rust function of the
same name there, in snake case as Rust writes one, with the context and the
function's parameters in order -- `Jobs.isRunning(7)` is
`crate::jobs::is_running(cx, 7)`. Nothing sits between: no trait, no object to
register, no `Rc` cloned for the call. The app's function takes `&mut Cx`
first, as a controller's method does, whether or not a binding may call it, and
its parameters as the .dil types them (a `string` is a `String`); rustc checks
the two signatures against each other.

The text names a module, or a type whose associated functions they are. With a
placeholder in it, it is a pattern:

| written | `nextName()` calls |
|---|---|
| `native "crate::jobs"` | `crate::jobs::next_name(cx)` |
| `native "crate::bridge::JobsApi"` | `crate::bridge::JobsApi::next_name(cx)` |
| `native "crate::store().{snake}"` | `crate::store().next_name(cx)` -- a method of what a function answers |
| `native "crate::jobs::{name}"` | `crate::jobs::nextName(cx)` -- the name as the .dil writes it |

A global's function may name its own -- `function resume(id: int) native
"crate::jobs::resume_cut"`, the callee as written -- and one with a
`native { }` body keeps it. (A component's function takes a `native { }` body:
its Rust is a method of the component's view, not one call.) A `setX` is
`set_x` here; the `dil_p_` a controller's trait puts before it is the trait's
own.

Against `controller`: a controller is an object, so a test can register a fake
and a call with none registered does nothing; this is a call the linker
resolves, with nothing to register. A global is one or the other.

**State the Rust holds.** A property written with `read` is what the app's
getter answers:

```dil fragment
global Sync native "crate::sync"
{
    property bool   running read                 // crate::sync::running(cx)
    property int    total read                   // crate::sync::total(cx)
    property string lastError read               // crate::sync::last_error(cx)
    property int    volume read write            // ...and crate::sync::set_volume(cx, v) on `Sync.volume = v`
    property int    queued read "core::queue::state().queued"     // any Rust expression, a field too
}
```

```rust
Sync::refresh(cx);        // at start, and whenever the state changed: reads them again
```

`refresh(cx)` calls each getter and gives the answer to the property's setter,
which is the compare-and-mark a hand-written `Sync::set_running(cx, ...)` did:
a property whose value did not change moves nothing. It takes the place of a
bridge function that copied a state struct into a global field by field -- and
of the mistake of adding a field to one and not the other.

A getter is the app's function of the property's name, in snake case, given
the context, as every function a global calls is. `read name` names it (the
pattern is applied); a quoted one is the Rust expression read, as written --
a call, or a field of a state struct, with `cx` the context in it. That is
the form for a core crate's functions, which take no context
(`read "app_core::sync::running()"`). A number is cast to the property's type,
so an `i64` or a `usize` behind an `int` needs no wrapper, and text is made a
`String` of (a `&str` or a `String` alike). Without `write` nothing in a `.dil`
may assign the property; with it an assignment calls the setter -- `set_volume`,
or the one `write name` names -- with the context and the value, and the
property becomes what the getter then answers, so a setter that clamps is
followed. A `read` property takes no value, `bind` or `persist` of its own.

(DIL's `signal finished(ok: bool) native` connects a global's signal to a
static `dil::Signal` of the app's C++. Rust has no such static to connect to:
the app's Rust emits the global's signal itself, `Sync::finished(cx, true)`,
from another thread in a posted closure. rdilc says so where `native` is
written after a signal.)

#### Keyed reactive reads

```dil
native {
pub struct Ctrl;
impl Ctrl { pub fn param_value(&self, _id: i32) -> f64 { 0.0 } }
pub static CTRL: Ctrl = Ctrl; // the app's engine
}

global Synth {
    signal paramChanged(id: int)

    function paramValue(id: int) -> real reads(key id) notify paramChanged native {
        CTRL.param_value(id)
    }
}

Readout : Text { text: "" + Synth.paramValue(3) }   // re-read only when paramChanged(3) fires
```

A signal that carries an id and a function that answers "what is it now,
given the id" is a common shape for a global wrapping something with many
independent values by key -- a synthesizer's parameters, a device's sensors
-- where a plain `reads(...)` property list cannot say which ones a
particular binding cares about. `reads(key id) notify paramChanged`, in
place of a plain reads list, says exactly that: **this** call depends on
`paramChanged` firing with the **same value** this call passed for `id`, not
on every firing of it. A `Knob` bound to parameter 5 is untouched by
parameter 9 changing; a hundred knobs on screen cost a hundred key
comparisons a frame, not a hundred full recomputes on every parameter write
a re-evaluate-on-any-notify would cost.

The signal takes exactly one parameter, the same type as the function's `key`
one; calling it (`Synth.paramChanged(5)`, from a handler or Rust) is what
moves a binding that reads `paramValue(5)` -- no call, no move, however many
other ids fire. A `reads(key ...)` function may only be called from a
component's binding (as any `reads(...)` one may), and takes no other
listed reads: the key/notify pair is its whole dependency, not an addition to
a plain list. First user: an app's `SynthController` (F4), replacing
a `Connections { onParamChanged: syncDial() }` + manual re-read every
parameter control there wrote by hand.

### Expressions

`+ - * / %`, `== != < > <= >=`, `&& || !`, `?:`, parentheses, property references,
function calls, and string interpolation with `{ }`; `|`, `^`, `&`, `~`, `<<`,
`>>` and `>>>` are JavaScript's bitwise operators on whole numbers, with its
precedence -- flag constants such as `Popup.CloseOnEscape | Popup.CloseOnPressOutside`,
or `(flags & mask) != 0`, on 32-bit values as JavaScript's are, so `0x80000000`
is -2147483648 to them, and a shift count is taken modulo 32. `>>>` is unsigned:
shifted by a constant 1 to 31 its answer always fits and is an `int`; by
anything else it is a `real`, since `-1 >>> 0` is 4294967295. `|=`, `&=`, `^=`,
`<<=`, `>>=` and `>>>=` assign, as `+=` does -- and `0x` hexadecimal literals are ints. `1e3` and
`2.5e-2` are numbers too. A whole number an `int` cannot hold, past
2147483647, is a `real`, and an error where an `int` is wanted. Division always produces a
real, so `1 / 2` is `0.5`. `%` is the remainder, with the sign of its left side;
it is an `int` when both sides are, and an int taken modulo 0 is 0. A `%` glued
to a number with nothing after it, as in `50%` or `50% - 40`, is a percentage;
`10%3`, like `10 % 3`, is a remainder.

An `int` widens to a `real` wherever one is wanted. A `real` given to an `int` --
assigned, passed to a function of the file, returned, or the value of a `let`
declared `int` -- is cut toward zero (`property int a: 3.7` is
3). An index, and the int a builtin takes (`xs[i]`, `s.charAt(i)`,
`xs.removeAt(i)`), is not converted: a real there is an error, so convert it
with `Math.floor`, `Math.ceil`, `Math.round` (halves round up, as in JavaScript)
or `Math.trunc`, each of which returns an `int` (a value past what an int holds
stops at the nearest end).

`+` also joins strings, writing the side that is not a string out as
interpolation would; interpolation is often the clearer of the two:

```dil fragment
text: "{count} of {total}"            // the same as count + " of " + total
```

### Lengths and units

A bare number is **dp** and scales with display density. A `px` suffix means
device pixels exactly, for hairlines that must not thicken. `sp` is dp
times the system font-size setting, for text: see "The platform". `%` glued to a
number is a fraction of the available extent, and is only allowed in `width:`
and `height:`.

A device pixel is not always a pixel of what is being drawn into: in the desktop
preview the surface is a window showing the device at some zoom. `Ctx::px`
is how many surface pixels one device pixel is — 1 on a device, the zoom in the
preview — so `1px` stays one pixel of the *device* wherever it is drawn.

A length expression is evaluated in dp and multiplied by the scale exactly once,
so `spacing: gap * 2` means what it looks like. A `px` literal is divided by the
scale inside that expression so it survives the multiplication intact, and
multiplied by `c.px` so that what survives is device pixels.

```dil fragment
height: 40          // 120 device px at 3x
height: 1px         // one device pixel, always
width:  50%         // half of what the parent offered
width:  100% - 40   // all of it, less 40dp
```

`width:`/`height:` compile to `fraction × available + offset`. The expression
must be linear in its percentages: they may be added, subtracted, negated, and
multiplied or divided by an ordinary value — but not multiplied together, divided
by, or used in a condition. That rule is what makes the split exact: the offset
is the expression with every percentage read as 0.

```dil fragment
width: (100% - 32) / 2      // fraction 0.5, offset -16dp
width: wide ? 100% : 50%    // the fraction varies; recomputed when `wide` does
width: 50% * 50%            // error: not a length
```

### Elements

| | |
|---|---|
| `Item` | `clip`, and children placed where each says |
| `Rectangle` | `color`, `radius`, `border`, `borderColor`, `clip`, and children placed as in an Item |
| `Text` | `text`, `color` (black unless written,), `pixelSize`, `wrap`, `horizontalAlignment`, `verticalAlignment` (where its lines sit in a taller box) |
| `Image` | `source`, `decode`, `fillMode`, `sourceSize`, `sourceClipRect` (only that part of the picture, in its pixels, as if it were all of it), `mirror`, `mirrorVertically`, `tint`, `asynchronous`, `smooth`, `mipmap`; see [Pictures](#pictures) |
| `BorderImage` | a picture drawn as nine pieces, so its corners keep their shape at any size |
| `AnimatedImage` | a GIF, played |
| `Shape` | one or more `ShapePath`s, filled and stroked; see [Shapes](#shapes) |
| `Canvas` | a picture built by rdil code in `onPaint`, imperatively (Context2D); see [Canvas](#canvas) |
| `RectangularShadow` | a rounded rectangle's box shadow, worked out per pixel; see [Layers and effects](#layers-and-effects) |
| `ShaderEffect` | a fragment shader over the element it is written in; see [Layers and effects](#layers-and-effects) |
| `VerticalLayout`, or `ColumnLayout` | `spacing`, `padding`, `clip`, a background, and children |
| `HorizontalLayout`, or `RowLayout` | `spacing`, `padding`, `clip`, a background, and children |
| `GridLayout` | `columns`, `spacing`, `columnSpacing` (the same as `spacing`), `rowSpacing`, `uniformCellSizes` (every column as wide as the others and every row as tall), `padding`, `clip`, a background, and children |
| `StackLayout` | `currentIndex`, `clip`, a background, and children, one shown at a time |
| `ScrollView` | `orientation`, `padding`, `interactive`, `friction`, a background, and exactly one child; see [Flickable](#flickable) |
| `Flickable` | `contentWidth`, `contentHeight`, `boundsBehavior`, `flickableDirection`, `flickDeceleration`, `maximumFlickVelocity`, `interactive`, `clip`, a background, and children placed as in an Item |
| `MouseArea`, `DropArea` | Items that take pointers; see [MouseArea](#mousearea) and [Drag and drop](#drag-and-drop) |
| `MultiPointTouchArea` | an Item that takes every pointer inside it at once, up to `maximumTouchPoints`; see [MultiPointTouchArea](#multipointtoucharea) |
| `FocusScope` | an Item that is its own focus scope; see [Keyboard and focus](#keyboard-and-focus) |
| `Shortcut` | `sequence`, `sequences`, `enabled`, `autoRepeat`, `onActivated` and `onActivatedAmbiguously`; it takes no room |
| `TextInput`, `TextEdit` | a line of editable text, and any number of lines; see [Text editing](#text-editing) |
| `Row`, `Column` | `spacing`, `padding` and `leftPadding`, `rightPadding`, `topPadding`, `bottomPadding`, `layoutDirection` (a Row's), `clip`, a background, and children at their own sizes |
| `Repeater` | `model` and `delegate`: a repeated block written as an element; see [Models](#models) |
| `Instantiator` | `model`, `delegate` and `active`: copies that are nobody's children; see [Instantiator](#instantiator) |
| `Loader` | `sourceComponent`, `active`, `status`, `onLoaded`; see [Loader](#loader) |
| `Component` | an element written once and made where its id is used; see [Component](#component) |
| `ListModel`, `ListElement` | rows written in the .dil, and changed by handlers; see [ListModel](#listmodel) |
| `Flow` | what a Row takes, and `flow` |
| `Grid` | what a Row takes, and `columns`, `rows`, `rowSpacing`, `columnSpacing`, `flow`, `horizontalItemAlignment`, `verticalItemAlignment` |

Every element also has `width`, `height`, `minWidth`, `maxWidth`, `minHeight`,
`maxHeight`, `stretch`, `alignment`, `visible`, `columnSpan`, `rowSpan`, `x`,
`y`, `z`, `implicitWidth`, `implicitHeight`, `enabled`, `layer.*` and `onClicked`; see
[Pointer input](#pointer-input) for the last two. And every one is an item that
can have focus: `focus`, `activeFocus`, `activeFocusOnTab`, `forceActiveFocus()`,
`Keys.*` and `KeyNavigation.*`, in [Keyboard and focus](#keyboard-and-focus).

"A background" means the four a `Rectangle` has — `color`, `radius`, `border`
and `borderColor` — painted behind the children and outside the clip, so a
border is not shaved by the box it draws. They are the same runtime fields, on a
shared `Panel` (`crates/rdil-ui/src/container.rs`) base; a container given no colour paints nothing, so this
costs a container that does not want one a single test. A Rectangle holds
children too.

`width`/`height` accept a length, a percentage, arithmetic mixing the two,
`content` (shrink-wrap) or `fill`. `alignment` is one of `"start"`, `"center"`,
`"end"`, `"stretch"`, or the constant for the axis (`Dil.AlignRight`,
`Dil.AlignVCenter`), written literally, and applies on the **cross** axis — on a
child of a `HorizontalLayout` it places the child vertically. `stretch` shares
out whatever main-axis space is left after everything has been measured.

**Enums through a component.** An enum written out is read by rdilc and costs
nothing at run time, and that is what a screen usually writes. One that is not
-- `echoMode: control.echoMode`, `alignment: wide ? "end" : "center"` -- is
worked out while running instead: the value is the name, as a string, and the
generated file carries a small mapping from the names to the values, which only
holds the enums that file actually works one out for. It is what lets a control
pass an enum through, since a component has no enum of its own to carry one in:

```dil
Secret : Item {
    id: control
    property string echoMode: "Normal"        // "Password", "NoEcho", ...
    TextInput { id: field; echoMode: control.echoMode }
}
```

The name may be written with its scope or without (`"TextInput.Password"` and
`"Password"` are the same), a name the mapping does not know leaves the
property at its default, and a name written out that rdilc does not know is
still an error. The enums this works for are the ones that are one name for one
value; the rest are listed under **Known limits**.

**GridLayout** places children row-major. Columns start at their content width;
leftover width goes to columns holding a child with `stretch`, or is shared
evenly when none do, so a grid spans its width by default. `columnSpan` and
`rowSpan` apply to a grid's children and are ignored everywhere else.

`tint` draws the picture multiplied by a colour, which is what makes an icon
take the colour of the label beside it; a fully transparent tint -- the default
-- leaves the picture's own colours alone. (An [SVG](#vector-icons-svg) has its
colours replaced rather than multiplied.)

**Image** draws a picture into the box layout gives it. Its natural size is its
pixel size read as dp — a 240×80 PNG is 240×80 dp — so it covers the same
fraction of every screen and a denser display simply draws it into
proportionally more physical pixels. Give it a `width` or a `height` to scale
it, and `fillMode` to say how the picture meets that box. Bear in mind that
`alignment` defaults to `"stretch"`, so an Image in a row fills the row's height
unless told otherwise. [Pictures](#pictures) has the rest: the fill modes, the
formats rdil decodes, decoding on a worker, nine-slice and animation.

`source` is a path relative to the .dil that names it:

```dil fragment
Logos : Column {
    property bool on: false
    Image { source: "images/logo.png" }                      // read at build time
    Image { source: on ? "images/on.png" : "images/off.png" } // read while running
}
```

A **literal** source is resolved by rdilc, which reads the file, decodes it, and
puts it in the binary — either the pixels or the PNG itself, whichever is the
better trade. It embeds pixels when they are small in absolute terms (under 4 KB)
or no more than twice the size of the file, and otherwise embeds the file and
decodes it once, the first time the Image is measured. rdilc says which it chose
per picture, and `decode: "build"` or `decode: "load"` forces either:

```
ui/main_screen.dil: images/logo.png  240x80  pixels 76800 / file 2026 -> file embedded, decoded when first measured
ui/main_screen.dil: images/chevron.png  24x24  pixels 2304 / file 192 -> pixels embedded
```

Decoding waits for the first measure rather than happening where `source` is
assigned, because a screen writes its properties in the order the file writes
them: `sourceSize` after `source` would otherwise arrive once the picture had
already been decoded at its full size.

Anything **not** a literal is a path worked out while running and read through
the platform: `assets/<path>` inside the APK on Android, the directory of the
.dil in the preview. rdilc lists every literal picture in `<name>.dil.assets`
beside the generated code and the build packs those; a picture only a run-time
source can name has to be packed because someone said so, which is what
`assets` in `[package.metadata.rdil]` is for. Rust can also hand an Image encoded bytes
it got from anywhere, with `set_png()`.

The decoders are rdil's own — PNG, JPEG and GIF, a translation unit each — and
are set out under [Pictures](#pictures). They are written rather than pulled in
because the same bytes have to decode to the same pixels in three places: rdilc on
the build machine, the app on the phone, the preview on Windows. Anything they
cannot read is refused by name. WebP, AVIF and HEIC are opt-in, one feature each (see
[More formats: WebP, AVIF, HEIC](#more-formats-webp-avif-heic)); without the feature a
file of that kind is refused naming the feature it needs. A source that fails to load draws nothing,
measures to nothing, and says why once in logcat or on the preview's console.

`crates/rdil-net/src/image.rs` is the only translation unit in rdil that calls OpenGL, and both
it and the decoder are their own; a screen with no picture in it links neither.
Textures are shared between Images naming the same source and are never freed.
When the graphics context goes away — on Android, every rotation — the host
calls `rdil_render::font::graphics_lost()` and each Image uploads again the next time it is
drawn.

**ScrollView** clips its one child and scrolls it with drag and flick inertia; it
is a [Flickable](#flickable).
`orientation` is `"vertical"` (the default) or `"horizontal"`. A ScrollView takes
no main-axis space of its own — on its own it wants zero height — so give it
`stretch`, a `height` or a `minHeight`, or it collapses.

### Item, x, y and z

An `Item` holds children and puts each one where it says, at its own size:

```dil
Card : Item {
    Rectangle {
        id: card
        width: 280
        height: 72
        color: "#1d1d26"
        radius: 12

        Text { x: 16; y: 14; text: "A card" }
        Rectangle { x: card.width - 16; y: -8; width: 24; height: 24; radius: 12 }
    }
}
```

A `Rectangle` does the same, painted over its fill: a Rectangle is an
Item that draws. An Item paints nothing and takes no colour. Neither clips its
children unless given `clip: true`, so the badge above sits over the card's
corner. A layout does clip by default, so a child reaching past a layout's edge
needs `clip: false` on that layout as well.

- **`x` and `y`** are dp from the parent's top-left, unless the element is
  anchored on that axis (see [Anchors](#anchors)). They place a child of an
  Item or a Rectangle. Inside a layout, which places its children itself, writing
  one is a compile error, and so is writing one on a component's root, which is
  placed wherever the component is used. Read back, `x` and `y` are still the
  resolved position, whatever put the element there.
- **`z`** orders painting and taps among siblings: higher is on top, and equal z
  keeps the order written. It works in every container, and changing it repaints
  without laying anything out.
- **Size.** A child keeps the size it was given even when that is larger than
  the Item holding it; its percentages and `fill` are of the Item's size. An
  Item or a Rectangle holding something is as tall as its children
  reach -- the furthest bottom edge of any of them, from its own top -- and fills
  its width, as every container does; `width: content` makes it as wide as they
  reach. An Item with nothing inside is 0 x 0. `implicitWidth: 120`
  replaces what the content measures to, so `width: content` takes it and reading
  `implicitWidth` returns it.
- **A component with no base is an Item:** `Badge { }` is `Badge : Item { }`.
- **An instance** can be given only what places it and sizes it -- `x`, `width`,
  `stretch` and the rest of what every element has, and `Layout.*`. How it draws
  is its component's business: give the component a property for it.

The layouts take `layoutDirection` too, as the positioners do; see
[Mirroring and right to left](#mirroring-and-right-to-left).

`ColumnLayout` and `RowLayout` are other names for `VerticalLayout` and
`HorizontalLayout`, and are exactly those; a message about one uses the name it
was written with.

### Opacity and transforms

Every element takes `opacity`, `rotation`, `scale`, `transformOrigin` and a
`transform` list. None of them is geometry: an element keeps the frame layout
gave it, and these change what comes out of the draw list and where a pointer
has to be to be on it. **Nothing here ever runs the box model again**, which is
what lets one of them change every frame for nothing.

```dil
Cards : Column {
    id: root
    property int  turns: 0
    property bool faded: false
    property bool grown: false

    Rectangle {
        width: 120
        height: 80
        color: "#e0533a"
        rotation: 30                     // clockwise degrees
        transformOrigin: Item.Center     // the default
        onClicked: { root.turns = root.turns + 1 }
    }

    Rectangle {
        height: 80
        opacity: faded ? 0.25 : 1        // multiplies down the tree
        scale: grown ? 1.35 : 1
        animate opacity, scale { duration: 400ms; easing: ease-in-out }
    }
}
```

- **`opacity`** is 0 to 1 and multiplies down the tree. It is
  applied to each vertex, so two overlapping children of a half-transparent
  element show through each other -- as without `layer.enabled`, exactly. With
  `layer.enabled: true` it applies to the group instead; see
  [Layers and effects](#layers-and-effects).
  `opacity: 0` also takes the element and everything in it out of hit testing.
- **`rotation`** is clockwise degrees and **`scale`** a factor, both about
  **`transformOrigin`**: `Item.TopLeft`, `Item.Top`, `Item.TopRight`,
  `Item.Left`, `Item.Center` (the default), `Item.Right`, `Item.BottomLeft`,
  `Item.Bottom` or `Item.BottomRight`, or the same words as lower-case strings.
  The origin is written literally, like every other enum.
- **`transform`** takes a `Rotation`, a `Scale`, a `Translate` or a
  `Matrix4x4`, or a list of them:

```dil
Rectangle {
    transform: [
        Rotation { angle: 15; origin.x: 35; origin.y: 20 },
        Translate { x: 30 }
    ]
}
```

  The entries apply in the order written: the **first** acts on a point first
  and each later one on top of it, so the `Translate` above moves the turned
  item along the parent's axes rather than along the turned ones. That is
  In that order too.
 `Rotation` takes `angle` and `origin.x` / `origin.y`, `Scale`
  takes `xScale`, `yScale` and the same origin, and `Translate` takes `x` and
  `y`. Each is an object of its own, so any of their properties can be a
  binding, be animated, and is in dp like every other length. `scale` and
  `rotation` act on a point before the list does.


**Out of the plane.** A `Rotation` about another axis -- `axis { x: 0; y: 1;
z: 0 }` or `axis: Dil.vector3d(0, 1, 0)` -- turns the element in perspective, as
a perspective does (from 1024 dp away), and `transform: Matrix4x4 { matrix:
Dil.matrix4x4(...) }` applies a matrix as given, its z dropped:

```dil fragment
Rectangle {
    width: 110; height: 80
    transform: Rotation { origin.x: 55; origin.y: 40; axis { x: 0; y: 1; z: 0 } angle: flip.angle }
}
```

Such an element is drawn flat into a layer, children and all, and the layer is
drawn back through the projection as a grid of small cells -- a flip card, a
page turned towards the viewer.

**Taps follow what is drawn.** A pointer is brought back through an element's
transform before it is asked whether it is on it -- through the projection, in
perspective -- so a tap inside a rotated card's drawn shape hits it and one
inside its un-rotated rectangle but outside the drawn shape does not.

**Clipping under a rotation is the bounding box, unless there is a layer.** A
scissor rectangle cannot be turned, so `clip: true` on a rotated element clips to
the axis-aligned box around the rotated rectangle: nothing outside it is ever
shown, and the corners leak. Add `layer.enabled: true` and the element is drawn
upright into a texture, clipped exactly there, and the texture is what gets
turned -- so the clip follows the turned edges.

**What is not transformed yet:** a drag's delta and a DropArea's reach are still
in screen coordinates, so dragging inside a rotated element moves along the
screen's axes rather than the element's.

### Rectangles: gradients, corners and sides

A `Rectangle` -- and anything else that paints a box, which is every Item, every
layout and every positioner -- takes a gradient, a radius per corner and a
width per side.

```dil fragment
Rectangle {
    radius: 10
    gradient: Gradient {
        angle: 115                 // degrees clockwise from top-to-bottom
        GradientStop { position: 0;    color: "#7a5af0" }
        GradientStop { position: 0.55; color: "#2bd6c0" }
        GradientStop { position: 1;    color: "#f0c05a" }
    }
}

Rectangle {
    topLeftRadius: 24
    bottomRightRadius: 24        // radius.topRight: 0 is the same property
}

Rectangle {
    borderColor: "#f05a7a"
    border.left: 6
    border.top: 1
    border.bottom: 3             // no border.right: that side has none
}
```

- **`gradient`** takes a `Gradient` holding up to sixteen `GradientStop`s, each
  with a `position` from 0 to 1 and a `color`. `angle` is degrees clockwise from
  top-to-bottom, so 0 runs down, 90 runs to the right and 180 runs up;
  `orientation: Gradient.Vertical` and `Gradient.Horizontal` are 0 and 90.
  Stops are taken in the order of their positions, whatever
  order they are written in; two at one position stay in the order written,
  which is how a hard edge is drawn (putting the later one first there
  turns `0.5 red, 0.5 blue` into two fades). A gradient paints instead of
  `color`. Each stop is an object of its own, so its colour and
  its position can be bound and animated.

  It is exact rather than approximate: the shape is cut into a band per pair of
  stops and each band filled with colours that vary linearly across it, which is
  what barycentric interpolation reproduces exactly. The whole shape gets one
  anti-aliased edge, so no seam shows where two bands meet.

- **A radius per corner** -- `topLeftRadius`, `topRightRadius`,
  `bottomRightRadius`, `bottomLeftRadius`, or the same four under `radius.` --
  overrides `radius` for that corner. Each is held to half the shorter side on
  its own, as it is held (CSS's rule shrinks all four by a common factor).

- **`border.pixelAligned`** (true unless written,) draws the border a
  whole number of device pixels wide: a width of 0.5 is one pixel, and one
  under half a pixel draws no border. Written false, a fractional width is
  drawn as it is, its edge anti-aliased.

- **A width per side** -- `border.left`, `border.top`, `border.right`,
  `border.bottom` -- overrides `border.width` for that side. It is drawn as four
  bars, so it cannot follow a curve: rdilc refuses a per-side width on a rectangle
  with a rounded corner rather than letting it look wrong.

### Fonts, wrapping and elision

`Text` takes a family, a weight and a slant, a wrap rule, a line limit, a line
height and what to do with what does not fit.

```dil
Text {
    text: "a paragraph long enough to need three lines at this width"
    font.family: "serif"          // or "sans-serif", "monospace", or a real name
    font.weight: Font.Bold        // or a number from 1 to 1000; font.bold: true
    font.italic: true
    pixelSize: 15                 // font.pixelSize is the same property

    wrapMode: Text.WordWrap       // NoWrap, WordWrap, WrapAnywhere, Wrap
    maximumLineCount: 2
    elide: Text.ElideRight        // ElideNone, ElideLeft, ElideMiddle, ElideRight;
                                  // DIL's own: ElideMiddleStart, ElideMiddleEnd (the … a
                                  // quarter / three quarters along)
    lineHeight: 1.25              // a multiple; with Text.FixedHeight, dp
    lineHeightMode: Text.ProportionalHeight
    font.capitalization: Font.AllUppercase   // MixedCase, AllUppercase, AllLowercase, Capitalize
}
```

- **The family** is looked up in a registry the host fills. On Android that is
  `/system/fonts`, by the naming convention it uses: `"serif"` is `NotoSerif`,
  `"monospace"` is `RobotoMono` or `DroidSansMono`, `"sans-serif"` is the phone's
  UI face, and a real family name is taken as written. The lookup happens once
  per family, weight and slant, and the answer -- a miss included -- is kept.
- **A weight or a slant with no face of its own is made up**: the glyph is
  thickened, or sheared about its baseline. A phone that ships one Roboto file
  covering every weight, which is now usual, gets a synthetic bold; a family
  with four real files -- NotoSerif has Regular, Bold, Italic and BoldItalic --
  uses them. Thickening widens a glyph, so it is part of the measurement too.
- **`font.capitalization`** shows the text in another case and measures it that way;
  `text` keeps what was written, so reading it back or translating it is
  unaffected. It maps ASCII, Latin, Greek and Cyrillic as `toUpperCase` does.
  `Capitalize` puts the first letter of each word in capitals and leaves the rest.
  `Font.SmallCaps` draws a lowercase letter as a small capital: the face's own
  (OpenType `smcp`) in an app built with shaping, when the face has them, and
  otherwise its capital at 70% of the size on the same baseline
  synthesises them. Markup (`textFormat: Text.RichText`) is shown as written. A
  `Label` takes the name as a string: `font.capitalization: "AllUppercase"`.
- **`font.letterSpacing`** and **`font.wordSpacing`** are in dp: added after
  every character, and after every space too. A `TextInput` and a `TextEdit`
  take them, and `Font.SmallCaps`, as well.
- **`horizontalAlignment: Text.AlignJustify`** (a `Text`'s or a `TextEdit`'s)
  widens the spaces of every line that wraps until it fills the box; a
  paragraph's last line keeps to its own direction.
- **`fontSizeMode`** is `Text.HorizontalFit`, `Text.VerticalFit` or
  `Text.Fit` draws the text at the largest whole dp size, from `font.pixelSize`
  down to `minimumPixelSize` (12 unless written), at which it fits the box --
  wrapped as it wraps, and with no line past `maximumLineCount`. Its implicit size
  stays its own size's. `minimumPointSize` is taken and means
  nothing: a rdil font is never given in points.
- **`style`** : `Text.Outline` draws the glyphs again in `styleColor`
  around the text (about half a dp each way, never under a device pixel) before
  the text itself -- what keeps a label legible over a picture without knowing
  the picture -- and `Text.Raised` and `Text.Sunken` draw them once below or
  above. `styleColor` is black unless given. Paint only: nothing is
  measured differently. Worked out while running it takes the name as a string,
  `style: outlined ? "Outline" : "Normal"`.
- **`renderType: Text.DilRendering`**, written out, draws the text from
  *distance-field* glyphs, as DilRendering does: one picture of each
  glyph at 48 px holding how far every texel is from the outline, turned into
  coverage a device pixel wide by a shader (`crates/rdil-render/src/truetype/sdf.rs`), so
  the text stays sharp under any `scale`, rotation or zoom where the ordinary
  glyphs -- rasterised at the size the text is laid out at -- are stretched and
  blur. It measures and lays out exactly as before. Left out, or
  `Text.NativeRendering` or `Text.CurveRendering`, a Text draws the ordinary
  glyphs, which are the sharper at the size they are drawn at: the usual default elsewhere is
  not followed, so nothing changes look unless it asks. A synthetic bold moves
  the outline out instead of smearing; colour glyphs and shaped (complex) lines
  are the ordinary ones. Only a Text that writes it links the glyphs, the
  shader and stb_truetype's distance-field code.
- **`wrap: true`** is still there and means `Text.WordWrap`.
- **A wrapping Text is as tall as its lines.** In a layout, `width: fill` with
  `wrapMode: Text.WordWrap` measures to the height of the wrapped lines at the width
  the layout gave it, so what is under it sits under its last line. A binding that
  reads its `implicitHeight` is read one layout pass later than one that reads a
  fixed size, which costs the component one more pass.
- **`lineCount`** and **`truncated`** read back what the last layout came to.
- **Kerning** is on: a pair the face lists ("To", "AV", "P.") is set
  closer, in measuring, wrapping, eliding, drawing and hit-testing alike, and
  in a `TextInput`'s or `TextEdit`'s caret and wrapping. The pairs come from
  the face's GPOS, or from its older `kern` table when GPOS has none (Open
  Sans). Two neighbours are kerned when one face and size draw both; nothing
  is kerned across a line break, a soft hyphen, an ellipsis or a change of
  face. `font::set_kerning(false)`, before any text is measured, measures and
  draws Text, the editors and documents as rdil did before it kerned (`PathText`,
  which always kerned, still does).
- **Em sizes.** By default `fontSize` and `pixelSize` are the height of the line;
  a style that wants the other meaning, the em, calls `rdil_render::font::set_em_sizes(true)` --
  `material2` does -- and the line is then the face's ascent plus descent.
- **Glyph rasteriser (Windows).** Glyphs are stb_truetype's by default: unhinted,
  2x horizontal oversampling, so smooth but a little soft beside the system's own
  text. `rdil_render::font::set_raster(Raster::DWrite)` has DirectWrite draw them instead
  (GDI-classic hinting, greyscale, each glyph on whole device pixels), and
  `Raster::DWriteClearType` adds ClearType's subpixels (Direct3D 11's dual-source
  blend, `Variant::LcdText`; greyscale under another backend, a scale or a
  rotation; meant for opaque backgrounds). Widths and positions do not change,
  only the ink; the atlas is wiped on a change, so call `cx.tree.repaint_all()` after
  one made while windows are up. dwrite.dll is loaded only when asked
  (`crates/rdil-render/src/font/dwrite.rs`); Files has it as Settings > Appearance >
  Text rendering.
- **Glyph smoothing (Windows, DirectWrite).** DirectWrite's GDI-classic mode
  smooths only across: up and down, each pixel row is either in or out. That is
  right for a hinted text face, whose hints put every stem on whole pixels. A
  face with no hinting has nothing to fit with, so each horizontal edge is just
  rounded to a row, and strokes of one width come out one row thick here and two
  there. Segoe Fluent Icons (`SegoeIcons.ttf`) is such a face: its bar glyphs drew
  a menu icon whose three lines were not the same weight. In DIL,
  `dil_app(... GLYPH_SMOOTHING UNHINTED|GASP)` has the chosen faces drawn with `NATURAL_SYMMETRIC` and no grid
  fitting, smoothed both ways:

  | mode | which faces leave GDI-classic |
  | --- | --- |
  | `Classic` (no keyword, the default) | none |
  | `Unhinted` (`GLYPH_SMOOTHING UNHINTED`) | TrueType faces with no `fpgm`, `prep` or `cvt` table: icon fonts mostly. Hinted text faces are untouched. A CFF face (`.otf`) carries its hints in its outlines and is never counted as unhinted. |
  | `Gasp` (`GLYPH_SMOOTHING GASP`) | those, and any face at the sizes its `gasp` table sets the symmetric-smoothing flag (8) for, as Windows' own text follows it. Segoe UI asks for it above 19 px, so large text turns softer too. |

  Widths and positions do not change, only the ink, and a change wipes the atlas.
  It applies under `Raster::DWrite` and `Raster::DWriteClearType` only; stb's
  glyphs are not touched. DIL's `tools/font-tables/font_tables.py <font>` prints whether
  a font has hinting and what its `gasp` table asks for.

- **Padding.** `padding`, `leftPadding`, `rightPadding`, `topPadding` and
  `bottomPadding` are room inside the box, round the text. They add to what
  the text measures to, the text wraps and elides in the box less them, and the
  lines are drawn inset by them.

**Fonts the app ships** are listed in its build, to carry
them, and registered before the first frame -- on the phone and in the preview
alike -- under the family, weight and slant each file gives (its typographic
family, its OS/2 weight class and italic bit):

```toml
[package.metadata.rdil]
fonts = [
    "ui/fonts/opensans.ttf",              # a file, or a folder of them
    "ui/fonts/fa-solid-900.otf=fa-solid", # under a family the file does not name
]
```

A font only one platform's build is to have goes in the build script instead, in
`rdilc::build::Options { fonts, .. }`, written the same way:

```rust
let windows = std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows");
let fonts = if windows { vec![] } else { vec!["ui/fonts/icons.ttf=Icons".to_string()] };
```

(The preview reads the metadata alone.)

Each is packed uncompressed as `assets/fonts/<file name>` and read in place from
the APK, never inflated or copied. A screen names one by family with no FontLoader,
and so can Rust before `run()`:

```rust
// main.rs -- the app font set to Open Sans 17
fn main() -> std::process::ExitCode {
    dil_start(|app| {
        rdil_render::font::set_app_font("Open Sans", 17.0);   // dp
        app.run::<main::Main>()
    })
}
```

**An icon font can be cut down** with `GLYPHS` after it. At build time
`rdilc --subset-font` keeps only the glyphs for the characters the app's `.dil`
files write -- as the character itself, `"\uf007"`, `"\u{1F600}"`, `&#xf007;` or
`String.fromCharCode(0xf007)` -- the controls' files included, comments too:

```toml
[package.metadata.rdil]
fonts = ["ui/fonts/opensans.ttf", "ui/fonts/fa-solid-900.otf GLYPHS"]   # Font Awesome: 1 MB -> about 65 KB
```

Printable ASCII is always kept, as an icon font maps it too and a screen writes it as plain text (Font Awesome's `"+"` is its plus icon). Any other character nothing writes has no glyph in the app, so an icon chosen from data
(a model, a JSON field, `String.fromCharCode(code)`) has to be written somewhere
too; rdilc warns about a `fromCharCode()` of anything but a number. Glyph ids stay
as they were, so metrics, kerning and GPOS are untouched; only the tables rdil
reads are kept. TrueType and CFF (named or CID-keyed) fonts can be cut; a `.ttc`
or a variable CFF2 font cannot. The preview reads the whole font.

An icon font drawn by name -- Material Icons draws `text: "home"` as one glyph,
a ligature -- takes `GLYPHS LIGATURES`: the glyphs its ligatures make of the kept
characters are kept too, with the GSUB table that makes them. Plain `GLYPHS` leaves
the ligatures out. Font Awesome has one for every icon's name, made of the ASCII
every cut keeps, so with `LIGATURES` it keeps all its icons (about 1 MB).

Each letter written is kept in its other case too, so a label shown in capitals still
draws. `GLYPHS` is for icon fonts, and dropping GSUB is deliberate: a text font for a
script that needs shaping (Arabic, Devanagari) is bundled whole, or cut with
`GLYPHS LIGATURES`.

```toml
[package.metadata.rdil]
fonts = ["ui/fonts/material-icons.ttf GLYPHS LIGATURES"]
```

**The app font** is what a `Text`, a `TextInput`, a `TextEdit`, a `FontMetrics` and
a `TextMetrics` written in the app's own files draw in when they name no family or
no size of their own. The controls rdil ships keep the style's face and sizes, as
Material controls keep Roboto while the app's plain Text follows the app font.
It can be changed at any time; a screen picks it up on its next layout. (rdilc tells
the app's files from the controls by where they are; `--no-app-font` marks any
other file that is not the app's, as the preview's own panel is.)

**`FontLoader`** puts a `.ttf` from the APK's assets, or a path, into the
registry. **`FontMetrics`** and **`TextMetrics`** measure without drawing:

```dil
Title : Item {
    id: root
    property string title: "A title long enough to be cut short"

    FontLoader { id: display; source: "fonts/Inter-Bold.ttf"; family: "Inter"; weight: 700 }
    FontMetrics { id: fm; font.family: "serif"; font.pixelSize: 14 }
    TextMetrics { id: tm; text: root.title; elide: Text.ElideRight; elideWidth: 150 }

    Text { text: "ascent {fm.ascent} dp, title {tm.advanceWidth} dp" }
}
```

`FontMetrics` reports `ascent`, `descent`, `fontHeight`, `lineSpacing` and
`averageCharacterWidth`; `TextMetrics` reports `advanceWidth`, `textHeight`,
`lineCount` and `truncated`. **Not `width` and `height`:** those name an
element's laid-out box everywhere else in rdil, and a metrics element's own box
is empty. Every number is in dp, like everything else read back. Neither takes
part in layout, paints anything or hears a pointer.

### Complex text

Right-to-left and mixed-direction text, scripts that need shaping, colour emoji,
hyphenation, and the way a language writes numbers and dates. **All of it is
opt-in:** an app that lists none of it links none of it, and draws and measures
every string exactly as it did before. The options are in the app's build:

```toml
# Cargo.toml
[features]
default = ["text_emoji", "hyph_en", "hyph_de"]   # text_bidi < text_shaping < text_emoji: each includes the one before
text_emoji = ["rdil/text_emoji"]
hyph_en = ["rdil/hyph_en"]                        # the hyphenation patterns of these languages
hyph_de = ["rdil/hyph_de"]

[package.metadata.rdil]
locales = ["de", "fr", "ar-EG", "hi", "ja"]     # the number, date and collation tables of these locales
```

| option | what it adds | what it costs (`libmain.so`, arm64, `-Oz`, stripped; DIL's `tests/text-layout/size-variants.ps1`) |
| --- | --- | --- |
| `TEXT bidi` | UAX #9: a paragraph is laid out in visual order; the caret, selection and hit-testing of `TextInput`/`TextEdit` follow it | 33 KB |
| `TEXT shaping` | HarfBuzz: Arabic joining and ligatures, Hebrew points, Indic reordering and conjuncts, Thai, Khmer, Myanmar, combining marks, emoji sequences | 344 KB |
| `TEXT emoji` | colour glyphs: COLR v0 and v1 (gradients, transforms, blend modes), CBDT and sbix bitmaps | 25 KB, plus a colour page of the atlas (4 MB of memory) while one is in use |
| `locales` | CLDR's separators, grouping, native digits, month and weekday names, date and time patterns, first day of the week; and the language's collation tailoring, which `localeCompare` uses ([Sorting by language](#sorting-by-language)) | 3.6 KB a locale; a tailoring only when compared with |
| `hyphenation` | Liang's patterns for the languages listed, and soft hyphens | from 4 KB (Italian) to 0.9 MB (Hungarian) a language; English 64 KB, German 493 KB |

**Which text takes the new path.** Only a paragraph that needs it: one with a
right-to-left character (Hebrew, Arabic, Syriac, Thaana), a bidirectional
control, a shaped script or a combining mark (with `shaping`), or an emoji (with
`emoji`). Latin, Greek, Cyrillic and CJK text goes the way it always went, so
turning a feature on moves nothing in a screen that has no such text, and a
Latin `fi` is still two glyphs.

**Direction.** A paragraph runs the way its first strong character does; one with
none (digits, punctuation) runs the way the layout does -- right to left in a
right-to-left language or under `LayoutMirroring`. Numbers, brackets (which
mirror), embedded Latin and the explicit controls (`LRE`..`PDI`, `LRM`, `RLM`)
follow Unicode's algorithm exactly; it is checked against all 91,707 lines of
`BidiCharacterTest.txt`. A `Text` has no property for it: the text decides.

**Alignment.** A `Text` or text field that writes no `horizontalAlignment` is
aligned, by the direction of each paragraph: an Arabic line sits at
the right, an English one at the left, in the same element. One that writes
`AlignLeft` or `AlignRight` keeps that, mirrored with the layout when the layout is
(left is right under `LayoutMirroring`), as `effectiveHorizontalAlignment`
is. This part needs no option: it is how a mirrored layout aligns its text.

**Fonts.** rdil draws with the face the screen names and, for a character it lacks,
with another loaded face that has it, then with the platform's: Windows' own faces
for Hebrew, Arabic, the Indic scripts, Thai and emoji; fontconfig on Linux; CoreText
on a Mac; `/system/fonts` on a phone. A glyph from another face sits on the first
face's baseline. An app that must look the same everywhere packs the faces it needs
under `fonts`.

**Editing.** In a right-to-left paragraph the left key moves on through the text
(logical cursor movement, by the paragraph's direction); Home and End are the
start and end of the line. The caret at the turn between two directions is drawn
where the run you leave ends and where the run you enter starts, never both. A
selection that crosses a turn is drawn as the several stretches it covers. Wrapping
a long line in a `TextEdit` counts each character's own advance, so a shaped
paragraph may wrap a little early; rich text (`textFormat`) in a field is not
shaped.

**Colour emoji** need `shaping` (a ZWJ sequence, a flag, a skin tone are ligatures)
and a face that has them: Segoe UI Emoji on Windows (COLR), Noto Color Emoji on a
phone (CBDT or COLR v1), Apple Color Emoji on a Mac (sbix, shown by CoreText's
faces). An app can pack Noto's under `fonts`. A colour glyph is painted once per
size to a bitmap and drawn as it is; the text's own alpha applies, its colour does
not (a COLR layer that asks for the text colour gets black).

**Hyphenation.** `hyphenation: true` on a `Text` or `Label` breaks a word that does
not fit at a point the active language's patterns allow, and draws the hyphen:

```dil
Text {
    width: fill
    wrapMode: Text.WordWrap
    hyphenation: true
    hyphenationLanguage: "de"      // else the active language ("en-GB" finds "en-GB", "en-US" finds "en")
    text: "Donaudampfschifffahrtsgesellschaft"
}
```

A soft hyphen (U+00AD) in a word is its break point, and the only one it has; it is
invisible and takes no room unless the line breaks there, and works in every `Text`
once any `hyphenation` is listed, with or without the property. A language with no
patterns linked hyphenates nothing. The patterns are TeX's (hyph-utf8): English,
German, French, Spanish, Italian, Portuguese, Dutch, Swedish, Danish, Norwegian,
Finnish, Polish, Slovak, Slovenian, Croatian, Hungarian, Turkish,
Russian, Ukrainian, Bulgarian, Greek, Catalan, Lithuanian, Latvian and Estonian
(`dil/render/hyph/languages.txt`; DIL's `tests/text-layout/gen_hyph.py` makes more). Words
in a paragraph that takes the complex path are not hyphenated.

**Numbers, dates and times.** With `locales` listing the active language,
`Number.toLocaleString()`, `Dil.formatDate`, `Dil.formatTime`, `Calendar.*` and
`Locale.*` use that locale's tables instead of the six languages rdil knows without
them: `1234567.5.toLocaleString()` is `1.234.567,5` in German, `12,34,567.5` in
Hindi, `۱٬۲۳۴٬۵۶۷٫۵` in Persian; `de` writes `Sonntag, 4. Oktober 2026`, `ru` the
month in the genitive in a date and the nominative on its own. A tag is matched
whole, then without its last part (`de-CH`, `de`); `zh-TW`, `zh-HK` and `zh-MO` read
as `zh-Hant`. The 60 locales in DIL's `dil/runtime/locale/locales.txt` come from Unicode's
CLDR (DIL's `tests/text-layout/gen_locale.py` makes the rest). What the tables do not
have: calendars other than the Gregorian one (the Thai Buddhist, Persian and Hijri
years are not computed, and Persian digits are shown with Gregorian dates),
currencies, plural rules beyond the four `.po` families, and parsing a number
written in native digits (`toFloat` reads ASCII digits and the language's ASCII
decimal separator).

**Not done.** Thai, Lao, Khmer and Myanmar text breaks only at spaces (breaking
there needs a dictionary); vertical text; OpenType features other than the
defaults (`font.features`); variable-font axes (a variable face draws at its
default instance, and its other weights and slants are that instance thickened and
slanted); Mongolian's vertical script; Unicode normalisation (`normalize`).

### Rich text

`textFormat: Text.RichText` reads a subset of HTML-like markup: `<b>`, `<i>` (and
`<strong>`, `<em>`), `<u>`, `<s>` and `<del>` (underlined, struck out, 
StyledText draws them), `<font color="..." size="...">` (a size of `+N`/`-N` is
relative to the element's own), `<a href="...">`, `<br>`, and the entities
`&amp;` `&lt;` `&gt;` `&quot;` `&apos;` `&nbsp;` and `&#NNN;`. Anything else --
another tag, an entity rdil does not know -- is dropped.

Runs of different sizes on one line sit on one baseline: a span bigger
than the text makes its line taller, and the text beside it moves down to the
span's baseline. A line is never shorter than the Text's own `lineHeight`. In a
TextEdit the spans share the editor's baseline, but its lines all keep the
editor's height.

```dil
Text {
    textFormat: Text.RichText
    text: "plain, <b>bold</b>, <i>italic</i>,<br><font color=\"#f0c05a\">coloured</font>"
    wrapMode: Text.WordWrap
}
```

**Markup written as a literal is parsed by rdilc**, which emits the plain string
and the runs over it: nothing reads a tag at run time and no parser is linked.
Markup built while it runs -- an interpolated string, a binding -- makes the
element a a rich-text item, which parses it as the text changes; that class and
the parser live in their own translation units, so a screen with only literal
markup links neither. `Text.AutoText` decides per literal, by whether there is
anything in it that would be read as markup; a built string always goes through
the parser. `Text.StyledText` is the same as `Text.RichText`.

A run's bold or italic picks a face the same way the Text's own does, so `<b>`
inside a serif Text is serif bold.

**Markdown.** `textFormat: Text.MarkdownText` reads CommonMark's everyday part --
headings (`#` to `###`, drawn larger), paragraphs, `-`/`*`/`1.` lists, `>`
quotes, fenced and indented code, rules, `*emphasis*`, `**strong**`, `` `code` ``,
`[links](url)`, `<autolinks>` and `![images](url)` (shown as their text) -- by
turning it into the markup above (DIL's `dil_rich_md.cpp`). A literal is converted and
parsed by rdilc; built text makes the element a a markdown-text item, which
converts it as it changes. What an article from a server wants:

```dil fragment
Text {
    text: articleBody          // Markdown, built while it runs
    textFormat: Text.MarkdownText
    wrapMode: Text.WordWrap
    linkColor: "#673ab7"
}
```

**Links.** `<a href>` and Markdown links are drawn underlined, in `linkColor`
(`#0000ff` unless written; a `<font color>` inside wins). `linkAt(x, y)` -- from a handler, since it reads
where the text was last painted -- gives the address under a point, or `""`; a
MouseArea over the text makes the `onLinkActivated`:

```dil fragment
Item {
    width: 300
    Text { id: body; width: parent.width; text: articleBody; textFormat: Text.MarkdownText; wrapMode: Text.WordWrap }
    MouseArea {
        anchors.fill: parent
        onClicked: {
            let link = body.linkAt(x, y)
            if link !== "" { Dil.openUrlExternally(link) }
        }
    }
}
```

### Pictures

`Image` takes a picture; how it meets the box layout gave it is `fillMode`:

| | |
|---|---|
| `Image.Stretch` | the default: the picture is drawn to the whole box, aspect and all |
| `Image.PreserveAspectFit` | as large as fits, centred, with the rest of the box empty |
| `Image.PreserveAspectCrop` | fills the box, and what does not fit is cut off |
| `Image.Tile` | drawn at its own size, repeated across and down |
| `Image.TileVertically` | stretched across, repeated down |
| `Image.TileHorizontally` | repeated across, stretched down |
| `Image.Pad` | drawn at its own size, once, not scaled |

With `Image.PreserveAspectFit` and only one side given, the other follows the
picture's proportions when the given side is smaller than the picture's own:
`Image { width: 300; fillMode: Image.PreserveAspectFit }` over a 4000 x 3000
photo is 225 high. A side given larger enlarges nothing, and the other stays
the picture's own. `mirror` and `mirrorVertically` turn over what shows in the
box -- a tiling as a whole, and the part of a cropped or padded picture that
the box shows.

`horizontalAlignment` and `verticalAlignment` say where the picture sits in the
box when it does not fill it — `"start"`, `"center"` (the default) or `"end"`,
or the constant for the axis. They do not take `"stretch"`: what fills the
box is `fillMode`. `mirror: true` flips the picture left to right, and follows
[mirroring](#mirroring-and-right-to-left) nowhere — it is asked for or it is not.

`smooth: false` draws the picture unfiltered, each texel a crisp block -- pixel
art, a QR code -- and `mipmap: true` gives it mipmaps and filters it through them,
so a large picture drawn small does not shimmer.

`sourceSize.width` and `sourceSize.height` are the size to **decode** at, not to
draw at: a 4000×3000 photograph shown in a 120 dp thumbnail wants
`sourceSize.width: 120`, and then the decoder does a fraction of the work and
the texture is a fraction of the memory. The picture keeps its aspect; the size
asked for is a bound, and what comes out is at least as large in the dimension
that binds. Either one alone is enough: `sourceSize.width: 120` with no height
asks for "at least 120 wide" and lets the height follow, which is what a cover
in a list wants. A picture is never enlarged: one smaller than the size asked
for comes out as it is. What actually came out is `naturalWidth` and `naturalHeight`;
`paintedWidth` and `paintedHeight` are what ended up on the screen.

```dil fragment
Image {
    id: shot
    source: "images/photo.jpg"
    fillMode: Image.PreserveAspectCrop
    sourceSize.width: 240
    sourceSize.height: 160
    height: 96
}
Text { text: "{shot.naturalWidth} x {shot.naturalHeight} decoded, status {shot.status}" }
```

`status` is `0` nothing, `1` ready, `2` loading, `3` error — `Image.Null`,
`Ready`, `Loading` and `Error` in that order.

#### Formats

Three decoders, one translation unit each, and a screen links only the ones its
pictures need:

- **PNG**, `crates/rdil-image/src/png.rs`: every colour type at every depth PNG has -- grey at
  1, 2, 4, 8 or 16 bits, palette at 1 to 8, RGB, grey+alpha and RGBA at 8 or 16
  -- interlaced (Adam7) or not, the five filter types, and tRNS (a palette's
  alpha, or grey's or RGB's one transparent colour). 16-bit samples are rounded
  to 8 rounding to nearest. Not APNG: an animated PNG shows its first frame.
- **JPEG**, `crates/rdil-image/src/jpeg.rs`: baseline **and progressive**, grey or
  three-component YCbCr (and CMYK/YCCK with the Adobe marker), any sampling
  factors including 4:4:4, 4:2:2 and 4:2:0, restart markers, and the "islow"
  integer IDCT. Chroma is upsampled bilinearly. 12-bit samples, arithmetic
  coding and the lossless and hierarchical modes are refused by name.
  `sourceSize` is honoured in the decoder itself: each 8×8 block is
  inverse-transformed straight to 4×4, 2×2 or 1×1 samples -- a box filter, the
  same as libjpeg's reduced transforms, so no ringing -- and the rest of the way
  down is box-filtered. The full-size picture is never built, which is both
  faster and smaller; 4:2:0 chroma is transformed at twice the luma's density
  so that it needs no upsampling either. A progressive file has to keep every
  coefficient of the picture until its last scan, two bytes a sample, whatever
  it is shrunk to. Against Windows' own decoder the worst channel over the
  test pictures differs by 3 and the mean by 0.2, 98 files of them the covers
  of real books (DIL's `tests\runtime-visuals\jpeg-test.ps1`);
  scaled, the mean is within 0.5 of libjpeg-turbo's own reduced decode over 294
  comparisons.
- **GIF**, `crates/rdil-image/src/gif.rs`: LZW, interlaced or not, the local and global palettes,
  transparency, and every frame with its delay and its disposal method. Byte for
  byte identical to Pillow over the test pictures
  (DIL's `tests\runtime-visuals\gif-test.ps1`), and read a frame at a time when it plays
  (`tests\media-image-formats\gif-stream-test.ps1`: clearing to the background,
  putting back what was underneath, seeking). A first frame that asks to be put
  back starts the second from a clear canvas, as browsers have it (Pillow keeps
  it).

A truncated file is refused rather than drawn half-decoded: both decoders count
the bytes they had to invent and give up rather than run on zeros.

#### More formats: WebP, AVIF, HEIC

Each is opt-in, a feature of the app's; an app that does not say it compiles and
links none of it:

```toml
# Cargo.toml
[features]
default = ["image_webp", "image_avif", "image_heic"]
image_webp = ["rdil/image_webp"]
image_avif = ["rdil/image_avif"]
image_heic = ["rdil/image_heic"]
```

- **WebP** (`image_webp`), `crates/rdil-image/src/webp.rs`: rdil's own decoder, like the three
  above. Lossy (VP8), lossless (VP8L), lossy with an alpha plane (raw or
  compressed, every filter), and animations (frame offsets, blending,
  disposal). Pixels come out as libwebp makes them -- the same chroma
  upsampling, the same fixed-point YUV-to-RGB, the same blending -- and are
  identical to it, to the bit, over the test pictures
  (DIL's `tests\media-image-formats\webp-test.ps1`, 29 files with hand-made alpha planes and
  blended partial frames among them). ICC profiles and Exif are skipped.
- **AVIF** (`image_avif`), `crates/rdil-image/src/avif.rs` over dav1d (vendored in
  `third_party/dav1d`, built C-only by `crates/rdil-dav1d`'s build script): stills of 8, 10 and 12 bits at any chroma
  subsampling, alpha (premultiplied too), grids, the clean aperture, rotation and
  mirroring, film grain, and image sequences (`avis`), which play like a GIF.
  YUV becomes RGB through the matrix and range the file declares; HDR transfer
  functions pass through untouched, as libavif passes them. Within 45-60 dB of
  libavif over the AOM conformance files and Pillow-made ones
  (DIL's `tests\media-image-formats\avif-test.ps1`). dav1d is the one large thing these
  words bring.

What each word costs, measured on the demo app's arm64 `libmain.so`, stripped (and
in the APK): `image_webp` 29 KB (20 KB), `image_heic` 6 KB (4 KB), `image_avif`
about 520 KB (330 KB). An app without them carries none of their code.
- **HEIC** (`image_heic`): handed to the platform, which every phone that shoots
  HEIC decodes already, under its own licences. Android 9 (API 28) and later
  through `ImageDecoder`; iOS and macOS through ImageIO; Windows through WIC,
  when the HEIF Image Extensions and the HEVC Video Extensions from the
  Microsoft Store are installed. Linux has no decoder, and a HEIC there fails
  saying so. The picture comes back rotated and mirrored as the file says, in
  sRGB. What WIC gets wrong is set out in DIL's `dil_heic_win32.cpp`: it uses BT.709's
  matrix whatever the file declares (rdil puts that right for an 8-bit file), and
  it does not read an alpha plane.

rdilc reads a packed `.webp`, `.avif` or `.heic` for its size and carries it as it
is, like a JPEG; one in a format the app has not asked for is a build error that
names the word.

`samples/imageformats` shows every format side by side, and the same animation as
a GIF, an animated WebP and an AVIF sequence.

#### Vector icons (SVG)

A `.svg` is not decoded at all. rdilc compiles it, at build time, into a table of
paths — moves, lines, cubic curves, the fill and stroke of each — and the Image
draws them at whatever size and density it is given: as sharp at 16 dp as at
128, with no texture to upload and none to keep, and a few hundred bytes of data
in the app for a typical icon.

```dil fragment
Image { source: "icons/settings.svg"; width: 24; height: 24; tint: Theme.onSurface }
```

Its natural size is its `width` and `height`, or its `viewBox`, read as dp. A
`tint` **replaces** the colours of an SVG — it keeps the shape and the picture's
own alpha, which is what makes one file serve in every colour — where it
multiplies those of a PNG. `fillMode` and `mirror` work as they do for any
picture, except the tiling modes, which draw it once, stretched to the box; and
`sourceSize` means nothing, as there is nothing to decode.

What is compiled: `svg`, `g`, `path`, `rect` (with `rx`/`ry`), `circle`,
`ellipse`, `line`, `polyline` and `polygon`; `fill`, `stroke`, `stroke-width`,
`stroke-linecap`, `stroke-linejoin`, `stroke-miterlimit`, `fill-rule`,
`fill-opacity`, `stroke-opacity` and `opacity`, as attributes or in a `style`;
`transform` in full; `viewBox`; every path command, arcs and quadratic curves
included (they become cubics); colours as `#rgb`, `#rrggbb`, `#rrggbbaa`,
`rgb()`, `rgba()`, a name, `none`, or `currentColor` — which is black, because
the tint is what says otherwise. Elements of other XML namespaces, as an editor
leaves in a file, are skipped.

What is not: gradients, patterns, `use`, `symbol`, `text`, `clipPath`, `mask`,
`filter`, `style` sheets, dashed strokes, `marker`, `image` and animation. rdilc
refuses them by name, with the file and the line, and what to do instead — an
icon that would have drawn wrong is a build error, not a surprise on the device:

```
error: icons/logo.svg: line 1: fill refers to a gradient or pattern ('url(#g)'),
which an icon cannot use; give the shape a colour
```

Where the file is found depends on how the name is written. A **literal**
`source` is compiled where it is written, from a path under the `.dil`'s own
directory, like a PNG's. A name **worked out while the app runs** —
`"icons/{name}.svg"`, or any control's `icon.source` — is a string nobody can
read at compile time, so the build is told which directories to compile with
`icons`, and the icons are found by their path relative to the `.dil` that asks:

```toml
[package.metadata.rdil]
icons = ["ui/icons"]
#  ui/icons/add.svg  ->  compiled  ->  source: "icons/add.svg"
```

An app that draws no SVG links none of this: the painter is its own translation
unit, and the table and the paths only exist when there is an icon to put in
them. `samples/icons` is a running example; `rdilc --compile-icons <manifest> -o
<dir>` is what `icons` runs, and `tests/controls/icon_test.rs` rasterises the
result on the CPU and looks at pixels. Against a reference SVG engine over the 35
icons of an app, 0.2% of the pixels differ by more than a quarter of the
range, all of them on anti-aliased edges.

#### Pictures found while running

A `source` that is not a literal the compiler can see -- a file the app
downloaded, a cover it extracted, a book's own image -- can be an **absolute
path** (`/data/user/0/.../covers/7-3fa1c2.img`) or a `file://` URL
(`file:///data/.../my%20cover.png`, percent-escapes decoded). The picture is
read and decoded at run time; the format is found from the bytes, not the name,
so a cover cached as `.img` is fine. A path that is not there is an `Error`
with the reason in the log, like any other failing source, and is tried again
the next time something asks. Nothing needs adding to the build: rdilc leaves a
`file://` literal alone as it does `image://`.

```dil
Cover : Item {
    property string coverPath: ""     // set from C++ or a model: an absolute path

    Image {
        source: "file://{coverPath}"
        asynchronous: true
        sourceSize.width: 96
        fillMode: Image.PreserveAspectCrop
    }
}
```

That is a list-row cover in full: read and decoded off the UI thread, shrunk
inside the decoder to about 96 wide, and drawn from a texture of about that size.

**Pictures on the web.** A source that is an `http://` or `https://` URL -- an
avatar, a picture a server lists -- is fetched and then decoded like a file's
bytes, always on a decode worker (the frame thread never waits on a server), and
kept, dropped and fetched again like any picture found while running. The
runtime has no network of its own: `rdil_net::enable_image_urls()` installs the
fetcher, a GET through rdil_net. Plain `http://` is refused unless the app says
otherwise for that URL -- the call takes the app's rule, as a request's
`tls.allow_cleartext` does:

```rust
fn own_server(url: &str) -> bool {
    url.starts_with("http://localhost:")      // the app's own policy
}
rdil_net::image::enable_image_urls(Some(own_server));
```

Without it, a URL source is an `Error` that says so. Rust that wants another
transport installs its own with `rdil_ui::pictures::set_image_url_fetcher()`.

**What is kept.** Pictures that shipped with the app -- assets, what rdilc
embedded -- are held for the life of the process, as they always were. Pictures
found while running are not: one is kept while any Image shows it and, once none
does, while the decoded pixels of all such pictures (four bytes a pixel,
whatever the file's own size) add up to no more than a **budget**, the least
recently shown going first. A picture that is being shown is never dropped, so a
screen with more on it than the budget holds goes over it and comes back under
when it scrolls away. Graphics memory is about as much again and goes with the
pixels. The default is 64 MB; the app can say otherwise, from the UI thread:

```rust
fn tune_picture_cache() {
    rdil_ui::pictures::set_image_cache_budget(16 << 20);   // a phone with little memory: 16 MB of pixels
    let held = rdil_ui::pictures::image_cache_bytes();      // what could be dropped, at the moment
    let n = rdil_ui::pictures::image_cache_pictures();      // every picture held, of every kind
    let _ = (held, n);
}
```

**Uploads are paced.** A picture decoded on a worker (an `asynchronous` Image, a
web picture, a provider's) becomes a texture on the frame thread as it is first
drawn; a frame uploads such pictures up to 1.5 MB of pixels -- always at least
one -- and the rest are drawn a frame or a few later, each asking for the frame
it needs. A grid flung fast has a whole row of thumbnails land together: uploaded
in one frame they were a dropped frame or two (an app's grid, two runs each:
frames over 12 ms about 6.9% without, 5.7% with). Bytes, not the time the upload
call takes: a GL driver copies the pixels when they are first drawn, so timing
the call undercounts -- a 4 ms cap measured worse. A synchronous Image is wanted
at once and is never held back. An opaque picture (every JPEG) goes to the
driver as it was decoded; only one with transparency is premultiplied on the
way, which was half of a thumbnail's upload.

Two Images of the same path *and the same `sourceSize`* share a picture. A file
that is replaced under the same name is not noticed while its old picture is
held -- which is why the cover cache of the app this was made for gives a new
tag a new file name.

An Image that is destroyed while its worker is still decoding is safe: the worker
finishes into a picture nobody wants and the cache sweeps it up.

**What it costs.** Paths, providers, the cache and progressive JPEG are part of
`Image` and its decoders, so an app that has any Image -- a Button with an icon
counts -- carries them: `samples/blank` went from 477,712 to 483,056 bytes
stripped (+5.3 KB, 1.1%; the APK from 229,593 to 233,689) when they were added.
The progressive decoder's coefficient buffers, the largest memory it uses, exist
only while a progressive file is being decoded.

#### Decoding on a worker

`asynchronous: true` hands the decode to a thread. An Image loads whether it is
visible or not, so `visible: status == Image.Ready` shows it once it
is ready: reading `status` takes a finished decode as the frame does for one on
screen. The Image is `Loading` and 0×0 until the pixels arrive, and the layout runs again by itself when they do
— nothing in the reactive graph knows a picture landed, so the runtime keeps a
`content_revision()` that every screen watches, and marks the bindings that read
geometry dirty along with it.

It is worth it above a certain size. The 1600×1200 JPEG on the demo page costs
about 165 ms to decode on the test phone: drawn where the frame is drawn that is
ten missed frames, and on a worker the worst frame over the window it lands in
is 17.0 ms, the same as an idle one (DIL's `tests\runtime-visuals\startup-pacing.ps1`).

#### BorderImage

`BorderImage` cuts a picture into nine and draws the four corners at their own
size, the four edges along the sides and the middle across the rest, so a panel
keeps the shape of its corners at any size. `border.left`, `border.top`,
`border.right` and `border.bottom` say where to cut, in the **picture's own
pixels**  — not how wide the border comes out.

```dil fragment
BorderImage {
    source: "images/panel9.png"
    border.left: 16
    border.top: 16
    border.right: 16
    border.bottom: 16
    horizontalTileMode: BorderImage.Repeat
}
```

`horizontalTileMode` and `verticalTileMode` are `BorderImage.Stretch` (the
default), `BorderImage.Repeat` (whole copies, the last one cut off) or
`BorderImage.Round` (copies shrunk so a whole number of them fill the side, as
elsewhere). `smooth: false` samples it unfiltered, `mirror` and `mirrorVertically`
turn the whole nine-patch over, and `sourceClipRect` cuts it from that part of
the picture.

#### AnimatedImage

`AnimatedImage` plays a GIF -- or an animated WebP or an AVIF sequence, in an
app with `image_webp` or `image_avif`. `playing` and `paused` drive it,
`frameCount` and `currentFrame` report where it is, and each frame is shown for
the delay the file gives it (one of 10 ms or less is shown for 100, as browsers
do). It is an `Image`, so `fillMode` and the rest apply. A still picture in one
is a single frame that never advances.

The frames are not decoded all at once. The picture keeps its file and its first
frame; each AnimatedImage reads the rest a frame at a time on the decode
workers, one ahead of the frame it shows, into a canvas and a texture of its
own -- so a long GIF costs a canvas, not a canvas a frame, and a slow AV1 frame
never holds up the screen. Setting `currentFrame` backwards replays the
animation from its first frame to get there, which is what composing frames
means; forwards, it composes the frames in between.

```dil fragment
Spinner : Item {
    id: root
    property int page: 4

    AnimatedImage {
        source: "images/spin.gif"
        fillMode: Image.PreserveAspectFit
        playing: root.page == 4
    }
}
```

#### Pictures from Rust

A source of the form `image://<name>/<id>` is left alone by rdilc and handed to a
provider the app registered:

```rust
fn swatch(id: &str) -> Option<(Vec<u8>, i32, i32)> {
    let (w, h) = (32, 32);
    let rgba = vec![0xff; (w * h * 4) as usize];
    // ... fill from `id`
    Some((rgba, w, h))
}
rdil_ui::pictures::add_image_provider("swatch", swatch);
```

Returning false is an error the Image reports like any other. Rust can also hand
an Image encoded bytes directly with `set_png()`.

A provider that has the picture *as a file holds it* -- out of a zip, a database
column, a download -- should not decode it. It hands over the encoded bytes
(PNG, JPEG or GIF -- or WebP, AVIF or HEIC in an app that asked for them -- told
apart by their contents) and rdil decodes them: on the
worker when the Image is `asynchronous`, and shrunk during the decode when it has
a `sourceSize`, which a provider's own full-size RGBA cannot be:

```rust
fn epub(id: &str) -> Option<Vec<u8>> {
    // `id` is what follows "image://epub/" -- here, a member of the open book
    let mut zip = rdil_zip::Archive::new();
    let mut bytes = Vec::new();
    (zip.open("/data/user/0/app/files/book.epub") && zip.read_named(id, &mut bytes, 64 << 20)).then_some(bytes)
}
rdil_ui::pictures::add_image_bytes_provider("epub", epub);
```

```dil
Image { source: "image://epub/OEBPS/images/fig1.jpg"; asynchronous: true; sourceSize.width: 400 }
```

A provider that *makes* the picture -- renders it, rather than having one to hand
over -- is told the size it is wanted at: the Image's `sourceSize`, in pixels, 0
on an axis it does not set. It is an asynchronous provider, which is told
the `requestedSize`. What comes back is used at the size it comes back, never
shrunk, and each size asked for is a picture of its own in the cache, so a
zoom renders again at the new size and a size shown before comes back without
asking:

```rust
fn page(id: &str, want_w: i32, _want_h: i32) -> Option<(Vec<u8>, i32, i32)> {
    // `id` is what follows "image://page/"; render it `want_w` wide, say
    let _ = id;
    let w = if want_w > 0 { want_w } else { 640 };
    let h = w * 4 / 3;
    Some((vec![0xff; (w * h * 4) as usize], w, h))
}
rdil_ui::pictures::add_image_sized_provider("page", page);
```

```dil
Image { source: "image://page/7"; asynchronous: true; sourceSize.width: width * Screen.devicePixelRatio }
```

An app's PDF pages are this: `image://pdfpage/<document>/<page>`, rendered by
PDFium on the worker at the width the page is drawn.

A name has one provider, of any kind; registering it again replaces it.
Any kind is called on the worker thread for an `asynchronous` Image and on the
UI thread otherwise, so it must be safe to call from both -- open what it needs
inside it, as above, or guard it. What it hands over may be freed as soon as it
returns. Pictures from a provider are held by the same budget as those from a
path ([above](#pictures-found-while-running)).

### Shapes

A `Shape` is an item holding one or more `ShapePath`s, each a path that is
filled, stroked, or both: what a shape is gets declared, and every number in it
can be bound and animated. A picture drawn by a script is a
[Canvas](#canvas).

```dil
Gauge : Item {
    id: root
    property real pct: 65

    Shape {
        height: 120

        ShapePath {
            strokeColor: "#7a5af0"
            strokeWidth: 10
            fillColor: "#00000000"
            capStyle: ShapePath.RoundCap
            startX: 48; startY: 8
            PathArc {
                x: 48 + 40 * Math.sin(root.pct * 0.062831853)
                y: 48 - 40 * Math.cos(root.pct * 0.062831853)
                radiusX: 40; radiusY: 40
                useLargeArc: root.pct > 50
                clockwise: true
            }
        }
    }
}
```

A Shape has no natural size — it is a window onto coordinates, not a box round
its contents — so give it a `height`, a `width` or both.
Coordinates inside a path are its own, in dp, with 0,0 at its top-left corner,
and they are lengths like any other: written in dp, scaled once, so a shape
covers the same fraction of every screen.

**ShapePath** takes `startX` and `startY` (where the path begins), `fillColor`,
`strokeColor`, `strokeWidth`, `miterLimit`, and three enums written literally:

| | |
|---|---|
| `capStyle` | `ShapePath.FlatCap` (the default), `ShapePath.SquareCap`, `ShapePath.RoundCap` |
| `joinStyle` | `ShapePath.MiterJoin` (the default), `ShapePath.BevelJoin`, `ShapePath.RoundJoin` |
| `fillRule` | `ShapePath.OddEvenFill` (the default), `ShapePath.WindingFill` |

Both colours default to white; `"#00000000"` is how a path says it
is stroked and not filled, or filled and not stroked. A `strokeWidth` under a
device pixel is drawn one pixel wide and faded rather than thinned away to
nothing, which is what a hairline actually looks like.

**The elements** are written inside the ShapePath, in order:

| | |
|---|---|
| `PathMove` | `x`, `y` — starts another contour, without a line to it |
| `PathLine` | `x`, `y` |
| `PathQuad` | `x`, `y`, `controlX`, `controlY` |
| `PathCubic` | `x`, `y`, `control1X`, `control1Y`, `control2X`, `control2Y` |
| `PathArc` | `x`, `y`, `radiusX`, `radiusY`, `xAxisRotation`, `useLargeArc`, `clockwise` |
| `PathSvg` | `path`, an SVG path string |
| `PathAngleArc` | `centerX`, `centerY`, `radiusX`, `radiusY`, `startAngle`, `sweepAngle` (degrees, clockwise), `moveToStart` |
| `PathRectangle` | `x`, `y`, `width`, `height`, `radius` and the four corners' own (`topLeftRadius` ...), `bevel`, `strokeAdjustment` (drawn in by half of it, so a stroke that wide stays inside) |
| `PathPolyline` | `path`, a `list<point>` |
| `PathMultiline` | `paths`, a `list<list<point>>`, each list a contour of its own |
| `PathCurve` | `x`, `y`: a Catmull-Rom curve through the points,  |
| `PathText` | `x`, `y`, `text`, `font.family`, `font.pixelSize`, `font.weight`, `font.bold`, `font.italic`: the glyphs' outlines |

Every one of those numbers can be a binding, and can be animated: each element
is its own object in the generated class, exactly as a `transform:` step is.

**Paths that come from data.** A repeated block inside a Shape makes a
ShapePath per row, for a picture whose parts are only known while running --
geometry from Rust, a chart's series:

```dil fragment
struct Op { svg: string, fill: bool, width: real }

Shape {
    width: 100; height: 100
    for op in root.ops {
        ShapePath {
            fillColor: op.fill ? "#ffffff" : "#00000000"
            strokeColor: op.fill ? "#00000000" : "#ffffff"
            strokeWidth: op.width
            capStyle: ShapePath.RoundCap
            PathSvg { path: op.svg }
        }
    }
}
```

The copies are the Shape's children, which is all a Shape's children can be; it
paints the ShapePaths written once first, then the repeated ones in the order of
their rows. A ShapePath starts at `startX`, `startY` -- 0, 0 unless written --
and a `PathSvg` whose `M` moves away from there leaves no point behind: a move
straight after a move replaces it, as in SVG, so a round cap never strokes the
start as a dot; nor does a path that ends in a `PathMove` leave one where it
went. A line of no length -- a `PathLine` to where the path already is -- is a
dot under a round cap.

`PathSvg` reads `M m L l H h V v C c S s Q q T t A a Z z`, with the numbers
written any way SVG allows, including flags run together as in `a1 1 0 011 1`.
A path has to start with `M` or `m`. Its numbers are in dp, like the rest, but
they are text rather than lengths, so they are scaled where the path is built
rather than where the binding is.

**Dashes, hits and corners.** `strokeStyle: ShapePath.DashLine` dashes the
stroke by `dashPattern` (on and off lengths, in stroke widths;
`[4, 2]` unless written; an odd one gets a last gap of 1, )
starting `dashOffset` into it. `containsMode:
Shape.FillContains` on the Shape makes a tap hit what is painted -- inside a
fill, by its rule, or within half a stroke of an outline -- instead of the box.
`miterLimit` is honoured exactly, measured in pen widths (2 unless
written): a join stays mitered while the tip is no more than that many stroke
widths past the outer edge where the segment ends. A Canvas's `miterLimit` is
taken the same way until its `lineJoin` is written (see Canvas).

**Gradient fills.** `fillGradient:` takes three kinds, filled exactly per pixel
by a shader rather than across the triangles:

```dil fragment
ShapePath {
    strokeColor: "transparent"
    fillGradient: LinearGradient {
        x1: 10; y1: 0; x2: 60; y2: 0
        spread: ShapeGradient.ReflectSpread
        GradientStop { position: 0; color: "#7a5af0" }
        GradientStop { position: 1; color: "#f05a7a" }
    }
    PathRectangle { x: 10; y: 10; width: 130; height: 80; radius: 12 }
}
```

`LinearGradient` runs from `x1, y1` to `x2, y2`; `RadialGradient` from the focal
circle (`focalX`, `focalY`, `focalRadius`) out to `centerX`, `centerY`,
`centerRadius`; `ConicalGradient` round `centerX`, `centerY` from `angle`.
`spread` is `ShapeGradient.PadSpread` (the default), `ReflectSpread` or
`RepeatSpread`. `LinearGradient`, `RadialGradient` and
`ConicalGradient` *items* -- a box filled with `gradient: Gradient { }`, `start`
and `end`, `horizontalOffset`, `verticalOffset`, `horizontalRadius`,
`verticalRadius`, `angle` -- are elements too, drawn the same way.

**Fill rules hold within a contour.** A contour that crosses itself -- a
pentagram written as five lines -- is cut at its crossings and filled the way
`fillRule` says, so `OddEvenFill` leaves its middle empty and `WindingFill`
fills it.

**How it is drawn.** `crates/rdil-render/` is its own translation unit and a
screen with no Shape in it links none of it. Dashes, hit tests, the elements past
`PathSvg`, `PathText` and gradients are each their own too, linked only by a
screen that writes one. Curves are flattened once, as the
path is built, to within a quarter of a device pixel: an arc of radius 100 comes
out as 24 points. A curve also turns no more than half a radian from one
segment to the next, and a joint that shallow is rounded whatever `joinStyle`
says, so a wide stroke round a tight bend has a smooth edge rather than flats
or points; `joinStyle` is for the corners the path is written with. The stroker turns a polyline into a strip with an opaque core
and a fringe down each long side, and writes the geometry of a corner or a cap
explicitly so the pieces meet with no seam. The fill is cut into triangles by
ear clipping, with a contour that counts as a hole bridged into the one around
it. Both are anti-aliased the way the rest of the draw list is: opaque half a
pixel inside the true outline, transparent half a pixel outside it. At a corner
of a fill sharper than 60 degrees -- a needle's point, a thin slice, a narrow
notch -- the soft edge rises with the shape's width instead, so the tip fades
out where it is thinner than a pixel. A part that stays thinner than a pixel
for a long way (a curve doubling back on itself) is still drawn stronger than
its width.

**`preferredRendererType: Shape.CurveRenderer`** -- the GPU path renderer --
fills every colour fill of the Shape by *stencil and cover* instead
(`crates/rdil-render/src/path/stencil.rs`), the way NanoVG and others
Painter fill a shape that is not convex. Each contour goes into a stencil as a
fan from its first point, every triangle counting the pixels it covers up or
down by which way it faces (`WindingFill`) or flipping them (`OddEvenFill`);
then a ring a device pixel wide along the edges, drawn only outside the count,
is the anti-aliased edge; then one rectangle over the shape draws wherever the
count is not 0 and clears it. Crossings are not split and nothing is ear
clipped, so the CPU's cost is linear in the points however the shape winds:
for a fill of thousands of points that changes every frame -- a live chart's
area -- that is most of the cost gone. The stencil is a layer's: the fill is
drawn into a texture of its own the size of its box, at the resolution the
transform in force lands it at, and drawn back like any layer, so the screen
never has a stencil and an app with no such Shape allocates none.
`GeometryRenderer`, `SoftwareRenderer` and `UnknownRenderer` are the ordinary
fill; strokes and gradient fills are drawn as before whatever it says. Written
out, as the other enums are: only a Shape that names CurveRenderer links it.
The edge comes out a little heavier than the ordinary fill's -- the pixels just
inside it are filled whole -- by under half a percent of the ink on a 200 px
star (DIL's `tests\runtime-visuals\stencil-fill-dtest.ps1`).

DIL's `tests\runtime-visuals\path-test.ps1` checks all of it without drawing anything — it
rasterises the triangles on the CPU and compares coverage, point by point,
against the shape's own definition.

### Canvas

A `Canvas` is an item whose picture is drawn by rdil code -- Context2D, all
of it -- and kept, : what is drawn stays drawn until it is cleared.

```dil
Canvas {
    id: canvas
    anchors.fill: parent
    onPaint: {
        let ctx = getContext("2d")
        ctx.reset()
        let g = ctx.createLinearGradient(0, 0, width, 0)
        g.addColorStop(0, "#f0c05a")
        g.addColorStop(1, "#e05a7a")
        ctx.fillStyle = g
        ctx.fillRect(0, 0, width, height)
        ctx.strokeStyle = "white"
        ctx.lineWidth = 2
        ctx.setLineDash([6, 4])
        ctx.beginPath()
        ctx.arc(width / 2, height / 2, 40, 0, Math.PI * 2)
        ctx.stroke()
    }
    MouseArea {
        anchors.fill: parent
        onClicked: (mouse) => {
            let ctx = canvas.getContext("2d")
            ctx.fillStyle = "red"
            ctx.fillRect(mouse.x - 2, mouse.y - 2, 4, 4)   // drawn now, kept
        }
    }
}
```

**When it paints.** `onPaint` runs when the Canvas first shows, when its size
changes (which starts it on an empty picture) and after
`requestPaint()` -- not every frame. What a context draws is added to what is
there: `ctx.reset()` or a `clearRect` over the whole Canvas starts again.
`getContext("2d")` is free inside `onPaint`; anywhere else it is
`canvas.getContext("2d")`, and what is drawn there is shown at the next frame.
A context is a value whose fields are the Canvas's state: every call writes
them to the Canvas and reads back what it changed, so `fillStyle` set in one
`onPaint` is still set in the next. Coordinates are the Canvas's own
dp.

| | |
|---|---|
| path | `beginPath`, `closePath`, `moveTo`, `lineTo`, `quadraticCurveTo`, `bezierCurveTo`, `arc(x, y, r, start, end, anticlockwise)`, `arcTo`, `rect`, `roundedRect(x, y, w, h, xr, yr)`, `ellipse(x, y, w, h)`, `text(s, x, y)` (the glyph outlines), `fill`, `stroke`, `clip`, `isPointInPath(x, y)`; `fill`, `clip` and `isPointInPath` take the HTML canvas's `"evenodd"` or `"nonzero"` too, for that call |
| rectangles | `fillRect`, `strokeRect`, `clearRect` -- none of them touches the path |
| state | `fillRule` (`Dil.WindingFill`, the default, or `Dil.OddEvenFill`), `save`, `restore`, `reset`, `translate`, `scale`, `rotate` (radians), `setTransform(a, b, c, d, e, f)`, `transform(...)`, `resetTransform`, `globalAlpha`, `globalCompositeOperation` |
| lines | `lineWidth`, `lineCap` (`butt`, `round`, `square`), `lineJoin` (`miter`, `round`, `bevel`), `miterLimit` (a written `"miter"` is SVG's ratio and bevels past it; left unwritten, the limit is the pen's, in widths past the outer edge, and an over-long miter is cut off; `lineJoin` reads `""` until written), `setLineDash(list)`, `getLineDash()`, `lineDashOffset` -- the dashes and their offset in line widths, as a pen measures them, not the HTML canvas's user units; under a `scale(sx, sy)` or a skew the line stretches with it, as a pen does |
| styles | `fillStyle` and `strokeStyle` take a colour (`"#7a5af0"`, a name, `rgb()`, `rgba()`, `hsl()`, `hsla()`), a gradient from `createLinearGradient(x0, y0, x1, y1)`, `createRadialGradient(x0, y0, r0, x1, y1, r1)` or `createConicalGradient(x, y, angle)` with `addColorStop(offset, color)`, or a pattern from `createPattern(image, repetition)` |
| pictures | `drawImage(image, dx, dy)`, `(image, dx, dy, dw, dh)`, `(image, sx, sy, sw, sh, dx, dy, dw, dh)` -- `image` a URL, an `Image`'s id, or ImageData; a source rectangle, or a picture drawn at another size, unfiltered, and nothing past the rectangle is read |
| text | `fillText(s, x, y, maxWidth)`, `strokeText`, `measureText(s).width`, `font` (CSS: `"bold 16px sans-serif"`), `textAlign`, `textBaseline` |
| pixels | `getImageData(x, y, w, h)`, `putImageData(data, x, y)`, `createImageData(w, h)`: `width`, `height` and `data`, a `list<int>` of straight RGBA |
| shadows | `shadowColor`, `shadowBlur` (0 a hard shadow), `shadowOffsetX`, `shadowOffsetY` |

`globalCompositeOperation` takes `source-over`, `source-in`, `source-out`,
`source-atop`, `destination-over`, `destination-in`, `destination-out`,
`destination-atop`, `xor`, `copy`, `lighter`, and the blend modes `multiply`,
`screen`, `overlay`, `darken`, `lighten`, `color-dodge`, `color-burn`,
`hard-light`, `soft-light`, `difference`, `exclusion`, `hue`, `saturation`,
`color` and `luminosity`.

The Canvas itself has -- called on its id, or inside it without one --
`requestPaint()`, `markDirty(rect)`, `loadImage(url)`,
`unloadImage(url)`, `isImageLoaded(url)`, `isImageLoading(url)`,
`isImageError(url)`, `requestAnimationFrame(fn)` -- the name of a function of
the component, of no parameters or one, the time in ms -- and
`cancelRequestAnimationFrame(id)`, `toDataURL()` (a PNG data URL) and
`save(path)`; the signals `onPaint`, `onPainted` and `onImageLoaded`; and
`available`. `renderStrategy`, `contextType`, `canvasSize`, `canvasWindow` and
`tileSize` are taken and mean nothing here; `renderTarget:
Canvas.FramebufferObject` -- the GPU target -- fills a path of more than 64
points in a colour by stencil and cover rather than cutting it into triangles
(see `Shape.CurveRenderer` in [Shapes](#shapes)), and `Canvas.Image` is the
ordinary fill. Elements written inside a Canvas are drawn over its picture, as
elsewhere.

**How it works.** `rdil_ui::canvas::Canvas` (`crates/rdil-ui/src/canvas.rs`) keeps what its contexts drew as
a list of operations, each with the state it was drawn under, and draws the list
into a layer of its own every frame -- each operation's triangles made once and
copied after, so a Canvas nobody repaints costs a copy. A clip is a mask the
operations after it are drawn through; a shadow, and a composite mode that reads
what is under it, put that one operation in a layer; the Porter-Duff modes are
blend states. A rectangle's shadow needs no layer: `fillRect`, or a fill of a
path that is one `rect` or `roundedRect` with round corners, in a colour, under
no turn or stretch, casts its shadow per pixel -- the same Gaussian the layer's
blur would have drawn (sigma `shadowBlur / 2`), within a few levels of it. `getImageData`, `toDataURL` and `save` draw the list again, one
pixel a dp, and read it back -- slow, and synchronous, as Context2D's own is.
Gradients, dashes, patterns, clips and the pixel calls are each reached only
from what rdilc writes for a screen that calls them.

### Layers and effects

`layer.enabled: true` draws an element and everything inside it into a texture
of its own, and then draws that texture where the element was. Three things
follow from it:

- **Opacity applies to the group.** Two overlapping children of a
  half-transparent element stop showing through each other: the element is
  drawn whole, then faded whole.
- **Transforms apply to the picture.** The element is drawn upright and the
  texture is what `rotation`, `scale` and `transform` turn, so its children's
  `clip: true` follows the turned edges exactly.
- **There is something for an effect to read.**

```dil
Rectangle {
    color: "#2f7fd6"
    radius: 10
    layer.enabled: true
    layer.effect: Layer.Shadow
    layer.radius: 7
    layer.offsetX: 7
    layer.offsetY: 8
    layer.color: "#000000b0"
}
```

| `layer.effect` | what it does | what it reads |
|---|---|---|
| `Layer.None` | nothing: the layer as drawn (the default) | |
| `Layer.Blur` | a Gaussian blur | `layer.radius` |
| `Layer.Shadow` | the element's own shape, blurred, moved and tinted, under the element | `layer.radius`, `layer.offsetX`, `layer.offsetY`, `layer.color` |
| `Layer.Colorize` | one hue, keeping each pixel's lightness and alpha | `layer.color`, and `layer.amount` from 0 (unchanged) to 1 |
| `Layer.Brightness` | towards white or black | `layer.amount`, -1 to 1 |
| `Layer.Contrast` | a gain about mid grey, CSS `contrast(1 + amount)`: -1 flat grey, 1 twice as steep | `layer.amount`, -1 to 1 |
| `Layer.Saturation` | -1 grey, 0 unchanged, 1 twice as saturated | `layer.amount` |
| `Layer.Desaturate` | 0 unchanged, 1 grey | `layer.amount` |
| `Layer.ColorOverlay` | every pixel one colour, by that colour's alpha, keeping the element's | `layer.color` |
| `Layer.Gamma` | raised to 1 / gamma | `layer.amount` |
| `Layer.OpacityMask` | through another element's alpha, stretched over this one | `layer.maskSource`, an element's id |
| `Layer.InnerShadow` | a shadow inside the shape, cast from its edges | `layer.radius`, `layer.offsetX`, `layer.offsetY`, `layer.color` |

**A Rectangle's shadow needs no layer.** `Layer.Shadow` on a `Rectangle` --
or a `MultiEffect` there that does nothing but cast a shadow -- is drawn per
pixel instead, the same Gaussian the layer's blur would have made (within a few
levels of 255), and the Rectangle as it is, whenever the layer would change
nothing else: full opacity, a fill of one colour and a border of the same
alpha, no other `layer.*` written, and whatever it holds inside its frame,
opaque over it and casting no shadow of its own. Otherwise -- a fade in
progress, a gradient, a child past the edge -- it is the layer, as before, so a
card raised by a shadow costs one quad rather than a texture and two blur
passes.

**`RectangularShadow`** is a CSS `box-shadow` as an element: a rounded
rectangle with a blur, drawn per pixel by one shader, and no layer at all. The
blur is a Gaussian whose sigma is half of `blur`, and a corner grows with
`spread` by CSS's rule (a square one stays square).

```dil fragment
RectangularShadow {
    anchors.fill: card
    offset.x: 0; offset.y: 4          // per axis
    radius: card.radius               // topLeftRadius ... per corner
    blur: 16                          // CSS's blur radius; 10 unless written
    spread: 2
    color: "#40000000"
}
```

`inset: true` is CSS's `inset`: the shadow falls inside the box instead, cast by its
edges, on the side the offset points away from, and `spread` then grows it inwards. It
is the same shader and still one quad, so a carved field or a pressed key needs no
layer; `layer.effect: Layer.InnerShadow` is for a shape that is not a rounded
rectangle.

The edge is soft by construction, so `antialiasing` changes nothing, nor does
`cached`. Both shadows are one shader variant (`crates/rdil-render/src/box_shadow.rs`), kept in
a paint cache like any shape and linked only by a screen that draws one.

The colour kinds are one colour-matrix shader and the mask and the inner shadow
one each, every one linked only by a screen that names it. A mask element is
drawn into a layer of its own for the mask; one written `visible: false`, as a
mask usually is, is laid out over the element it masks and drawn there for it.

**MultiEffect** comes in both its forms: as `layer.effect`, over the
element's layer, and as an item of its own drawing another element (`source`)
stretched over its frame -- a source written `visible: false` is drawn by it
all the same, a visible one twice.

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

It takes `blurEnabled`, `blur`, `blurMax`, `blurMultiplier`, `brightness`,
`contrast`, `saturation`, `colorization`, `colorizationColor`, `maskEnabled`,
`maskSource`, `maskThresholdMin`, `maskSpreadAtMin`, `maskThresholdMax`,
`maskSpreadAtMax`, `maskInverted`, `shadowEnabled`, `shadowBlur`, `shadowColor`,
`shadowHorizontalOffset`, `shadowVerticalOffset`, `shadowOpacity`,
`autoPaddingEnabled` and `paddingRect`, applied in this order -- blur, colour,
mask, shadow -- as layers drawn one into the next; the item form also takes
`blendMode`. `layer.effect: ShaderEffect { }` is the same as the ShaderEffect
written inside the element.

The blur is not one Gaussian of `blur` x `blurMax`: it mixes the picture with
half-size copies of it. rdil draws the Gaussian closest to what that comes to
(fitted to recorded pixels), so `blur: 0.5` of the default `blurMax` (32 dp)
has a sigma of about 3 dp, and `shadowBlur` the same; with
`autoPaddingEnabled: false` the effect, a shadow too, stops at `paddingRect`.

**The other `layer.*`.** `layer.textureSize` draws the layer at that size in
pixels (sharp under a scale-up), `layer.smooth: false` draws it back unfiltered,
`layer.mipmap` with mipmaps, `layer.sourceRect` takes only that part of the
element (in its own dp), and `layer.samples`, `format`, `wrapMode`,
`textureMirroring`, `live` and `samplerName` are taken and mean nothing.
`layer.blendMode` mixes the layer with what is under it: `Layer.Normal`, `Add`,
`Multiply` and `Screen` as blend states; `Darken`, `Lighten`, `Overlay`,
`SoftLight`, `HardLight`, `ColorDodge`, `ColorBurn`, `Difference`, `Exclusion`,
`Hue`, `Saturation`, `Color` and `Luminosity` by a shader reading a copy of the
backdrop.

**Rounded clips.** `clipRadius: 12` -- or `topLeftClipRadius` and the other
three corners' -- clips the element and everything in it to its frame with those
corners, anti-aliased, through a layer. A rdil extension: `clip: true` alone stays
square.

`layer.radius` and the offsets are lengths in dp. The effect is written
literally, like every other enum; all the numbers can be bindings and can be
animated, and none of them is layout -- changing one repaints and lays nothing
out. The layer is grown by however far its effect reaches past the element, so a
blur or a shadow is not cut off at the element's edge.

**A ShaderEffect** is a fragment shader of the screen's own, run over the
element it is written in. Writing one turns that element's layer on:

```dil fragment
Fade : Item {
    id: root
    property real progress: 0.5

    Image {
        source: "images/photo.jpg"
        ShaderEffect {
            u0: root.progress
            fragment {
                void main()
                {
                    lowp vec4 t = texture(source, dil_TexCoord0);
                    fColor = vec4(t.r * (1.0 - u0), t.g, t.b * u0, t.a);
                }
            }
        }
    }
}
```

The source is GLSL ES 3.00 without its `#version` line, written in a
`fragment { }` block that rdilc takes whole, as it takes `native { }` -- GLSL is
mostly braces, and in a string every one would be read as interpolation.

**Its own inputs.** A `uniform` the shader declares is a property of the
ShaderEffect by the same name -- `float`, `vec2`, `vec3`, `vec4` (a `color`, a
`point`, a `size`, a `rect`, `Dil.vector2d` ... `vector4d`) -- up to 64 bytes in
all, and `u0` to `u7` are still there when it declares none. A `uniform
sampler2D` (three at most) takes an `Image`'s id, its picture, or any element's
id, which is then drawn into a layer of its own for the shader; through a
`ShaderEffectSource { sourceItem: id; hideSource: true }` it is drawn only there.
A ShaderEffectSource given a size is an item of its own: it shows its
`sourceItem` -- its `sourceRect`, in its dp, or all of it -- stretched over its
frame, filtered by `smooth` (and `mipmap`), at `textureSize` pixels when one is
written; a source written `visible: false` is shown all the same, and
`hideSource: true` leaves a shown one out where it is. One with no size draws
nothing.
A `vertex { }` block is a vertex stage of its own, `dil_Vertex`,
`dil_MultiTexCoord0` and `dil_Matrix`, run over `mesh: GridMesh { resolution:
Dil.size(w, h) }` -- a grid of cells over the element -- for a ripple or a page
curl. As in
a shader, `source` is the layer and `dil_TexCoord0` runs from 0,0 at the element's
top-left to 1,1 at its bottom-right; the colour goes to `fColor`. `u0` to `u7`
are numbers the shader reads under the same names, and they can be bound. What
`source` holds is premultiplied, and so is what the shader is expected to
write. A shader that does not compile is reported once in logcat or on the
preview's console, and the element is drawn without it.

**On Windows the same shader runs under Direct3D 11.** rdilc translates the GLSL to
HLSL at build time (`--hlsl-fxc`, compiled with `fxc`) and the bytecode is
registered under the GLSL text, so nothing is compiled at run time. The
translator covers the subset shaders are written in: `float`/`int`/`bool` and
`vec2`-`vec4` (with `lowp`/`mediump`/`highp` ignored), swizzles, the arithmetic and
comparison operators, `if`/`for`/`while`, your own functions, the usual built-ins
(`mix`, `clamp`, `smoothstep`, `step`, `fract`, `mod`, `sin`, `pow`, `dot`,
`length`, `normalize`, ...) and `texture(source, uv)`. Matrix types (`mat2`,
`mat3`, `mat4`) are not supported and are a build error that names the line, as is
anything else it cannot translate — an Android-only build never sees the error.
The two backends agree to within a rounding step per channel.

**On Linux and the Mac** the same front end feeds two more emitters: SPIR-V for the Vulkan backend (`--spirv-embed`)
and Metal Shading Language for the Mac's Metal backend (`--msl-embed`). The MSL is carried as source
in the app and compiled once at start by the system's Metal compiler (which caches it); no Metal toolchain is needed
to build an app. The subset, and the build errors outside it, are the same for all three, so a shader that builds
for one builds for the others (`tools/macos/msl-cases.sh` checks every case against `xcrun metal`).

**The rules every backend shares** (one front end checks them for all four, on every build -- an Android build
included -- and names the shader's line in the `.dil` file):

- GLSL's scoping: a function's parameters and its body are one scope, as are a `for`'s declaration and its body
  (`float f(float x) { float x; }` and `for (int i ...) { int i; }` are redefinitions); a variable hides a function
  of its name while it is in scope; a global variable and a function cannot share a name; keywords and type names
  (`if`, `vec2`, ...) name nothing.
- A function may be declared by a prototype before or after its body, but every function that is called needs a
  body, and none may call itself, directly or through others.
- A non-void function returns a value on every path (GLSL leaves the value undefined; Direct3D refuses the shader).
- A `const` is initialised by a constant expression: numbers, other consts, operators and built-ins over them.
- A call behind `&&`, `||` or `?:` must not have side effects -- write a global or an output, take an `out` /
  `inout` argument, `discard`, or call a function that does: Direct3D evaluates both sides, the others do not.
- A constant index out of range (`v[3]` on a `vec3`) is an error; a constructor may consume its last argument in
  part (`vec3(v2, v2)`), and `float(v)` takes the first component of a vector.
- Your own overload of a built-in (`ivec2 mod(ivec2, int)`) adds to the built-in's overloads, as in GLSL 3.30; one
  with the built-in's exact signature replaces it.
- Beyond the usual built-ins: `fwidth`, `floatBitsToInt`/`floatBitsToUint`/`intBitsToFloat`/`uintBitsToFloat`,
  `roundEven`, `modf`, `asinh`/`acosh`/`atanh`, `normalize` of a float.
- `dFdy` follows each API's window origin: GL's is bottom-left, Direct3D's, Vulkan's and Metal's top-left, so the
  sign of `dFdy` of a screen-aligned value differs between GL and the other three. `fwidth` and `abs(dFdy(...))`
  are the same everywhere.

**What it costs.** A layer is a texture the size of the element, and an effect
is one to three more passes over it. They are kept: the backend hashes
everything a layer's result depends on -- every vertex drawn into it, the layers
drawn into those, and the effect -- and when the hash matches last frame's, the
texture is reused and nothing is drawn or blurred again. A screen whose layers
do not change pays for a textured quad each. A blur wider than a few pixels runs
at half resolution, a wider one on a copy halved again -- down to a sixteenth, so
a `layer.radius` up to 384 pixels -- and textures are pooled by size, with a
layer's box rounded up to 32 pixels so that a layer whose size keeps changing
reuses the same few.

`rdil_render::gpu::last_stats()` says what the last frame did: layers drawn, layers
taken from the cache, and effect passes run.

### Anchors

A child of an Item or a Rectangle can follow lines on its parent or on a sibling
instead of sitting at an x and a y:

```dil
Rectangle {
    height: 88

    Rectangle {
        id: avatar
        width: 48; height: 48
        anchors.left: parent.left
        anchors.leftMargin: 16
        anchors.verticalCenter: parent.verticalCenter
    }
    Text {
        text: "Ada Lovelace"
        anchors.left: avatar.right
        anchors.leftMargin: 12
        anchors.top: avatar.top
    }
    Rectangle {
        width: 44; height: 20
        anchors.top: parent.top
        anchors.right: parent.right
        anchors.margins: 8
    }
}
```

| | |
|---|---|
| lines | `left`, `right`, `horizontalCenter`, `top`, `bottom`, `verticalCenter`, `baseline`, each given `parent.<line>` or `<sibling id>.<line>` on the same axis |
| `fill`, `centerIn` | `parent` or a sibling: all four edges, or both centres |
| margins | `margins`, and `leftMargin`, `rightMargin`, `topMargin` and `bottomMargin`, which win over it on their own edge |
| offsets | `horizontalCenterOffset`, `verticalCenterOffset`, `baselineOffset` |

One anchor on an axis places the item at its own size, and two decide
the size as well -- the item is measured against it, so a wrapping Text wraps at
the width its anchors give. A Text's baseline is where its first line sits;
anything else's is its top. Margins and offsets are lengths and can be bound.

**Lines chosen while running.** A line can be bound as any property is -- a
ternary, nested as deep as wanted, whose branches are lines or `undefined` --
and assigned from a handler:

```dil
Panel : Item {
    property bool wide: true
    Rectangle { id: icon; width: 24; height: 24 }
    Text {
        id: label
        text: "Name"
        anchors.left: wide ? icon.right : undefined
        TapHandler { onTapped: { label.anchors.left = undefined } }
    }
    Text { y: 30; text: label.anchors.left == undefined ? "free" : "after the icon" }
}
```

rdilc lists every line such an edge may follow, each checked as a fixed one is
(the parent or a sibling, on the same axis), and the binding or the assignment
picks one of them while running (an anchor pick); `undefined` takes the edge
off, and the element's own `x` (or `y`) places it again. A handler's write
replaces the binding. An element whose lines are all written plainly
is wired once in its constructor, as before, and costs nothing more. Reading an
edge back, `label.anchors.left`, says whether it follows a line now, which is
what comparing it with `undefined` asks. A state's `AnchorChanges` still changes
lines too, and leaves an edge chosen this way alone unless it names one for it.

**Precedence.** `fill` beats `centerIn`, which beats single edges; left and right
beat a horizontal centre, and top and bottom a vertical one; and anchors beat
`x`, `y`, `width` and `height`. rdilc  builds, and prints a warning
naming whatever lost:

```
ui/main_screen.dil:12:9: warning: 'width' is ignored: its horizontal anchors decide it
```

**Where.** Anchors place a child of an Item or a Rectangle. Inside a layout or
a positioner, which places its children itself, the anchors written
become what that container does with a child:
`anchors.fill: parent` is `Layout.fillWidth` and `Layout.fillHeight` (nothing
in a StackLayout, which fills already); `anchors.centerIn: parent` centres it
(`Layout.alignment` in a layout, `alignment` in a Row, Column or Flow); and a
centre, top or bottom anchor to the parent across a row (left, right or a centre
across a column) is that alignment. Anything else there -- an anchor along the
axis the container places, a margin, an anchor to a sibling -- is a compile
error; so is a target that is neither the parent nor
a sibling, a line on the wrong axis, and an anchor on a component's root, which
is placed wherever the component is used. An element in a repeated block can
follow its parent.

**Order.** Everything placed by x and y goes first, then each anchored child,
once, after any sibling it follows -- whichever order they are written in. A
circle of siblings following each other has no first one, and is an error that
names them:

```
error: anchor cycle: 'a' follows 'b' follows 'a', so neither can be placed first
```

To the layout model an anchored position is a read of the lines it follows, so it
gets levels, pass counts and cycle errors like any other geometry. A child
anchored on an axis does not count toward its parent's size on that axis, since
where it goes comes from that size.

### Positioners

`Row`, `Column`, `Flow` and `Grid` are positioners: each child keeps the
size it measures to, and the positioner only decides where it goes. Nothing is
stretched and no room is shared out -- that is what the layouts are for -- and a
positioner is as big as what it holds unless it is given a size. A child with no
width or no height is left out: it takes no room,
no cell and no spacing, so a section collapsed to `height: 0` leaves no gap. Like
every rdil container they take a background; unlike a layout they do not clip
unless told to.

```dil
Tags : Column {
    property list<string> tags: ["red", "green", "a much longer tag"]

    Flow {
        spacing: 6
        for i in 0..tags.length {
            Row {
                leftPadding: 10; rightPadding: 10; topPadding: 5; bottomPadding: 5
                color: "#2a2a34"; radius: 12
                Text { text: tags[i] }
            }
        }
    }

    Row  { spacing: 6; layoutDirection: Dil.RightToLeft;  Text { text: "a" }  Text { text: "b" } }
    Grid { columns: 3; spacing: 4; horizontalItemAlignment: Grid.AlignHCenter
           for i in 0..6 { Rectangle { width: 20 + i * 4; height: 20 } } }
}
```

- **Row** and **Column** put their children in one line with `spacing` between
  them. Across the line a child sits by its `alignment` -- start, center or end --
  and is measured against the positioner's extent there, so `height: 100%` in a
  Row is the Row's height. A Row takes `layoutDirection`, and right to left it
  starts from its right edge; a Column has none.
- **Flow** is lines that wrap when the next child would not fit: at its width,
  which it fills by default, or at its height with `flow: Flow.TopToBottom`. It
  takes `layoutDirection` too.
- **Grid** has `columns` or `rows` -- four columns when given neither
  -- and each column and row is as big as the largest child in it. `flow:
  Grid.TopToBottom` fills a column before the next; `horizontalItemAlignment` and
  `verticalItemAlignment` place a child inside a cell bigger than it.
- `padding` goes on every side, and `leftPadding`, `rightPadding`, `topPadding`
  and `bottomPadding` override it on theirs.

Inside a positioner `stretch`, `Layout.*`, anchors and `x`/`y` are compile errors,
since each would do nothing; so is `alignment` inside a Flow or a Grid, and
`alignment: "stretch"` in a Row or a Column.

To the layout model a Row's child sits after its siblings, and a Flow's or a
Grid's depends on all of them, as a GridLayout's does; a Flow's height depends on
the width it wraps at, so a binding that reads its `implicitHeight` -- directly,
or through a layout that holds it, such as a `VerticalLayout` around a title and
a Flow of controls -- is read one layout pass later than a fixed size is, the
same "as tall as its lines" rule a wrapping Text follows above. That costs a
real layout pass, not just a frame: whatever reads it has to have been arranged
at least once already, at its real width, for the Flow underneath to have
wrapped for real by the time it is asked again -- something outside it has to
still be changing for a second pass to happen at all, which a screen that
settles once (a titled card of parameters, discovered once and never resized)
may never do on its own; rdilc's own dependency analysis adds the width as a
read of whatever's outside the Flow specifically so this happens automatically,
without needing a real second frame. That, in turn, makes it a genuine layout
cycle for a Flow to supply its own width from a binding that its own
`implicitHeight` feeds back into (`root.implicitHeight: flow.implicitHeight`
where `flow.width: root.width`, both inside the same `root`) -- `root` cannot
be arranged, and so cannot give `flow` a real width, until `root`'s own height
is known, which this binding cannot answer until `flow` has been arranged at
that width. Anchor the Flow to its parent's edges instead of binding its width
to an expression that reads back through the same root, and there is no cycle:
`anchors.left: parent.left; anchors.right: parent.right` carries the same width
without one binding routing through the other's own implicit size. Row and
Column share `crates/rdil-ui/`, and Flow and Grid have a
translation unit each, so a screen that uses none of them links none of their
arranging.

**Spelling.** Alignment, `layoutDirection` and `flow` take rdil's strings or the
constants, written literally: `"end"` or `Dil.AlignRight`, `"rightToLeft"` or
`Dil.RightToLeft`, `"topToBottom"` or `Flow.TopToBottom`. An alignment across a
line has to be for that line's cross axis: in a Row, `Dil.AlignVCenter` and not
`Dil.AlignHCenter`.

### Layout.* and StackLayout

A child of a `VerticalLayout`, a `HorizontalLayout` or a `GridLayout` can say how
it takes part, in these words:

```dil
RowLayout {
    Rectangle { Layout.preferredWidth: 60 }                          // fixed
    Rectangle { Layout.fillWidth: true; Layout.preferredWidth: 40 }  // grows
    Rectangle { Layout.fillWidth: true; Layout.maximumWidth: 80 }    // grows, to 80
    Rectangle { Layout.preferredWidth: 50; Layout.margins: 4 }
}
```

| | |
|---|---|
| `Layout.fillWidth`, `fillHeight` | true: grow into room to spare and give room back when there is too little, between the minimum and the maximum; false: keep the preferred size |
| `Layout.preferredWidth`, `preferredHeight` | the size before any room is shared, in place of what the child measures to |
| `Layout.minimumWidth`, `maximumWidth`, `minimumHeight`, `maximumHeight` | the limits |
| `Layout.horizontalStretchFactor`, `verticalStretchFactor` | how room to spare is shared among the children that fill, once any child of the layout gives one (below) |
| `Layout.margins`, and `leftMargin`, `rightMargin`, `topMargin`, `bottomMargin` over it | room around the child, taken as part of its share |
| `Layout.alignment` | flags, one per axis, joined with `\|`: `Dil.AlignRight \| Dil.AlignVCenter`; or a word, across the layout |
| `Layout.row`, `Layout.column` | the cell, in a GridLayout; children without one flow into the cells left |
| `Layout.rowSpan`, `columnSpan` | as before |

A child that writes none of these places exactly as it always has: across a
layout it fills by `alignment`, and along it room goes by `stretch`. Where one is
written, the sharing rules apply. Room to spare is shared among the children that fill
-- equally, or by `stretch` when they have one -- and a child that reaches its
maximum stops there while the rest of its share goes to the others. When there is
too little, the fillers give room back, each in proportion to how far it is above
its minimum, and anything still over is clipped. `fillWidth: false` keeps the
preferred width even when `stretch` is set. Across a box layout,
`Layout.alignment`'s flag for that axis is the one used; a GridLayout uses both,
and gives height it has to spare to the rows holding a child that fills its height.

Once any child gives a `Layout.horizontalStretchFactor` above 0 (along a row; a
`verticalStretchFactor` down a column), room to spare is shared by the factors,
as a CSS flex line shares it: the filling children that have one aim at sizes in
proportion to them, none going below its preferred size or above its maximum --
one that would is fixed there and the rest is shared again. A child with no
factor, or 0, keeps its preferred size. A factor needs `Layout.fillWidth`
(`fillHeight`) as well. In a GridLayout a column takes the largest factor among
its children, and a row likewise.

These live in a `LayoutAttached` the component holds beside the element, and
only a child that writes one has it. `Layout.fillWidth` cannot be read back, since
at run time it can also be "not written". To the layout model fill, preferred
sizes, margins and cells are inputs like `width`, and a child that fills depends
on its siblings' sizes as one that stretches does.

**StackLayout** holds pages in one place and shows the one at `currentIndex`:

```dil
Pages : Item {
    id: root
    property int page: 0

    StackLayout {
        currentIndex: root.page
        VerticalLayout { Text { text: "first" } }
        VerticalLayout { Text { text: "second" } }
    }
}
```

It is as big as its largest child, and lays out only the page it shows: another
page is laid out when it is shown, so its geometry is where it was last laid out
-- nowhere, if it never was. Its bindings keep running while it is hidden, as
pages do. Only the current page is painted, tapped and ticked -- a ScrollView on
a hidden page does not follow a drag on the one in front. `stretch`,
`alignment` and `Layout.*` on its children are compile errors. `count` is how
many pages it has, read back each frame, so a repeated block's copies count. It
is its own translation unit, `crates/rdil-ui/`.

**Reading them back.** `Layout.fillWidth` and `Layout.fillHeight` read as
them: what was written, or false -- save a nested layout's, which fills where
something inside it does. `LayoutMirroring.enabled` reads the effective value,
inherited from what holds the element. `layoutDirection` and `flow`, which take
only a literal, read as that literal's number, compared with `Dil.LeftToRight`,
`Dil.RightToLeft`, `Flow.LeftToRight`, `Flow.TopToBottom` (or `Grid.`'s).

### Mirroring and right to left

`LayoutMirroring.enabled` mirrors an element's layout, and
`LayoutMirroring.childrenInherit` hands that down to everything beneath it that
does not say otherwise -- attached properties, passed down this way:

```dil
MainScreen : VerticalLayout {
    property bool flipped: false
    LayoutMirroring.enabled: flipped
    LayoutMirroring.childrenInherit: true
    // ...
}
```

Mirrored, a row runs from its right edge, a column's start alignment is at its
right, a grid's first column is the rightmost, a Flow's lines start at the right,
and an anchored element swaps left and right -- which of its edges follows, the
line it follows, and the margins -- and turns its horizontal centre offset round.
A position given by `x` stays where it is. `layoutDirection:
Dil.RightToLeft` on a layout or a positioner asks for the same arrangement without
mirroring anything else, and a mirrored right-to-left layout runs left to right
again.

Mirroring is worked out as the screen is arranged: each container hands every
child what it inherits before placing it, so turning it on costs one layout pass.
To the layout model, every child's position reads the mirroring settings of
itself and of everything above it. `LayoutMirroring.enabled` cannot be read back,
since at run time it can also be "not written". A `Text` or text field's own
written alignment is mirrored with it (`AlignLeft` is the right edge of a mirrored
one); left unwritten it follows each paragraph's direction, see
[Complex text](#complex-text). The glyphs themselves are not flipped, but the
brackets of a right-to-left paragraph are. A right-to-left language turns mirroring
on for every screen that does not say otherwise; see [Translations](#translations).

The controls follow it: a control's `mirrored` is its layout's
mirroring -- `LayoutMirroring` written above it and handed down, or the language's
direction where nothing is written -- so a part that writes
`LayoutMirroring.enabled: false` keeps its controls as they are in a right-to-left
language, and one that writes `true` turns them over in any language. A popup is a
tree of its own, which nothing hands mirroring: a Menu, a Dialog and what is in
them take the language's direction, as `Popup.mirrored` does. A horizontal
Slider, a RangeSlider and a ProgressBar run from the right, Left and Right
trading places on the sliders; a Switch is on at its left; a DelayButton fills
from the right; the TabBar's line follows the tab the mirrored row put at the
right; a SwipeView's next page is to the left; a StackView pushes in from the
left; and a TextField's floating label sits at the right. A screen's own art
given to a slot is not turned over -- it reads `visualPosition`.

### Pointer input

Every pointer reaches rdil as a raw event from the host -- on Android each finger of
a motion event, in the preview the mouse and scripted gestures -- and is routed
through the element tree routed this way, before anything recomputes:

- A press is offered to the handlers under it from the top down: children before
  their parent, a higher `z` before a lower one, later siblings before earlier ones.
- `onClicked` is a tap handler on its element. It takes the press, so a tap where
  items overlap reaches only the one on top, and it fires when the finger lifts
  inside the element without having travelled further than the drag threshold,
  8 dp.
- A ScrollView hears every press inside it, even one a child took, and takes the
  gesture over once it travels past the threshold along its axis. Once it is
  moving its content it keeps the gesture, so of two nested ScrollViews the inner
  one wins -- unless its content is already at the end it is being dragged
  towards, and then the drag goes to the one around it. A drag across a
  ScrollView's axis is never its own. A finger on content that is still coasting
  stops it, and taps nothing.
- The wheel goes to the innermost ScrollView under the pointer that can still move
  that way.
- `enabled: false` keeps every pointer out of an element and everything in it; a
  press there goes to whatever lies beneath. Read back, `enabled` is the effective one
  effective value -- false inside anything disabled, including whatever holds a
  component from outside it -- which no compile-time graph can see, so each
  element whose `enabled` is read is polled once a frame, as a scroll position is.
- `visible` reads back the same way: false when the element is
  hidden, when anything holding it is, or when it is a page the StackLayout,
  SwipeView or StackView holding it is not showing. Writing it writes that
  element's own flag, which is what layout asks; reading it is what a control
  uses to stop working while nobody can see it --

  ```dil fragment
  NumberAnimation on sweep { running: art.indeterminate && art.visible }
  ```

  which is how the controls' busy indicator and progress bar stop animating on
  a page that is not up, and why an app with nothing moving on screen draws
  nothing at all.

```dil
Stack : Item {
    property int  backTaps: 0
    property int  frontTaps: 0
    property bool frontEnabled: true

    height: 92
    Rectangle { width: 200; height: 88; color: "#2a2a34"; onClicked: { backTaps += 1 } }
    Rectangle {
        x: 110; y: 24; z: 1; width: 200; height: 64
        enabled: frontEnabled
        color: enabled ? "#7a5af0" : "#3a3a48"
        onClicked: { frontTaps += 1 }
    }
}
```

A host feeds input through `crates/rdil-ui/src/input.rs`. On Android it is one call
in the input callback:

```rust
// rdil-host-android does this itself (crates/rdil-host-android/src/input.rs): every
// motion event goes to the screen, as DIL's dil::android::forward_motion(); an app writes
// nothing. Keys go through the key path: see Keyboard and focus.
```

Any other host calls `rdil_ui::input::press()`, `move()`, `release()`, `cancel()` and
`wheel()` with surface pixels and a timestamp, and `rdil_ui::input::reset()` when it
stops showing rdil in the middle of a gesture.

### Pointer handlers

The pointer handlers, each written inside the element it watches. A handler is
not part of the picture: it takes no room, paints nothing, and hears presses on its
element's rectangle, grown by `margin`. It may sit inside anything, a Text or an
Image included.

```dil
Taps : Rectangle {
    property int taps: 0
    property int doubles: 0
    property int holds: 0

    height: 92
    color: card.pressed ? "#4a3a8a" : "#24242e"

    TapHandler {
        id: card
        longPressThreshold: 500
        onTapped:       { taps += 1 }
        onDoubleTapped: { doubles += 1 }
        onLongPressed:  { holds += 1 }
    }
}
```

| | properties | reports | signals |
|---|---|---|---|
| every handler | `enabled`, `margin`, `acceptedButtons` | | |
| `TapHandler` | `gesturePolicy`, `longPressThreshold` (in ms, not seconds; 800 by default, 400 for `onClicked`'s; a hold past it is a long press and no tap), `doubleTapInterval` (ms) | `pressed`, `tapCount`, `timeHeld` | `onTapped`, `onDoubleTapped`, `onLongPressed`, `onPressedChanged` |
| `DragHandler` | `target`, `xAxis.enabled`, `yAxis.enabled`, `xAxis.minimum`/`maximum`, `yAxis.minimum`/`maximum`, `dragThreshold` | `active`, `translation.x/y`, `activeTranslation.x/y`, `centroid.x/y` (also `centroid.position.x/y`), `centroid.velocity.x/y` (dp a second: how the point was moving, held at release for a fling) | `onActiveChanged`, `onTranslationChanged` |
| `PinchHandler` | `target`, `minimumScale`, `maximumScale`, `minimumRotation`, `maximumRotation`, `minimumPointCount`, `maximumPointCount` (2 and 2 by default, up to 10), `xAxis`/`yAxis` as a DragHandler's | `active`, `scale`, `activeScale`, `rotation`, `activeRotation`, `translation.x/y`, `centroid.x/y`, `pointCount` | `onActiveChanged`, `onUpdated` |
| `WheelHandler` | `orientation`, `invertible`, `accepts`, `acceptedModifiers` (the keys that must be held, exactly,; a turn with others passes on to what is beneath: `Dil.ControlModifier` zooms on Ctrl+wheel while the plain wheel scrolls. Written inside a ListView or GridView it sits on the view and hears the wheel before the view scrolls) | `rotation` | `onWheel` (`deltaX`, `deltaY`, `x`, `y`) |
| `HoverHandler` | `cursorShape` (as a MouseArea's) | `hovered`, `point.x/y` | `onHoveredChanged` |

What a handler reports is written by a finger, never by a binding, so it cannot be
given a value or assigned; a binding that reads it is recomputed from a slot polled
once a frame, as a ScrollView's offset is. Lengths come back in dp. A handler has no
geometry of its own, and reading `width` on one is an error that says to read its
element's.

`gesturePolicy` is `TapHandler.DragThreshold` (the default: moving past 8 dp gives
the finger up, so a list underneath can scroll), `WithinBounds`,
`ReleaseWithinBounds` or `DragWithinBounds`, written literally. A TapHandler takes
part in a press without claiming it, so two stacked ones both tap;
`onClicked` on an element is the same handler set to claim the press, so only the
top one does.

With the default policy the tap also survives something else taking the press:
a TapHandler over a MouseArea that accepts it -- a button over a popup's dimmed
backdrop -- still taps on release, and the MouseArea hears its click too, as in
What does cancel it is its own element or one around it taking the gesture
over, which is how a press on a list still coasting stops the list and taps
nothing. A TapHandler that should keep the press to itself says so with
`gesturePolicy: TapHandler.ReleaseWithinBounds` (or `WithinBounds`), which takes
the press at once, so nothing under it hears it.

**`target`.** A DragHandler and a PinchHandler move their `target`,
which is the item they are in unless they name another (`target: card`, or
`parent`, which is that item too):

```dil
Rectangle {
    x: 4; y: 4; width: 80; height: 40
    DragHandler { xAxis.minimum: 0; xAxis.maximum: 200 }   // drags this Rectangle
}
Rectangle {
    width: 80; height: 80
    PinchHandler { minimumScale: 0.6; maximumScale: 2.5 }   // scales and turns it
}
```

A drag moves the target from where it was as the drag began, by the drag, within
`xAxis`/`yAxis`'s `minimum` and `maximum` (dp, in its parent) on the axes that are
`enabled`. A pinch sets the target's `scale` and `rotation` (within the limits) about
its `transformOrigin`, and moves it so the point that was under the fingers stays
under them. The limits are on the target's scale and rotation as they are when
the pinch begins -- one the app set (a "Reset zoom") counts -- and are held step
by step: fingers opened past `maximumScale` shrink the target again as
soon as they close. Each move is an assignment to the target's `x` and `y` (and `scale`
and `rotation`), the same as a handler's own: a binding it had is replaced, as
any property is, a `Behavior` on it animates it, and whatever reads it hears it. rdilc
does this with a listener of its own on the handler, written only where a
handler has a target.

`target: null` moves nothing: the screen binds what the handler reports itself,
which is what to write when the item's geometry follows something else:

```dil
Rectangle {
    x: 4 + chipDrag.translation.x
    y: 4 + chipDrag.translation.y
    DragHandler { id: chipDrag; target: null }
}
```

A DragHandler
watches a press passively and claims it only once it has moved past its threshold
along an axis it follows, so a ScrollView underneath still scrolls a drag along
itself and the handler takes a drag across it.

HoverHandler and WheelHandler hear only what hovers or turns -- a mouse, a stylus, a
trackpad -- which a phone's touch screen never produces. A screen that highlights on
hover is right on both: on a phone `hovered` is simply always false.

### Flickable

Flickable: content bigger than the room it is given, dragged and flicked.
Its children are placed as an Item places them, in the content's own
coordinates, which move by `contentX` and `contentY`.

```dil
Panel : VerticalLayout {
    Flickable {
        id: panel
        height: 180
        clip: true
        boundsBehavior: Flickable.DragAndOvershootBounds
        contentHeight: column.height + 20

        ScrollBar.vertical: ScrollBar { policy: ScrollBar.AlwaysOn; width: 4 }

        Column { id: column; for i in 0..20 { Rectangle { width: 300; height: 40 } } }
    }
    Text { text: "{Math.round(panel.contentY)} of {Math.round(panel.contentHeight)}, end {panel.atYEnd}" }
}
```

| | |
|---|---|
| `contentWidth`, `contentHeight` | how big the content is; not written, how far the children reach |
| `boundsBehavior` | `Flickable.StopAtBounds`, `DragOverBounds`, `OvershootBounds` or `DragAndOvershootBounds` (the default) |
| `flickableDirection` | `Flickable.AutoFlickDirection` (the default: along each axis where the content is not the viewport's size), `HorizontalFlick`, `VerticalFlick`, `HorizontalAndVerticalFlick` |
| `maximumFlickVelocity`, `minimumFlickVelocity` | dp per second: 8000 and 50, ViewConfiguration's. A lift slower than the minimum throws nothing; a faster one is clamped to the maximum |
| `flickDeceleration` | dp per second squared, 1500. Read only by an axis that has left the Android curve -- see `friction` below -- since the curve itself says how a flick slows || `friction` | 0 by default: a flick coasts along Android's fling curve. Above 0, the axis leaves the curve and loses that share of its speed each second instead |
| `interactive` | false: no finger or wheel moves it, and a handler still can |
| `clip` | false by default |

It reports `contentX`, `contentY`, `atXBeginning`, `atXEnd`, `atYBeginning`,
`atYEnd`, `moving`, `movingHorizontally`, `movingVertically`, `flicking` and its two
axes, `dragging` and its two axes, `horizontalVelocity`, `verticalVelocity`, and
`visibleArea.xPosition`, `widthRatio`, `yPosition` and `heightRatio`. `contentX`
and `contentY` are bound or assigned as usual: a binding (`contentY:
list.selectedY - 40`) moves the content when what it reads changes, and a finger
moves it in between without undoing the binding; a handler's assignment moves it
and replaces the binding; a `Behavior on contentY` animates either. The rest are
read only. `contentWidth` and `contentHeight` read back as the content's size,
written or measured.

A flick coasts along Android's fling curve -- `android.widget.OverScroller`'s
spline, friction and all -- so the content comes to rest where a Java list would
rather than where a constant deceleration would put it, and the speed it is
thrown with is fitted through the last tenth of a second of the gesture the way
Android's `VelocityTracker` fits it. Which of the two axes a drag belongs to is
decided at the touch slop, as `ItemTouchHelper` decides it: the axis the finger
has gone furthest along wins, and a Flickable that cannot move along that axis
leaves the gesture alone -- which is what lets a row inside a list be swiped
sideways. A drag that starts across and comes round still scrolls.

Pulled past an end where `boundsBehavior` lets a finger do it, the content follows
at half the finger's speed; thrown past one where it lets a flick carry it, it is
braked hard. Either way it springs back once let go, and never goes more than 150 dp
past. A Flickable takes the room it is given and measures to nothing on its own:
give it a height, a `stretch` or anchors. Across an axis it cannot run on, its
children are given the viewport's width, so a column fills it.

What is inside keeps its own size whatever `contentWidth` and `contentHeight` say,
as a content item never shortens what it holds: `contentHeight: col.height`
reads the column's real height even when it was first worked out while the page
was hidden.

`contentWidth` and `contentHeight` are not layout for what surrounds the Flickable,
which is why `contentHeight: column.height + 20` is no cycle: a change re-places
the content in the frame it happens, without a layout pass.

A drag stays inside a Flickable that may be pulled past its ends;
with `StopAtBounds` or `OvershootBounds`, a drag towards an end it is already at
goes to the list around it, as a ScrollView's does.

**ScrollView** is a Flickable too, with rdil's own names: one child, one axis,
`offset` for the position, `contentWidth` and `contentHeight`, and stopping at its
ends. It reports everything a Flickable reports, takes `interactive`, and takes a
scroll bar.

### ScrollBar and ScrollIndicator

Attached to a Flickable or a ScrollView in the object form:

```dil fragment
ScrollBar.vertical: ScrollBar { policy: ScrollBar.AsNeeded; width: 6 }
ScrollIndicator.horizontal: ScrollIndicator { }
```

A bar sits along the viewport's right edge, or its bottom one, over the content.
Its handle shows how much of the content is in view and where; it can be dragged,
and a finger on the track brings the handle to it. It takes `policy`
(`ScrollBar.AsNeeded`, the default: shown while the content moves or the bar is
held, and faded shortly after; `AlwaysOn`; `AlwaysOff`), `interactive`, `color`,
`pressedColor`, `trackColor`, `minimumSize` (the handle's least length, a share of
the track), `padding`, and its thickness as `width` on a vertical bar or `height` on
a horizontal one -- 6 dp unless given. It reports `active`, `pressed`, `size` and
`position`. A ScrollIndicator is the same thing that only shows: 4 dp, and nothing
can take hold of it. A bar's geometry is its Flickable's to decide, and cannot be
read.

### MouseArea

MouseArea, which is an Item rather than a handler: it is placed and sized like
one, holds children like one, and a pointer inside it is its own.

```dil
Pad : MouseArea {
    property int  clicks: 0
    property real lastX: 0
    property int  holds: 0
    property real notches: 0

    id: pad
    height: 68
    hoverEnabled: true
    acceptedButtons: Dil.LeftButton | Dil.RightButton
    onClicked:       { clicks += 1; lastX = x }
    onPressAndHold:  { holds += 1 }
    onWheel:         { notches += deltaY }

    Rectangle {
        anchors.fill: parent
        color: pad.pressed ? "#7a5af0" : pad.containsMouse ? "#3a3a48" : "#24242e"
    }
}
```

It takes `hoverEnabled`, `acceptedButtons`, `preventStealing`,
`propagateComposedEvents`, `scrollGestureEnabled`, `pressAndHoldInterval` (400 ms by
default -- half the common 800), `doubleClickInterval` and `cursorShape` (`Dil.SizeHorCursor`
and the rest of Dil.CursorShape: the pointer's shape over the area, hover-enabled or
not, kept while a press it took is held; the topmost area or HoverHandler under the
pointer that names one wins. Shown by the desktop hosts: Windows, Linux and the Mac.
A `TextInput` and a `TextEdit` name the I-beam themselves where a mouse edits or
selects, a text's link the hand when the element has `onLinkActivated`, and a header
view's edge the split arrows when it can be dragged; an area above them that names a
shape still wins.
`rdil_ui::input::cursor_shape()` says what a frame found); reports `pressed`, `containsMouse`, `containsPress`,
`pressedButtons`, `mouseX` and `mouseY`, and -- rdil's own --
`velocityX` and `velocityY`, how fast the pointer was moving in dp a second as
it last reported, in the area's own axes as `mouseX` and `mouseY` are, which is what something settling by how the finger left is
finished with (a Drawer flings open on it); and has `onPressed`, `onReleased`,
`onClicked`, `onDoubleClicked`, `onPressAndHold` and `onPositionChanged`, each with
`x`, `y` and `button` in scope -- `x` and `y` in dp from the area's corner, like
`mouseX` and everything else read back, and `onEntered`, `onExited`, `onCanceled` and
`onWheel`. A press-and-hold is not also a click when there is an
`onPressAndHold` to hear it; with none, the hold is never timed and a
long press clicks when it lets go.

An area follows one pointer at a time. A second finger landing on an area that
already holds a press is taken and ignored: it does not go through to what lies
behind, so a button that is held, or a slider being dragged, covers what is under
it for every finger (as controls do). Two things still hear it: an area with
`propagateComposedEvents`, which hands on what it does not keep anyway, and a
`PinchHandler` underneath, whose second finger it may be -- two fingers on a canvas
an area covers still pinch. Two areas side by side each take a finger of their own.

`mouse.accepted` has no event object to live on, so it is a property:
`accepted` is true again before each press, and `onPressed: { accepted = false }`
lets the press through to whatever is underneath.

`propagateComposedEvents: true` lets a click, a double click or a press-and-hold go
on to the areas under the pointer: one this area has no handler for
goes straight on, and one its handler turns down with `accepted = false` does
too. Each area under the point that takes the button and has the handler hears
it, from the top down, until one keeps it (which it does unless it says
`accepted = false` in turn). A hold that some area kept is not also a click.

**Hovering.** With `hoverEnabled: true` an area follows a mouse that has no
button down: `containsMouse`, `onEntered`, `onExited`. Such an area
keeps the hover from what it covers -- an area drawn under it that is not one
of those holding it is not hovered, so a card under a button lights up only
where the button is not (every control is such an area). An area without
`hoverEnabled`, and a `HoverHandler`, hide nothing. What the pointer leaves
hears `onExited` before what it enters hears `onEntered` (elsewhere they are often said
the other way round), so `onExited: { hovered = -1 }` beside `onEntered: {
hovered = index }` works. While a button is held and an area has the press,
nothing else is hovered; a press that nothing took still hovers what the mouse
passes over. The area that holds the press says for itself whether the pointer
is inside it.

`drag` group moves an item with the press: `drag.target` (an id, or
`parent`), `drag.axis` (`Drag.XAxis`, `Drag.YAxis`, `Drag.XAndYAxis`),
`drag.minimumX`… `drag.maximumY`, `drag.threshold`, `drag.smoothed` (true: the
item starts from where it is once the drag starts, rather than jumping by the
threshold), `drag.filterChildren` (a press a MouseArea inside this one took is
watched as well, and becomes this one's drag once it passes the threshold; the
inner area hears `onCanceled`, and a tap is still its click) and `drag.active`
read back. The item's `x` and `y` are written as a DragHandler writes its
target's, replacing their bindings.

### MultiPointTouchArea

A multi-finger touch area: an Item, like MouseArea, but
grabbing every point inside it up to `maximumTouchPoints` rather than just
one -- a keyboard's chords and glissando, a drum pad's multi-finger hits, and
anything else genuinely simultaneous, which MouseArea's one point cannot give.

```dil
Pad : MultiPointTouchArea {
    id: root
    property int live: 0
    function hit(id: int) { }
    anchors.fill: parent
    mouseEnabled: true
    minimumTouchPoints: 1
    maximumTouchPoints: 10

    onPressed:      { for (var i = 0; i < points.length; i++) { root.hit(points[i].pointId) } }
    onTouchUpdated: { root.live = points.length }
    onReleased:     { root.live = points.length }
    onCanceled:     { root.live = 0 }
}
```

`mouseEnabled` makes a mouse press count as one more touch point, which is
what lets the desktop preview drive it at all; `minimumTouchPoints` is
accepted but not enforced. Every signal carries `points: list<TouchPoint>`
(`pointId`, `x`, `y`, `pressed`, `startX`, `startY`, `previousX`,
`previousY`, dp from the area's corner), referenced bare inside the handler
body -- `points`, `points.length`, `points[i].x` -- the same way a
MouseArea's `x`/`y`/`button` are, with no `(points) =>` parameter needed.

The four signals are these shapes: `onPressed` carries only the
newly-pressed point(s) this event; `onTouchUpdated` carries *every* point
currently held, after a press, a move, **or** a release -- so a screen that
rebuilds its whole "what's sounding" set from `onTouchUpdated` alone (diffing
it against what it held last) gets release handling for free, with no
`onReleased` of its own, which is exactly the convention a keyboard of momentary notes
relies on. `onReleased` and
`onCanceled` carry the point(s) that just left; a canceled point does **not**
appear in a following `onTouchUpdated` (a cancel is the platform
taking the gesture away, not a normal release), so a screen that only wires
`onTouchUpdated` will leave whatever a cancel interrupted stuck "on" --
An app's own Keyboard accepts this, as the original app does,
documented at the MIUI three-finger-gesture note in its source.

### Drag and drop

`Drag.active` starts a drag, `Drag.drop()` is what makes letting go
a drop, and letting `Drag.active` go false without it cancels.

```dil
Fruit : Item {
    property int dropped: 0

    Rectangle {
        id: chip
        z: 1
        x: 4 + chipDrag.translation.x
        y: 4 + chipDrag.translation.y
        width: 92; height: 40
        Drag.keys: ["fruit"]
        Drag.hotSpot.x: 46
        Drag.hotSpot.y: 20
        Drag.active: chipDrag.active

        DragHandler {
            id: chipDrag
            target: null   // x and y follow its translation
            onActiveChanged: { if !chipDrag.active { chip.Drag.drop() } }
        }
    }

    DropArea {
        id: basket
        y: 80; width: 200; height: 80
        keys: ["fruit"]
        onDropped: { dropped += 1 }
        Rectangle { anchors.fill: parent; color: basket.containsDrag ? "#2a8a5a" : "#1d1d26" }
    }
}
```

`Drag.*` goes on any element: `active`, `keys` and `hotSpot.x`/`hotSpot.y`, the
point that has to be over a DropArea, from the element's corner. `Drag.drop()` and
`Drag.cancel()` are handler-only, written on an element by its id or bare inside a
handler on it. A DropArea is an Item that takes `keys` -- none means anything --
reports `containsDrag`, and has `onEntered` and `onPositionChanged` with `x` and `y`
in scope, `onExited`, and `onDropped` with where the drop landed. A drop lands at
the end of the frame it was asked for in, once the dragged thing has been laid out
where the screen shows it.

**From other apps.** Files and text dragged in from Explorer, Finder, a Linux file
manager or an editor land on a DropArea that names **no** `keys` (one with keys is
for the app's own drags only). `containsDrag` is true while the drag hovers, and
the drop fires `onDropped`, then `onDroppedFiles` with `paths` (local paths) or
`onDroppedText` with `text`:

```dil
Dropped : Item {
    property list<string> files: []
    property string note: ""
    DropArea {
        anchors.fill: parent
        onDroppedFiles: { files = paths }
        onDroppedText: { note = text }
    }
}
```

It works on Windows (OLE `IDropTarget`), macOS (`NSDraggingDestination`) and
Linux (XDND on X11, the data device on Wayland), on the main window and on each
Window element's own window, and in the preview. Phones take no drops from other
apps -- a share sheet is how they hand things over (see "Links, shares and
drops").

**Out to other apps.** `Drag.dragType: Drag.Automatic` makes a drag the
platform's as it starts: it can leave the window, carrying
`Drag.mimeData` -- a `map<string, string>`, or the short `{ "text/plain": s }`
literal -- and `Drag.urls`:

```dil
Rectangle {
    id: note
    width: 120; height: 48
    Drag.dragType: Drag.Automatic
    Drag.mimeData: { "text/plain": "Buy figs", "text/html": "<b>Buy</b> figs" }
    Drag.urls: ["file:///home/me/list.txt"]
    Drag.active: grab.active
    DragHandler { id: grab; target: null }
}
```

Let go over Notepad, a browser, Finder or a file manager, they take what they
understand: text/plain as text, text/html as HTML, a file URL as the file,
another URL as a link, any other MIME type under its own name. Back over one of
the app's own windows it is still the app's drag, and lands on a DropArea whose
`keys` name one of the MIME types it carries -- the rule for a drag that is not
internal (`Drag.keys` are an internal drag's) -- with `onDroppedText` and
`onDroppedFiles` as another app's would. While the platform has it, `Drag.drop()`
and writing `Drag.active` change nothing; `Drag.active` goes false when it ends,
dropped or not. `Drag.None` (the default) and `Drag.Internal` keep the drag in the
app. Windows runs it through OLE's `DoDragDrop`, the Mac an `NSDraggingSession`,
X11 XDND, Wayland the data device and Android `View.startDragAndDrop` (global,
its content: URIs readable by whoever takes them -- a file under the files
directory goes as the FileProvider's, so the app needs `file_provider`). Where
the platform cannot start one (a touch on X11, a host with none), the drag stays
in the app.

**Copy, move or link.** The drop actions are numbered (`Dil.CopyAction` 1,
`Dil.MoveAction` 2, `Dil.LinkAction` 4, `Dil.IgnoreAction` 0). A drag says what it
allows and what it proposes; the keys held change the proposal -- Ctrl copies,
Shift moves, Ctrl+Shift or Alt links -- among what it allows. A DropArea's
`onEntered`, `onPositionChanged` and `onDropped`, written with the event
parameter, read it and may take it with another action or refuse it; and the
dragged element hears how it ended:

```dil fragment
Rectangle {
    id: card
    Drag.active: grab.active
    Drag.supportedActions: Dil.CopyAction | Dil.MoveAction
    Drag.proposedAction: Dil.MoveAction
    Drag.onDragFinished: (dropAction) => { if dropAction == Dil.MoveAction { root.removeCard() } }
    DragHandler { id: grab; target: null; onActiveChanged: { if !grab.active { card.Drag.drop() } } }
}
DropArea {
    onEntered: (drag) => { if drag.proposedAction == Dil.LinkAction { drag.accepted = false } }
    onDropped: (drop) => { if drop.x > 100 { drop.accept(Dil.CopyAction) } else { drop.acceptProposedAction() } }
}
```

The event's members are the area's while it hears the drag: `drag.x`, `drag.y`,
`drag.action` (the area's `dropAction`, read and written), `drag.accepted`
(`dropAccepted`), `drag.supportedActions`, `drag.proposedAction`, `accept(action)`,
`accept()` and `acceptProposedAction()`. Another app's drag proposes a copy, and
what Ctrl and Shift say; an area that would do otherwise with no key held says so
with `preferredAction` (a file manager's folder: `Dil.MoveAction` for files of its
own volume, which it knows from `cx.tree.external_drag_files()` where the host reads
them before the drop), and that is proposed there instead. Not accepted, the area does not take the
drag (the pointer says so over another app's) and a drop does nothing.
`Drag.onDragFinished` is for an Automatic drag; rdil says it after an
Internal drag's `Drag.drop()` too (Dil.IgnoreAction when nothing took it). On
Windows the actions are OLE's effects: an Automatic drag offers what it allows,
another app's drag over a DropArea is told what the area takes -- except that
another app's files taken with MoveAction are told *copied*: the drop lands at the
next frame, after the other app's DoDragDrop has returned, and a source told
"moved" deletes its files then. The app that accepts a move moves them itself.

An app that does drag and drop the shell's way instead (Files) hands rdil its own
`IDropTarget` for each window (`rdil_ui::desktop::win32::set_drop_target_maker`) and
runs its own drag loop where rdil runs an Automatic one (`run_modal_drag`); see
`crates/rdil-ui/src/drop.rs`.

**A mouse drag on a list.** A Flickable (ListView, GridView, TableView, TreeView)
scrolls when the mouse drags it. `acceptedButtons`  says
with which buttons; `Dil.NoButton` leaves mouse drags to what is inside -- rows
dragged out of a file list -- while the wheel and a finger still scroll it.

A DragHandler's `centroid.position` (and `centroid.x`, `centroid.y`) is in its
parent item's own coordinates; `centroid.scenePosition` is the
window's. (Until 2026-11-16 rdil gave the window's for both.)
`centroid.pressPosition` is where the point went down, in the parent item too:
what an `onActiveChanged` reads to know what was pressed. Do not work it out as
`centroid - translation` -- by the time the drag is active the centroid is the
threshold away from the press, and `translation` carries across drags.

### Keyboard and focus

Keys reach rdil the way they reach a desktop toolkit's scene. One item has **active focus**; a
key goes to it first and then to each item holding it, until a handler accepts it.

- `focus: true` asks for focus within the nearest `FocusScope` holding the
  element, or within the whole screen when none does. One item in a scope has
  focus -- the last to ask -- and the rest read `focus` as false. Focus is taken,
  not queued: an item that lost it does not get it back when the winner lets go.
  Assigned in a handler, `focus = true` asks again.
- Active focus is found from the top: the item with focus in the screen's scope,
  and if that is a FocusScope, the one with focus inside it, and so on down.
  `activeFocus` is true on that item and on each FocusScope it was found through.
  An item that is hidden, disabled, or on a StackLayout page not shown keeps
  `focus` but not active focus -- the scope it is in keeps that -- and has it back
  once it is shown or enabled again.
- `forceActiveFocus()` gives an element focus, and every FocusScope above it too.
  Written alone in a handler, it is the element the handler is on.
- A control whose focus goes to an item inside it -- a TextField, whose editor is
  the TextInput it holds -- has `activeFocus` when that item has it, as a
  TextField, which is the editor, does.
- `item.mapToGlobal(x, y)` is a point in the item's own dp as a point on the
  screen (dp, from its top left corner), and `mapFromGlobal(x, y)` the other way
  -- what `menu.popup(item, x, y)` does for you from where a row was pressed. Where the
  item is now, so only a handler may ask. Both go through the `scale` and
  `rotation` of the item and of what holds it: the point is where
  the item is drawn. What a control opens over the page -- a ComboBox's list, a
  Menu, a ToolTip, a field's selection handles -- is placed the same way, beside
  the control as drawn; the popup itself is not scaled with it (it is not
  either).
- `activeFocusOnTab: true` puts an element in the tab chain, which is tree order.
  Tab and Backtab (Shift+Tab) that nothing accepts move focus along it, past what
  is hidden or disabled, and round from the end to the start. With Ctrl or Alt
  held they are ordinary keys.

`focus` and `activeFocus` are polled once a frame, as `enabled` is, and `focus`
cannot be changed by a state.

**Keys.** `Keys.onPressed`, `Keys.onReleased`, and a handler for each key:
`Keys.onLeftPressed`, `Keys.onReturnPressed`, `Keys.onDigit5Pressed`,
`Keys.onBackPressed`, `Keys.onVolumeUpPressed` and the rest of the list. A
handler sees the key by name -- `key` and `modifiers`, which compare with the
names (`Dil.Key_Left`, `Dil.Key_Space`, `Dil.ControlModifier`), `text`,
`isAutoRepeat` and `count` -- and `accepted` is the one name it may assign. As in
A handler for one key starts with the key accepted, and `Keys.onPressed`
hears it only if that handler set `accepted = false`; `onPressed` and
`onReleased` start with it not accepted. A key nobody accepts goes on to the item
holding this one. `Keys.enabled: false` passes the element's handlers over.

```dil
Cells : FocusScope {
    property int presses: 0

    id: cells
    focus: true
    width: 120
    height: 44
    Keys.onPressed: {
        if (key == Dil.Key_Space && modifiers == Dil.NoModifier) {
            presses += 1
            accepted = true
        }
    }

    Row {
        spacing: 8
        Rectangle {
            id: a
            width: 56; height: 44
            focus: true
            activeFocusOnTab: true
            KeyNavigation.right: b
            color: activeFocus ? "#7a5af0" : "#2a2a34"
            onClicked: { forceActiveFocus() }
        }
        Rectangle {
            id: b
            width: 56; height: 44
            activeFocusOnTab: true
            KeyNavigation.left: a
            color: activeFocus ? "#7a5af0" : "#2a2a34"
            onClicked: { forceActiveFocus() }
        }
    }
}
```

`modifiers` is a mask: `(modifiers & Dil.ControlModifier) != 0` asks
whether Ctrl is held whatever else is, and `modifiers == Dil.ControlModifier`
whether it is held alone.

**KeyNavigation.** `KeyNavigation.left`, `right`, `up`, `down`, `tab` and
`backtab` each name an element, written literally: `parent`, the component's
root, or any element with an id that is not inside a repeated block this one is
not in. The key moves focus there, as `forceActiveFocus()` does, and is accepted,
and so is its release. Mirrored, left and right trade places. A target that is
hidden or disabled is passed through to where its own KeyNavigation points the
same way. A key is heard in this order: the element's `Keys.*` handlers first,
then the element itself (a text field moving its cursor, a list its current
row), and KeyNavigation last -- so `KeyNavigation.left` on a text field moves
focus only once Left has nowhere left to go in the text. With
`Keys.priority: Keys.AfterItem` both come after the element, and the one written
first on it hears the key first. And, a link works both ways
unless the other end says otherwise: `KeyNavigation.right: b` on `a` makes Left
on `b` go back to `a` (and `tab` pairs with `backtab`, `up` with `down`) when `b`
writes no `KeyNavigation.left` of its own.

**Shortcut.** A key combination that works wherever focus is, heard before any
item hears the key:

```dil
Editor : Item {
    property int saves: 0
    property int reloads: 0
    function save()   { saves += 1 }
    function reload() { reloads += 1 }

    Shortcut { sequence: "Ctrl+S"; onActivated: { save() } }
    Shortcut { sequences: ["Ctrl+R", StandardKey.Refresh]; onActivated: { reload() } }
}
```

`sequence` is one combination written literally -- Ctrl, Shift, Alt and Meta
joined by `+` to one key, in any case, as menus show them: `"Ctrl+Shift+S"`,
`"F5"`, `"Alt+Left"`, `"Ctrl++"` -- or a `StandardKey`, and `sequences` is a list of
them. Either may also be bound -- `sequence: root.saveKey`,
`sequences: keys.of("copy")`: an expression rdilc cannot read is a binding,
and the Shortcut reads its text while running, by the same names, each time
it changes (`set_sequence_text` / `set_sequence_list` from Rust); text that is no
key sequence, and "", makes it hear nothing. A literal is still read by rdilc,
and a mistake in it is still rdilc's error. A sequence of several presses, `"Ctrl+K, Ctrl+C"` (at most four), fires on
the last; the next press must come within 1.5 s, and a press that does not carry
it on, or Escape, gives it up. `context: Dil.ApplicationShortcut` hears it in any
window. `Keys.forwardTo: [a, b]` offers a key to those items in turn before the
handlers written beside it hear it, `Keys.priority: Keys.AfterItem`
lets the item's own handling (a field's typing) go first, and `Keys.onShortcutOverride` with `accepted = true` keeps a key
from the Shortcuts. The
StandardKeys are the ones bound on Windows and Linux: HelpContents, Open,
Close, Save, New, Delete, Cut, Copy, Paste, Undo, Redo, Back, Forward, Refresh,
ZoomIn, ZoomOut, Print, AddTab, NextChild, PreviousChild, Find, FindNext,
FindPrevious, Replace, SelectAll, Deselect, Bold, Italic, Underline, the
MoveTo... family, InsertParagraphSeparator, Cancel, Quit and FullScreen.

A Shortcut is not an item. It takes no room, has none of an item's
properties, and answers to its own `enabled` alone, whatever holds it. With
`autoRepeat: false` a held key's repeats do nothing, and are still taken. Two
enabled Shortcuts with the same combination are ambiguous: each press goes to the
next of them, as `onActivatedAmbiguously`.

**Hosts.** A host hands a key over with `rdil_ui::input::key()`, numbered
numbers keys (`crates/rdil-ui/`). Its handlers run in the next
`build()`, with that frame's pointer events, and `key_results()` then
says which keys were accepted, by the serial `key()` returned.

On Android the app's input pump gives every key with a DIL name to
`rdil_host_android::hold_key()` while the rdil screen is up. The event is held, not
finished; after the frame that routed it, `rdil_host_android::finish_keys()` finishes
it as handled if a handler accepted it and as unhandled if nobody did, and the
system then does what it always did with it. That is the rule for Back and the
volume keys: a focused handler that accepts Back keeps the app open, one that
accepts a volume key leaves the volume alone, and with nothing accepting them
both work as before, a frame later. The input method still hears Back first, so
Back closes the keyboard. A hardware key's `text` is what a US keyboard types; an
editor with focus hears the input method instead.

```rust
// rdil-host-android does this itself (crates/rdil-host-android/src/input.rs): a key the
// system's pre-dispatch does not take is held, run in the frame, and finished after it
// (DIL's hold_key() / finish_keys()); an editor with focus hears the input method instead.
```

Every held key is let go at once when the screen or the input queue goes away: the
host does it before `APP_CMD_INPUT_CHANGED`, `APP_CMD_TERM_WINDOW` and
`APP_CMD_DESTROY`, while the queue still exists.

In the preview the computer's keyboard is the phone's. Every key goes to the
component except F5 and F12, which stay the preview's, and none while a field in
the panel is being typed into. Escape goes to the component first, and closes the
preview only if nothing accepted it.

### Translations

Text a person reads is written through `dTr()`, and looked up in
the active language's catalog while running:

```dil
Inbox : VerticalLayout {
    property int unread: 3
    property real total: 1234.5

    Text { text: dTr("Inbox") }
    Text { text: dTr("%n unread message(s)", "", unread) }      // plural forms
    Text { text: dTranslate("Toolbar", "Open") }                  // a context of its own
    Text { text: "{total.toLocaleString()} in all" }               // 1,234.50 or 1.234,50
}
```

`dTr(source[, disambiguation[, n]])` and `dTranslate(context, source[,
disambiguation[, n]])` are as usual. With `n`, `%n` in the text is the number and
the catalog's plural form for it is used. A binding that calls either reads the
active language, so changing the language recomputes exactly those bindings --
and lays the screen out again, since translated text measures differently -- in
one frame. `toLocaleString()` on a number groups its digits and picks the
decimal separator for the active language, with no decimals for an `int` and
two for a `real`.

`Dil.locale(name)` is a Locale for another locale (`Dil.locale()` is the
active language's). To rdil a Locale is its name, a string -- `"de"` becomes
`"de_DE"`, a name not known is `"C"` -- so it can be held in a
`string` and passed around. It has `name`, `decimalPoint`,
`groupSeparator`, `percent`, `zeroDigit`, `exponential`, `amText`, `pmText`,
`firstDayOfWeek` and `textDirection`, and `monthName`, `standaloneMonthName`,
`dayName` and `standaloneDayName` with `Locale.LongFormat`, `ShortFormat` or
`NarrowFormat`. `n.toLocaleString(locale, format, precision)` writes a number
 -- `"f"` (the default), `"e"`/`"E"` or `"g"`, 2 digits unless
told -- and `Number.fromLocaleString(locale, text)` reads one back:

```dil fragment
Text { text: Number(price).toLocaleString(Dil.locale("de_CH"), "f", 2) }   // 1'234.50
```

A locale answers from its CLDR table when the app lists it in `locales` in
`[package.metadata.rdil]`; one that is not linked falls back to what rdil knows without a
table (the decimal comma of the languages that use one, built-in names for a
few languages, English's otherwise).

Catalogs are gettext `.po` files, compiled into the app:

```toml
# Cargo.toml: each .po compiled into a catalog registered at start
[features]
translations = ["rdil/translations"]

[package.metadata.rdil]
translations = ["i18n/fr.po", "i18n/pt_BR.po"]
```

The build runs that second step for each file and adds the result to the app ([the
target SDK, translations and the build id](#the-target-sdk-translations-and-the-build-id)).
The generated catalog is compiled into the app like any source; it
registers its table with `rdil_text::i18n` as the program starts, so a language costs
its strings and nothing else, and a language that is not built in costs nothing.
`Plural-Forms` picks one of rdil's plural rules: rdilc evaluates the `plural=`
expression and finds the family it is -- one form, one/other, zero-one/other,
the Russian (East/South Slavic) three, or one of `crates/rdil-ui/`'s
(Czech/Slovak, Polish, Romanian, Lithuanian, Latvian, Slovenian, Icelandic,
Irish, Arabic), of which only the one a catalog names is linked. An expression
that is none of them is warned about and compiled as the common rule of its
form count. An entry left untranslated falls back to the source, and one marked
`#, fuzzy` (msgmerge's guess after the source changed) is left out, as msgfmt
does; `--use-fuzzy` keeps it. A `msgid` given twice is an error.

The app says which language is active, from Rust:

```rust
rdil_text::i18n::set_language("fr");     // "" goes back to the source text everywhere
```

A right-to-left language -- Arabic, Hebrew, Persian, Urdu, Yiddish, Pashto,
Sindhi, Dhivehi -- also mirrors every screen that does not say otherwise, as
if its root had written `LayoutMirroring.enabled: true` with
`childrenInherit`; see [Mirroring and right to left](#mirroring-and-right-to-left).

**Values in translated text.** Put a value in a translated string with `%1`…`%9`
and `.arg()`, or `%n` and the count argument for a plural -- never with `{ }`
holes. `dTr("Tapped {app.taps} times")` would look its *formatted* text up in
the catalog, which no catalog can hold: `--extract-strings` skips it (only a plain
literal source is extracted, as usual) and rdilc warns "'dTr' over a
string with { } holes cannot be translated". Write
`dTr("Tapped %1 times").arg(app.taps)`, or `dTr("Tapped %n time(s)", "", app.taps)`.

What is not there: a translator's comment (`//:`) is not extracted, and only
bindings and property values are searched for strings -- a `dTr` in a handler
or a function works, but `--extract-strings` does not list it. Text is laid out
left to right within a line unless the app lists `TEXT bidi` (and `shaping`, for
Arabic joining, Indic scripts and emoji sequences): see [Complex text](#complex-text),
which also covers `locales`, the per-locale number and date tables. Dates are
written in the active language too; see [Dates and calendars](#dates-and-calendars).

**The system's language.** An app with a catalog (or `locales` tables) follows
the person's language without asking: before `dil_main()` the host hands
`rdil_text::i18n` the system's list, most preferred first -- Android's `LocaleList`,
Windows' preferred UI languages, Apple's preferred languages, `$LANGUAGE` and
`$LANG` on Linux -- and the best match among what the app ships becomes the
language: the same tag, a shorter one (`de-CH` → `de`), then any of the same
language (`pt-PT` → `pt-BR`), going down the list. The app's source language
(`set_source_language()`, "en" unless said) counts as shipped, so an English
speaker gets the source text even when only `de.po` and `fr.po` are built in. A
change while the app runs follows too: Windows' `WM_SETTINGCHANGE`, macOS's
locale notification, Android's configuration change (with `locale` in the
activity's `configChanges`; without it Android restarts the activity, and the
new language is picked up then). The first `set_language()` the app makes is
the app choosing, and ends the following; `set_follow_system(true)` and
`set_language_from_system()` go back to it. `rdil_ui::dynamictr::Translator` (below)
follows the same way, and an engine of the app's own can listen with
`rdil_text::i18n::add_system_language_listener()` and read `system_languages()`.

**rdil's own words.** The text field's selection bar -- Cut, Copy, Paste, Select
all -- is in the active language for every language rdil ships locale tables
for. The app's catalog wins: a translation of "Cut" in its `.po` (under the
context "rdil", or plain) replaces rdil's.

### Dynamic string tables

`rdil_text::i18n` above is rdil's own, compile-time i18n: catalogs `rdilc` compiles
from `.po` files. Some apps carry their own translation tables instead --
built by hand or by a script over the app's own translation sheet, not
extracted from `dTr()` calls -- and need a different contract: an
unrecognized language code must be a no-op, not a fall-back to the source
text, because it usually means a stray value came from a settings row or the
platform's own locale rather than a deliberate switch. `rdil_text::dyntr` (`crates/rdil-text/src/dyntr.rs`) is that second, separate module -- its own namespace,
its own state, no relation to `rdil_text::i18n`'s language or catalogs:

```rust
use rdil_text::dyntr::{Table, Translator};

let tr = Translator::new();
let pt_br: Table = [("Settings", "Configurações"), ("Profiles", "Perfis")].into_iter().map(|(a, b)| (a.into(), b.into())).collect();
tr.register_languages(&["pt_br"], pt_br);
tr.register_languages(&["en", "en_us"], Table::new());  // the source language: an empty table

tr.set_active_language("pt_BR");   // case-insensitive; "zz" here would be a no-op
tr.t("Profiles");                  // "Perfis"
tr.ts("Deleted %1 item(s)", "3", "", ""); // one pass of %1/%2/%3 substitution, not staged
tr.revision();                     // bumped by every call that actually changed the language
```

`Translator` is a plain class, not a singleton -- an app wraps one in its own
singleton (as an app's `Translator::instance()` does, over a table per
shipped language) or builds one on the stack in a test. `t()`/`ts()` key
purely on the English source string and fall back to it when the active
table has no entry or none is active yet. `revision()` is this module's
analogue of `rdil_text::i18n::version()` -- an app's `Tr` rdil global (an app's
and an app's `ui/globals.dil`) publishes it as a `readonly property int
revision`, and every `t()`/`ts()`-calling function is declared `reads
(revision) native` so a language switch recomputes exactly the bindings that
translate, in one frame, the same way `dTr()` does. `setLanguageChangedHook()`
runs after an actual change, once `activeLanguage()` and `revision()` already
reflect it -- an app's bridge uses it to bump the rdil global's property (the
same shape `dTr`'s `set_language()` bump has, but the app drives it instead
of rdilc's generated code).

### Sorting by language

`localeCompare` orders strings the way a language does, by the Unicode
Collation Algorithm over CLDR's root order -- accents and case break ties, and
punctuation, digits and every script take their places -- and, for a language
the app lists in `locales`, that language's own: Swedish puts å ä ö after z,
Spanish ñ after n, Czech ch after h, Turkish ı before i, Russian and Greek their
own scripts before Latin.

```dil
struct Word { text: string }

Glossary : VerticalLayout {
    id: root
    property list<Word> words: [{ text: "zebra" }, { text: "ål" }, { text: "apa" }]

    function before(a: string, b: string) -> bool { return a.localeCompare(b) < 0 }
    function file(a: string, b: string) -> int { return a.localeCompare(b, "", "numeric") }   // "2" < "10"
    function swedish(a: string, b: string) -> int { return a.localeCompare(b, "sv") }

    SortFilterModel {
        id: sorted
        model: root.words
        sortBy: "text"
        sortLocaleAware: true        // by the active language, sorted again when it changes
    }
}
```

`localeCompare(other, locale, options)` gives -1, 0 or 1. The language is the
active one (`rdil_text::i18n::current_language()`) unless `locale` names one. The
defaults are ICU's and JavaScript's `Intl.Collator`'s -- tertiary strength (base
letters, then accents, then case), digits as characters ("10" < "2") -- and
`options` changes them with words: `numeric` (digit runs by value), `base`
(base letters only: a = á = A), `accent` (and accents), `variant` (the
default). A binding that calls it reads the language.

`SortFilterModel`'s `sortLocaleAware`  sorts
string keys the same way; without it they sort by code point, as before. From
Rust, `rdil_text::collate::compare(a, b, options, locale)` and a `Collator` for many
compares in one language (`crates/rdil-ui/`):

```rust
use rdil_text::collate::{Collator, Options};

fn sort_names(names: &mut [String]) {
    let sv = Collator::new(Some("sv"), Options::default());
    names.sort_by(|a, b| sv.ordering(a, b));
}
```

**What is in the tables.** The root carries Latin, Greek, Cyrillic, Hebrew,
Arabic, Devanagari and the common punctuation and symbols with their full
weights; every other script -- CJK, kana, Hangul, Thai, the other Indic scripts
-- sorts after them by code point, as UCA's implicit weights order them (so
Chinese is not in pinyin order and Japanese not in kana order). A language's
tailoring comes with its `locales` entry, made from CLDR's rules by
DIL's `tests/text-layout/gen_collate.py`, script reordering included; a tailoring
compares decomposed text, as ICU does, so the rules reach every precomposed
letter. Against ICU's own answers (Node's `Intl.Collator`) the root and 24
languages agree on every one of their test pairs
(DIL's `tests/text-layout/collate-dtest.ps1`, over `collate_oracle.js`'s files).

| what | `libmain.so`, arm64, stripped (DIL's `tests/text-layout/i18n-size-variants.ps1`) |
| --- | --- |
| `localeCompare` (the root table) | 51 KB |
| a language's tailoring, with `localeCompare` | about 2 KB (Swedish), 5 KB (Hungarian), 32 KB (Arabic); plus 21 KB of normalization once any tailoring is in use. A language without rules (German) adds only its locale table |
| `locales` with a tailoring, no `localeCompare` | the locale table only (about 5 KB): the tailoring is never reached |
| `normalize()` | 26 KB |
| `toLocaleUpperCase()` / `toLocaleLowerCase()` | 9 KB |

### Dates and calendars

A `date` is a day and a time of day on a wall clock -- the phone's own, unless
it says otherwise -- one 12-byte value type (`rdil_text::date::Date` in
`crates/rdil-ui/`): the day, the millisecond of the day and the time zone
whose clock it is. It compares with `==`, `!=`, `<`, `<=`, `>`, `>=` (two dates in
different zones by the moment they name, as moments compare), and it has
JavaScript's names, so a port reads the same:

```dil
Picker : VerticalLayout {
    id: root
    property date selected: Date.ymd(2026, 8, 21)      // the month is 0-based: September
    property int  shownMonth: root.selected.getMonth()
    property int  shownYear:  root.selected.getFullYear()

    function next() -> date { return Date.ymd(root.shownYear, root.shownMonth + 1, 1) }

    Text { text: Dil.formatDate(root.selected, Locale.LongFormat) }      // Monday, September 21, 2026
    Text { text: Dil.formatDate(root.selected, "d MMM yyyy") }
    Text { text: "{Date.monthName(root.shownMonth)} {root.shownYear}" }
    Text { visible: root.selected < Date.now(); text: "in the past" }
}
```

| | |
|---|---|
| making one | `Date.now([zone])`, `Date.today()`, `Date.ymd(y, m, d[, h, min, s, ms])`; a month, day or hour out of range carries into the next one, as JavaScript's `new Date(y, m, d)` does, so `Date.ymd(2026, 12, 1)` is January 2027 and day 0 is the last day of the month before; `Date.fromMSecsSinceEpoch(ms[, zone])`, `Date.fromSecsSinceEpoch(s[, zone])`, `Date.fromString(text[, pattern])` ([below](#reading-dates-from-text)), `Date.invalid()` |
| reading one | `getFullYear()`, `getMonth()` (0–11), `getDate()` (1–31), `getDay()` (0 is Sunday), `getHours()`, `getMinutes()`, `getSeconds()`, `getMilliseconds()`, `isValid()`; `getTime()` (milliseconds since 1970 UTC, a `real`), `dayOfYear()`, `weekNumber()` and `weekYear()` (ISO 8601: 2027-01-01 is in week 53 of 2026), `daysInMonth()`, `isLeapYear()` |
| the calendar | `Date.isLeapYear(y)`, `Date.daysInMonth(y, m)`, `Date.daysInYear(y)`, `Date.weeksInYear(y)` (ISO: 52 or 53) |
| moving one on the calendar | `addDays(n)`, `addMonths(n)`, `addYears(n)` (a 31st lands on the month's last day when there is no 31st, February 29 on the 28th); `withYear(y)`, `withMonth(m)`, `withDate(d)` (one field replaced, the day clamped as `addMonths` does), `withTime(h, m[, s, ms])`; `startOfDay()`, `endOfDay()` (23:59:59.999), `startOfWeek()` and `endOfWeek()` (the language's first day), `startOfMonth()`, `endOfMonth()`, `startOfYear()`, `endOfYear()` |
| moving it in time | `addHours(n)`, `addMinutes(n)`, `addSecs(n)`, `addMSecs(n)`: elapsed time, so two hours from 01:00 on the night clocks spring forward is 04:00 |
| between two | `daysTo(other)`, `monthsTo(other)` and `yearsTo(other)` (whole ones: January 31 to February 28 is 0 months, a birthday is a year once its day comes round), `secsTo(other)` and `msecsTo(other)` (elapsed, `real`), `sameDay(other)` |
| names | `Date.monthName(m[, f])`, `Date.dayName(d[, f])` (0 is Sunday), `Date.firstDayOfWeek()`; `f` is `Locale.LongFormat` (the default), `Locale.ShortFormat` or `Locale.NarrowFormat` |
| writing one | `Dil.formatDate(d, Locale.LongFormat)`, `Locale.ShortFormat`, or a pattern; `Dil.ISODate` (`2026-09-21`), `Dil.ISODateWithMs`, `Dil.RFC2822Date` (`21 Sep 2026`), `Dil.TextDate` -- with `Dil.formatDateTime`, `2026-09-21T14:05:09`, `21 Sep 2026 14:05:09 -0300`; `toISOString()` (`2026-09-21T17:05:09.045Z`, JavaScript's) |
| time zones | `toZone(z)`, `withZone(z)`, `toUTC()`, `toLocalTime()`, `timeZoneId()`, `utcOffset()`, `getTimezoneOffset()`, `isDaylightTime()`, `Date.localZone()`, `Date.zones()` -- see [Time zones](#time-zones) |
| relative | `toRelative([base])` ("3 days ago", "tomorrow"), `Date.formatRelative(n, unit)`, `Date.formatDuration(ms)` ("1:02:03") -- see [Relative time](#relative-time-and-durations) |
| the time of day | `Dil.formatTime(d, Locale.ShortFormat)` or `Locale.LongFormat` (with seconds), or a pattern; `Dil.locale().timeFormat(Locale.ShortFormat)` is the pattern itself -- `"HH:mm"` or `"h:mm AP"` -- to splice into, as `base.replace("mm", "mm:ss")` |

A pattern is as follows: `d dd ddd dddd` the day of the month and the weekday's name,
`M MM MMM MMMM`, `yy yyyy`, `h hh H HH m mm s ss z zzz` and `AP`/`ap` for the
AM/PM marker (`h` then counts to 12), `t` the zone's abbreviation (`CEST`, or
`GMT-3` for a zone that has none), `tt` its offset (`-0300`), `ttt` (`-03:00`) and
`tttt` its name (`America/Sao_Paulo`), with `'text'` copied as it is and `''` for
an apostrophe. Names, the long and short formats and the first day of the week
are those of the **active language** -- English, Portuguese, Spanish, French,
German and Italian, matched on the first two letters of the code given to
`set_language()`, and any other language reads as English. A binding that
reads one of them recomputes when the language changes, as `dTr` does. Names
in a pattern (`MMM`, `ddd`) are the format-context forms, and `Date.monthName`
and `Date.dayName` the standalone ones, which differ only in German ("Sept."
after a day, "Sep" alone).

`Calendar.days(year, month)` is the six weeks a month page shows, as a
`list<CalendarDay>` -- `day`, `month` (0-based), `year`, `date`, `today`,
`weekNumber` (ISO 8601) -- always 42 of them, starting on the language's first
day of the week, with at least one day of the month before; `Calendar.weekdays()` is
the seven `WeekdayName`s (`day`, `shortName`, `narrowName`, `longName`) starting
there. `MonthGrid` and `DayOfWeekRow` are these in a grid, written:

```dil fragment
DayOfWeekRow {
    Layout.fillWidth: true
    delegate: Text { text: model.shortName; horizontalAlignment: Text.AlignHCenter }
}
MonthGrid {
    id: grid
    Layout.fillWidth: true
    month: root.shownMonth
    year: root.shownYear
    delegate: Rectangle {
        implicitWidth: 38; implicitHeight: 38
        color: model.date.sameDay(root.selected) ? "#2196f3" : "transparent"
        Text { anchors.centerIn: parent; text: "{model.day}"
               opacity: model.month == grid.month ? 1.0 : 0.3 }
        MouseArea { anchors.fill: parent; onClicked: { root.selected = model.date } }
    }
}
```

Each is a seven-column `GridLayout` with `uniformCellSizes: true` over a
`Repeater`, made by rdilc where it is written -- a control's delegate cannot be
given to a component, so the element is expanded in place. The delegate is the
Repeater's, and rdilc adds `Layout.fillWidth` and `Layout.fillHeight` to its root
unless it says otherwise. `grid.month` and `grid.year` in the delegate are
the expressions the grid was given (a grid written without `month` and `year`
shows this month), so they are read-only names, not properties to write. `locale:`
is accepted and ignored, rdil having the one language, and
`grid.locale.standaloneMonthName(m)` is `Date.monthName(m)` (likewise
`monthName`, `standaloneDayName`, `dayName`). A `GridLayout` also takes
`uniformCellSizes` and `columnSpacing` of its own.

A time of day follows the phone's 12/24-hour switch -- Android's
`DateFormat.is24HourFormat()`, Windows' short time format in the preview, pushed
by the host as `rdil_ui::screen::platform::set_system_24_hour()` -- and the language's habit
when the host has not said (English 12-hour, the other five 24-hour).

A `date` is an `int` day and an `int` millisecond of the day, because rdil's `int`
is 32-bit; `getTime()` is a `real`, which holds milliseconds since 1970 exactly.
Write `a <= b` rather than `a.getTime() <= b.getTime()`, and `!d.isValid()` for
`isNaN(d.getTime())`. Rust turns one into milliseconds since the epoch with
`d.to_epoch_ms()` and back with `rdil_text::date::from_epoch_ms(ms)` (or
`from_epoch_ms_in(ms, zone::find("Asia/Tokyo")?)`). `Date.now()` and
`toRelative()` in a binding are read when the binding runs and do not tick by
themselves: a label that should stay "5 minutes ago" binds to a property a
`Timer` refreshes. `Date.today()` is read the same way, so a property whose
default it is (`selectedDate: Date.today()`) stays one its holder may assign.
What follows the day is `Calendar.days()` -- a `MonthGrid`'s `today` -- which
runs again when the local date changes, at midnight or when the clock or the
time zone is set, and the app wakes for it (it looks at most an hour apart, so a
daylight-saving change costs one more look, not a late day). A date is a value: there is no `setHours()`, but
`withTime()` and its kin give the date with the field changed.

#### Time zones

Every date is on some zone's clock. One made by `Date.ymd()` or `Date.now()` is on
the phone's -- whichever zone the phone is in when it is read -- and the others
are UTC, a fixed offset (`"+05:30"`, `"UTC-3"`) or a place in the IANA database
(`"Europe/Paris"`). `toZone(z)` is the same moment on another clock, `withZone(z)`
the same wall clock in another place:

```dil
Meeting : VerticalLayout {
    id: root
    // 9:30 in New York, wherever the phone is.
    property date start: Date.ymd(2026, 8, 21, 9, 30).withZone("America/New_York")

    Text { text: Dil.formatTime(root.start.toLocalTime(), Locale.ShortFormat) + " here" }
    Text { text: Dil.formatDateTime(root.start.toZone("Asia/Tokyo"), "ddd HH:mm ttt") }   // Mon 22:30 +09:00
    Text { text: "{root.start.timeZoneId()}: {root.start.utcOffset()} min" }            // America/New_York: -240 min
    Text { visible: root.start.isDaylightTime(); text: "summer time" }
}
```

Calendar arithmetic (`addDays`, `addMonths`, `startOfWeek`, `withTime`...) moves
the wall clock and keeps the zone, so a daily alarm stays at 7:00 through a DST
change; `addHours` and its kin, `secsTo` and `msecsTo` go through the moment, so
"in 2 hours" is two hours. A wall-clock time that a DST change skips (02:30 on a
spring-forward night) is read with the offset before the change, which moves it
forward by the gap (03:30), and one that happens twice is its first time, as
Temporal's "compatible" choice does. Two dates in different zones
compare by moment, and `daysTo`, `monthsTo` and `sameDay` first put the other
date on this one's clock.

The zones are the system's own: Android's tzdata (the one bionic reads, updated
with the phone), `/usr/share/zoneinfo` on Linux and macOS, and on Windows the ICU
that ships with it (Windows 10 1903 and later; an older Windows knows only the
machine's zone, UTC and fixed offsets). Nothing is embedded in the app, and only
an app that names a zone links the code that reads them. `Date.zones()` lists the
IANA places and `"UTC"` (legacy names such as `"US/Eastern"` are left out of the
list but still work), `Date.localZone()` is the phone's (`"America/Sao_Paulo"`),
and a name the system does not know makes an invalid date. From Rust,
`rdil_text::date::zone::use_tzdata(path)` reads zones from an app's own tzdata file or
zoneinfo directory instead.

#### Reading dates from text

`Date.fromString(text)` reads ISO 8601 and RFC 3339: `2026-09-21`,
`2026-09-21T14:05`, `2026-09-21 14:05:09.045`, the basic forms (`20260921T140509Z`),
week dates (`2026-W39-1`), ordinal dates (`2026-264`), `24:00`, an offset (`Z`,
`+02:00`, `-0300`) and, as RFC 9557 writes it, a zone in brackets
(`2026-09-21T14:05+02:00[Europe/Paris]`). Text without an offset is on the
phone's clock; with one, on that offset's (as `fromString` gives a UTC or
offset date) -- `toLocalTime()` puts it on the phone's. February 30, a
25th hour or anything after the date makes an invalid date.

`Date.fromString(text, pattern)` reads what that pattern writes, in the same
tokens: the active language's month and weekday names (and English's), in any
case, `AP`, and the offset tokens. A weekday that is not that date's makes it
invalid; a field the pattern lacks is January, the 1st and midnight
of this year -- today, for a pattern with no date at all (`"HH:mm"`) -- and a
two-digit year is the one within 50 years of now (`"80"` is 1980, `"26"` 2026),
where some toolkits take 1900.

#### Relative time and durations

`d.toRelative()` says how far a date is from now, the way a person does, in the
active language: "now" (under a minute), "in 5 minutes", "3 hours ago" (the same
day, or under 6 hours), "yesterday", "in 2 days", "next week", "3 weeks ago", "in
2 months", "last year". `d.toRelative(base)` measures from `base` instead. The
words are Unicode CLDR's -- what `Intl.RelativeTimeFormat` says with `numeric:
"auto"`, checked against it in ten languages -- for the six built-in languages
and every locale an app links with `locales`, with each language's plural forms
(Russian's "3 дня", "5 дней"). `Date.formatRelative(-3, "day")` is that phrase for a
number and a unit you choose ("second", "minute", "hour", "day", "week",
"month", "year"); `Date.formatDuration(ms)` writes a length of time as a clock
does: "4:05", "1:02:03".

### Accessible

**Accessibility is opt-in** (the `accessibility` feature and option):

```toml
# Cargo.toml: TalkBack, Narrator, VoiceOver, Orca read the screen
[features]
default = ["accessibility"]
accessibility = ["rdil/accessibility"]
```

```rust
// build.rs
rdilc::build::app(&["ui/main.dil"], &rdilc::build::Options { accessibility: true, ..Default::default() });
```

Without the word an app pays nothing for it. rdilc leaves out every
`Accessible.*` -- the shipped controls' (a Button's role, name and checked
state) silently, the app's own with one warning per file -- so no element
carries a an accessible attachment or a binding feeding one. The hosts never
call a bridge, and the bridges are not compiled in: no `DilAccessView` in the
Android dex, no UI Automation provider, no NSAccessibility or UIAccessibility
classes. The preview and `rdil_test` follow the same flag
(`accessibility: true` in a suite's `build.rs`), so what `role:` and `name:` selectors and
`--dump-a11y` find is what the app ships. Leaving it out makes the app
invisible to screen readers: a store's review or accessibility law (the EU
Accessibility Act) may require it.

With the word, the tree is still only worked out while a screen reader is
running. Android listens to `AccessibilityManager` and walks and pushes nothing
until a service is on, then sends the whole tree; Windows, macOS and iOS build
nothing until a client first asks for the window's tree.

`Accessible.role`, `Accessible.name`, `Accessible.description`,
`Accessible.checkable` and `Accessible.checked` on any element build the
accessibility tree Android's TalkBack (and any other accessibility service)
reads; `Accessible.ignored: true` drops the element, and everything it holds,
out of the tree entirely. None of it is geometry -- writing one never triggers a
layout pass, only a tree rebuild -- so it costs nothing when nothing is
listening.

```dil
Mute : Item {
    id: root
    property bool muted: false

    Rectangle {
        id: muteButton
        width: 48; height: 48
        Accessible.role: Accessible.CheckBox
        Accessible.name: "Mute"
        Accessible.checkable: true
        Accessible.checked: root.muted
        MouseArea { anchors.fill: parent; onClicked: { root.muted = !root.muted } }
    }
}
```

`role` takes one of `Accessible.Button`, `.CheckBox`, `.RadioButton`, `.Switch`,
`.StaticText`, `.EditableText`, `.Image`, `.Slider`, `.ProgressBar`, `.ComboBox`,
`.Link`, `.Header` or `.ListItem`, written literally or, like `echoMode` and a
Text's `wrapMode`, as a plain string a component passes through when it has no
enum of its own to carry one in -- `Accessible.role: checkable ? "CheckBox" :
"Button"` works; `Accessible.role: checkable ? Accessible.CheckBox :
Accessible.Button` does not, since the literal `Accessible.Word` form rdilc
recognizes is only ever the whole value, never a piece of a larger expression.
controls/common's own controls set `Accessible.role` and `.name` already
(a Button, CheckBox, Switch, RadioButton, Slider, ProgressBar, ComboBox,
TextField, TextArea and Label all announce themselves), so most screens get a
usable tree for free just by using them; a screen built from raw `Rectangle`s
and `MouseArea`s has to say what they are itself, the same way `Accessible`
attached type works on any `Item`.

On Android this reaches TalkBack through the same embedded-dex JNI pattern the
input method bridge uses (`crates/rdil-host-android/java/embedded/dil/DilAccessView.java`, carried
as bytes in `libmain.so`): a real, always-present `View` whose
`AccessibilityNodeProvider` virtualizes whatever `rdil_ui::a11y::tree()`
(`crates/rdil-ui/src/a11y.rs`) finds, pushed only when the tree actually changes.
Tapping a virtual node synthesizes a real touch at its bounds, so a click
behaves exactly as a finger would. The preview has no Android platform beneath
it, so its own inspector reads `rdil_ui::a11y::tree()` directly and shows the same
roles, names and states in a list, indented to match the tree.

**What is open over the page** -- a Popup, Menu, Drawer, Dialog, ToolTip, a
ComboBox's list -- is in the tree too, after the page, topmost last, each
item a root of its own, modal or not: it is drawn through the overlay rather
than held by its written parent, and the walk reaches it through the layer
(opened from inside the tree being read -- a Window's popups are read in that
Window). While a **modal** one is up the page and everything under it are left
out, so swiping cannot wander behind a dialog. When a pane opens, accessibility
focus moves to its first element and the pane is announced (TalkBack: a
window-state event with its first item's name; VoiceOver: screen changed;
Narrator: focus); when it closes, focus goes back to the control that opened it.
A Menu's items (`ItemDelegate`, `CheckDelegate`) read as buttons and check
boxes, a ToolTip as its text. `rdil_ui::a11y::rebuild(root, nodes, change)` says
what opened or closed, for a host of its own.

### The platform: Screen, Application, Clipboard, Settings, Back

What a screen needs to know about the phone it runs on, and the
few things it asks of it, without app code calling `rdil_host_android` for it.

**`Screen.*`** is the display, read like a global property: a binding that reads
one recomputes when the host says it changed, and only then. Every length is in
dp, the unit a bare number is written in, so it composes with everything else.

| Property | Type | |
|---|---|---|
| `width`, `height` | real | the whole display, in dp |
| `orientation` | string | `"portrait"` or `"landscape"`; follows the size |
| `devicePixelRatio` | real | device pixels per dp: Android's density, 2.75 at 440 dpi |
| `pixelDensity` | real | dots per millimetre, as elsewhere |
| `fontScale` | real | the system font-size setting, 1 by default |
| `darkMode` | bool | the system dark-mode setting |
| `reduceMotion` | bool | the system's "reduce motion" setting (Windows' animation effects off, Android's "Remove animations", reduce motion on macOS, GNOME's animations off); the controls follow it while `Theme.followSystemMotion` is true |
| `safeLeft`, `safeTop`, `safeRight`, `safeBottom` | real | what the system bars and cutout cover, in dp |
| `keyboardHeight` | real | how much of the display's bottom the soft keyboard covers, in dp; 0 when it is away |
| `visibleHeight` | real | what is left to lay out in vertically: `height` less `safeTop` and the larger of `safeBottom` and `keyboardHeight` |
| `edgeToEdge` | bool | whether the window is laid out edge to edge (below) |
| `dynamicColors` | int | 0 where the system makes no dynamic colours (Material You); on an Android 12+ phone a number that changes whenever its wallpaper colours do. The `materialyou` style reads them |
| `name`, `manufacturer`, `model`, `serialNumber` | string | the screen the item's window is on, as `Screen` says it: its name (`\\.\DISPLAY1`, `DP-1`, a display's on Android), the maker's three-letter PNP id, its model and serial number from the monitor's EDID; empty where the system does not say |
| `virtualX`, `virtualY` | real | where that screen is on the desktop |
| `desktopAvailableWidth`, `desktopAvailableHeight` | real | every screen's work area together, less taskbars and menu bars |

**Screens.** `Application.screens` -- `Dil.application.screens`, which rdil
reads too -- lists every screen there is, the primary first, as `screeninfo` values:
`name`, `manufacturer`, `model`, `serialNumber`, `virtualX`, `virtualY`, `width`,
`height`, `devicePixelRatio`, `pixelDensity`, `desktopAvailableWidth` and
`desktopAvailableHeight`. A desktop has one per monitor; Android the displays its
DisplayManager reports. `Screen.name` and its kin are the screen the reading
item's window is on, and follow the window when the user moves it. A `Window`'s
and the `ApplicationWindow`'s `screen` is the screen it is on; assigning one
moves it there (Windows, X11, the Mac):

```dil
ApplicationWindow {
    Window {
        id: board
        width: 800; height: 600
        screen: Application.screens.length > 1 ? Application.screens[1] : Application.screens[0]
    }
    Text { text: "on " + Screen.name + " of " + Application.screens.length }
}
```

`Screen.width` and `height` stay what they were in rdil: the room the window lays
out in (the window on a desktop, the display on a phone). A monitor's own size is
its `screen`'s `width` and `height`.

**Fullscreen, edge to edge, keep awake.** Three window-level wishes, each a
builtin a handler calls, and the first two also properties of
`ApplicationWindow` that call them:

| written | what it does |
|---|---|
| `ApplicationWindow { title: "Notes - " + file }` | the desktop window's caption (Windows, Linux, macOS), and the name a screen reader gives the window; `""` is the manifest's name. Nothing on a phone |
| `ApplicationWindow { visibility: Window.FullScreen }`, `Platform.setFullScreen(b)` | immersive: the status and navigation bars hidden, sticky (a swipe from the edge shows them for a moment); `Window.Windowed` and `Window.AutomaticVisibility` are the ordinary window |
| `ApplicationWindow { edgeToEdge: true }`, `Platform.setEdgeToEdge(b)` | the screen is laid out over the whole display, into a camera cutout, instead of inside the safe area; `Screen.edgeToEdge` reads it. On Android the status bar icons go black or white to contrast with what the frame paints under them (its solid fills, from the draw list: `solid_color_at()` (the draw list's)), not with `Theme.window` |
| `ApplicationWindow { hideNavigationBar: true }`, `Platform.setHideNavigationBar(b)` | only the navigation bar hidden, sticky like full screen; the status bar stays, over the top band (`topGapColor`). `Window.FullScreen` wins over it. `Screen.hideNavigationBar` reads it. Android |
| `ApplicationWindow { topGapColor: header.color }`, `Platform.setTopGapColor(c)` | while full screen (the camera cutout's band) or with `hideNavigationBar` (the status bar's band), the band above the safe area takes this colour instead of `Theme.window`, and the status bar icons over it go black or white, whichever contrasts with it. Transparent (the default) is not set; the ordinary window keeps `Theme.window`. `Screen.topGapColor` reads it. Android |
| `Platform.setKeepAwake(b)` | the display does not dim while the app is in front |
| `Platform.vibrate(ms)` | a haptic pulse: the system Vibrator, `VibrationEffect` from API 26 and the older call below; clamped to 1..80 ms (feedback for a touch, never anything mistaken for a ring) and nothing at 0; needs `android.permission.VIBRATE` in the manifest, and does nothing without it, on a phone with no motor, or in the preview. Rust calls `rdil_ui::screen::platform::vibrate()` |
| `Platform.hasPermission(name)` | whether a runtime permission (the manifest's full name, `"android.permission.CAMERA"`) is granted; a read, so it may sit in a binding, which recomputes when a request comes back and whenever the app returns to the foreground (Settings may have changed it). Always true in the preview, which has no permission model |
| `Platform.requestPermission(name, ...)` | asks for one to eight of them: the system's dialog when any is missing, from a handler only. The answer is `hasPermission()` changing; Rust that wants a callback calls `rdil_host_android::request_permissions(names, done)` |

Edge to edge is the model of a window on a phone. The window's colour reaches
every edge; a `ToolBar` that is the window's `header` (or any ToolBar with
`position: ToolBar.Header`) pads its content by `Screen.safeTop`, a footer by
`Screen.safeBottom`, both by the sides, so its colour reaches the edge and its
buttons stay clear; and what the window shows between the bars is inset by
whatever of the safe area the bars do not cover, as ApplicationWindow pads
its `contentItem`. A ToolBar that is neither at the top nor at the bottom of the
window says `position: ToolBar.Footer` and is not padded. Off by default:
screens written before it keep the safe-area layout.

### More than one window: Window and Windows

A `Window` is a window of its own on Windows, Linux (X11 and Wayland) and the
Mac, and a full-screen layer on a phone. It is written where it belongs and
stays hidden until `show()`; what each desktop does with it is under its
"Building" section below. Beside what Window has, it takes:

| | |
| --- | --- |
| `transientParent` | the Window it belongs to: it stays above that one, minimises with it and goes down (hidden, not asked) when that one does. Unset, it is the Window it is written inside, else the app's window. Read when it is shown; one that is not up then is not an owner |
| `independent: true` | it belongs to none: a taskbar button of its own, minimised and raised on its own, and a `WindowModal` one blocks only its own hierarchy |
| `rememberAs: "name"` | where it was and how big, and whether it was maximised, kept in the settings file between runs and put back the first time it is shown (Windows checks the place is still on a monitor) |
| `destroyOnClose: true` | one a statement created is destroyed once it has closed; `hide()` keeps it |

`modality` : `Dil.WindowModal` blocks every window of its own hierarchy
-- those under the same top window, the app's or an independent one -- but
itself and what belongs to it; `Dil.ApplicationModal` every other window but
what belongs to it. With several up, the newest answers first, so a modal
window shown over another is not blocked by it.

**Made while running.** A component built on Window is created as any other
-- `DocWindow.create(box, { file: f })` -- and so are a Repeater's or an
Instantiator's Window delegates, one per row. Its root is in the overlay, so
the container it is created into neither places nor paints it. `show()` from
the handler that created it waits for its bindings, so the window opens with
its own title and size. A handle to it is a `Window` value where one is
wanted (`property Window w: doc`, `Windows.raise(doc)`).

```dil
DocWindow : Window {
    id: doc
    required property string file
    property bool edited: false
    title: file
    width: 480; height: 360
    destroyOnClose: true
    onClosing: (close) => { if doc.edited { close.accepted = false } }
}

Main : ApplicationWindow {
    Item { id: docs }
    property string front: Windows.titleOf(Windows.active())
    Button { text: "Open"; onClicked: { DocWindow.create(docs, { file: "a.txt" }).show() } }
    Text { text: "{Windows.count} open; in front: {front}" }
    Button { text: "Close all"; onClicked: { Windows.closeAll() } }
}
```

**`Windows`**, the global (`controls/common/windows.dil`, over
`crates/rdil-ui/`'s the windows module for Rust), is every Window in one
place, however it was made, shown or hidden, in the order they were built. A
Window value names one; a null one is the app's own window.

| | |
| --- | --- |
| `count`, `revision` | how many are up; a number every change moves -- one shown, hidden, made, destroyed, moved, sized, renamed, activated. `Connections { target: Windows; function onRevisionChanged() {...} }` hears each |
| `all()`, `shown()`, `find(title)` | the lists, and the first one with that title |
| `active()`, `appActive()`, `isActive(w)` | the one with the keyboard (null: the app's own), and whether the app has it at all |
| `isShown(w)`, `titleOf(w)`, `owner(w)`, `isIndependent(w)`, `isModal(w)`, `isBlocked(w)` | what one is |
| `show(w)`, `showMaximized(w)`, `showMinimized(w)`, `showFullScreen(w)`, `hide(w)`, `close(w)` | asked of the Window, done in the next frame by the Window itself; `close` asks its `onClosing`. Several asked of one in a frame: the last wins |
| `closeAll()`, `hideAll()` | every one up |
| `raise(w)`, `activate(w)`, `lower(w)`, `cascade(step)` | through the desktop, at once; `cascade` steps every one up and Windowed `step` dp from where the first is |

A binding reads them as it reads any function of a global that `reads` its
properties: it is worked out again when `revision` moves. A binding still
reads through a `property Window`, not through a call:
`property Window front: Windows.active()`, then `front.title`.

A `property Window` kept past its Window -- one destroyed on close -- names
nothing: it reads the defaults and moves nothing. Created components come
from a pool per type, so a later window of the same type may be built where
it was, and the value then names that one; keep a handle (`h.valid`) to tell.

### Picking files, FileDialog and the camera

`FileDialog` (above) and Rust's `rdil_ui::screen::platform::open_file()`, `save_file()` and
`capture_photo()` (`crates/rdil-ui/src/pick.rs`) reach the platform's own UI: the
system document picker, document creator and camera on Android, the common
Open and Save dialogs on Windows (so the preview can drive a restore). Each
returns false at once when the host has none -- `can_open_file()` and its kin
say so beforehand -- and otherwise answers exactly once, on the frame thread,
never inside the call. The copy runs on a worker, so a large file does not hold
a frame.

```rust
use rdil_ui::pick::{open_file, FileFilter, OpenRequest};

let q = OpenRequest {
    filters: vec![FileFilter { label: "Zip files".into(), patterns: vec!["*.zip".into()] }], // the desktop dialog's list
    dest_path: restore_zip_path.clone(),                                                     // the chosen file is copied here
    ..Default::default()
};
open_file(cx, &q, |cx, r| {
    if r.ok {
        restore_from(cx, &r.path);                   // r.name: what the person saw
    }
});
```

`OpenRequest::multiple` picks several: `PickResult::paths` has them all and
`path` the first (on Android each is copied into the cache under its own name;
`dest_path` is for one). A `SaveRequest` copies `source_path` to the place
chosen; with none, the desktop copies nothing and `path` is the place, for the
caller to write, while Android answers not ok with an `error`.
`SaveRequest::default_suffix` is the file dialog's `defaultSuffix`: a name typed
with no extension gets the chosen filter's (`*.zip`: `.zip`), or the suffix
itself under a filter with none to give; empty, nothing is added. Windows' Save
dialog is the shell's (`IFileSaveDialog`, which applies the rule itself and asks
about overwriting the name it will write); the Linux portal and Android's
suggested name get `platform::with_default_suffix()` after the fact. A
`PickResult::error` that is not empty is a failure, not a cancel.

A whole folder is `pick_folder()` (`can_pick_folder()`): Windows' Open dialog in
folder mode, the Linux portal's directory chooser, and on Android the tree
picker (`ACTION_OPEN_DOCUMENT_TREE`, through the same `result_activity`).
`PickResult::path` is always a local directory -- the folder itself on the
desktop; on Android a copy of the tree under `FolderRequest::dest_dir` (emptied
first; the cache when empty), made on a worker and leaving out the entries named
in `skip_names` (a clone's `.git`). macOS and iOS have no hook yet.

Android answers an Activity, which a NativeActivity cannot be, so the app links
a small one: the `result_activity` feature puts `dil.DilResultActivity`
in the APK's classes.dex (beside `file_provider`'s provider), and the manifest
declares it:

```xml
<activity android:name="dil.DilResultActivity"
          android:exported="false"
          android:theme="@android:style/Theme.Translucent.NoTitleBar"
          android:configChanges="orientation|screenSize|screenLayout|smallestScreenSize|keyboardHidden|keyboard|uiMode|density|fontScale|locale|layoutDirection" />
```

A real class in the APK rather than one loaded from memory, so that Android can
recreate it: if the system kills the app while the picker is up, the recreated
activity finds nothing waiting, drops the answer and finishes -- the app starts
afresh instead of crashing. The camera writes through the FileProvider, so
`capture_photo()` needs `file_provider` too; an app that does not declare
`android.permission.CAMERA` may hand the capture to the camera app without
asking for it. `samples/pickprobe` is the device check for all three.

On Android the three reach the window from the activity's main thread (a
`View` or `Window` call from any other thread is refused by the system).

```dil
Rectangle {
    color: Screen.darkMode ? "#101014" : "#fafafa"
    GridLayout { columns: Screen.orientation == "landscape" ? 4 : 2 }
}
```

Rotation, dark mode, and the font-size and display-size settings reach a screen
without the activity restarting: the app's manifest lists them in
`configChanges`, the host re-reads the configuration on
`APP_CMD_CONFIG_CHANGED`, and the next frame lays out again. An element whose
id is `Screen` (or `Application`, or `Clipboard`) still wins over the platform's.
`Screen.width = 3` is an error: the platform sets these.

**`sp`** is a size that follows the font-size setting, as Android's `sp` does:
`16sp` is 16 dp times `Screen.fontScale`. A dp layout around text written in `sp`
does not move; only the text grows. It is a real anywhere a number is, so a
global can hold one, and the controls' `Theme` writes its type sizes that way
(`property real fontSize: 14sp`), which is why every control's text follows the
setting. It is not a duration and not a whole number: `duration: 2sp` and
`property int n: 16sp` are errors.

```dil
Text { text: "Follows the setting"; font.pixelSize: 16sp }
Text { text: "Does not";            font.pixelSize: 16 }
```

**`Dil.platform.*`** is the system the app runs on. None of it changes while the
app runs; each string is empty where the system does not say.

| Property | Type | |
|---|---|---|
| `os` | string | `"android"`, `"ios"` (iPadOS too), `"windows"`, `"osx"`, `"linux"`: the names |
| `isDesktop`, `isMobile` | bool | a phone or tablet (Android, iOS) is mobile, anything else desktop |
| `dragThreshold` | real | how far, in dp, a point may travel before it is a drag and no longer a tap: 8 |
| `name` | string | `"Windows 11 Pro"`, `"Android 14"`, `"macOS 15.1"`, `"iPadOS 18.1"`, `"Ubuntu 24.04.1 LTS"` |
| `version` | string | `"10.0.26300"`, `"14"`, `"15.1"`, `"24.04"` |
| `productType` | string | `"windows"`, `"android"`, `"macos"`, `"ios"`, or the Linux distribution's ID (`"ubuntu"`) |
| `apiLevel` | int | Android's API level (`Build.VERSION.SDK_INT`); 0 elsewhere |
| `deviceModel`, `deviceManufacturer` | string | `"Pixel 8"`/`"Google"`, `"MacBookPro18,3"`/`"Apple"`; a PC's from its firmware |
| `arch` | string | the machine's processor: `"x86_64"`, `"arm64"`, `"i386"`, `"arm"` -- an x64 build on an ARM PC says `"arm64"` |
| `hostName` | string | the computer's network name (`"localhost"` on a phone) |
| `machineId` | string | Windows' MachineGuid, Linux's /etc/machine-id, the Mac's hardware UUID; empty on Android and iOS |

Rust reads them from `rdil_ui::screen::platform::system_info()`,
`rdil_ui::screen::platform::is_desktop()` and `os_name()` (`crates/rdil-ui/src/screen.rs`), and whether the
device runs on external power from `rdil::host::platform::power()` (`known`, `plugged`,
the battery `level`: Android's sticky BATTERY_CHANGED, Windows'
GetSystemPowerStatus, Linux's /sys/class/power_supply; not known on the Mac, where
`plugged` is then true). On Windows and Linux the same module has three calls for before
there is a window: `pointer_screen()` (the screen the pointer is on, in physical pixels;
`None` under Wayland, which does not say), `start_on_screen(&screen)` (the main window
opens there, so that full screen takes that screen; called before `run()`) and
`message_box(title, text)` (a message with an OK button; on Linux zenity or kdialog, and
stderr always). The preview showing
another system (`--os ios`, an iPhone preset) answers as that system: its `os`,
`name` and `productType`, `isMobile`, `arch` `"arm64"`, nothing else.

**`Application.state`** is `"active"`, `"inactive"` (visible without focus: a
dialog over the app, the notification shade), `"suspended"` (not visible; the
process may be killed without another word) or `"hidden"`;
`Application.active` is the first of those as a bool.
`Dil.application.keyboardNavigation` is whether the keyboard is what is in
use -- true from a key going down or a focus no pointer gave, false from a
click or a tap -- which the controls' `visualFocus` asks besides the focus.
Two handlers on a
component's root hear it change:

```dil
MainScreen : VerticalLayout {
    property int refreshes: 0
    property int saves: 0
    function refresh() { refreshes += 1 }
    function save()    { saves += 1 }

    onActivated: refresh()     // came to the foreground, from anything else
    onSuspended: save()        // stopped being visible: suspended or hidden
}
```

They count transitions rather than sampling the state, since a host draws
nothing while it is in the background: a suspension and the return that ended
it both run, in that order, even with no frame between them. The Android host
builds one frame the moment the app is stopped -- no surface is needed, and no GL
is touched -- so `onSuspended` runs before the process can be killed, not when
it comes back.

**The clipboard.** `Clipboard.text` reads it and `Clipboard.setText(s)` writes
it, from a handler. The system clipboard is read only when something reads
`Clipboard.text` after the app became active again: from Android 12 on every
read shows the user a toast, so an app that never reads it never touches it.

Beyond text, a picture and a list of files travel as files, since rdil has no
picture value:

| | |
|---|---|
| `Clipboard.hasImage` | whether it holds a picture (read without reading the picture) |
| `Clipboard.image` | `"image://clipboard/<n>"` while it does, `""` when not -- `Image { source: Clipboard.image }` shows it, and the name changes with the picture, so the Image is never stale |
| `Clipboard.saveImage(path)` | the picture into a `.png` or `.jpg`; true when written |
| `Clipboard.setImage(path)` | a PNG, JPEG or GIF file onto the clipboard |
| `Clipboard.files` | the files a file manager copied, as local paths |
| `Clipboard.setFiles(paths)` | files onto it, as Explorer's or Finder's Copy puts them |

A relative path is in the app's files directory, as `AudioRecorder`'s is. The
calls are handler-only and say whether they happened. On Android, what another
app put is a `content://` item, copied to the cache when read; writing hands
out rdil's FileProvider, which the build turns on by itself (and merges into the
manifest) when a screen calls `setImage` or `setFiles` -- seen at configure time,
so a call added later needs a reconfigure. Windows puts a picture as `PNG` and
`CF_DIBV5`, files as `CF_HDROP`; Linux as `image/png` and `text/uri-list` (plus
GNOME's copied-files). An app that names none of these links none of it.

HTML and any MIME type, in a mime data's shape:

| | |
|---|---|
| `Clipboard.html` | the HTML on it, `""` when there is none |
| `Clipboard.formats` | the MIME types it offers, a `list<string>` |
| `Clipboard.hasFormat(mime)`, `Clipboard.data(mime)` | whether it offers one, and that one's content as text; both may sit in a binding |
| `Clipboard.setHtml(html, plain)` | HTML, with a plain-text twin for apps that take only text (the HTML itself when left out) |
| `Clipboard.setData(mime, data)` | any type: `Clipboard.setData("application/x-notes", json)` |

Windows keeps HTML as `HTML Format` and any other type as a format registered
under its MIME name, the Mac and iOS as the UTI the type
names; Linux as the selection's own targets; Android as ClipData's HTML text, any
other type as a file the FileProvider hands out.

**Opening a link.** `Dil.openUrlExternally(url)`, from a handler, hands the URL to
whatever the system opens it with -- a browser, the dialer for `tel:`, mail for
`mailto:` -- and is true when something did. On Android it is an `ACTION_VIEW`
intent; on Windows and in the preview the shell; on Linux the OpenURI portal, or
`xdg-open`; on the Mac `NSWorkspace`.

**`persist property`** keeps a value across the app being killed and started
again, saved under `"<Component>.<property>"`:

```dil
MainScreen : VerticalLayout {
    persist property int    page: 0      // the app reopens on the tab it was left on
    persist property string lastUser: ""
}
```

The value is read back when the component is built -- the default is what a
first run gets -- and written whenever it moves, whoever moved it: a handler,
a setter from Rust, a state. Only a property the component owns can persist: one
computed from other values would be recomputed over the restored value on the
first frame, and an alias, a `bind` or `state` has no value of its own to keep.
It takes bool, int, real, string and color, and -- kept as JSON text -- a list, a
struct or an enum (an enum by its value's name, so reordering the enum keeps
what was saved).

A `persist` property of an element in a repeated block is kept for each copy:
under the row's `key` or `id` field when the model's rows have one, else under
the copy's index -- `"<Component>.<property>[<key>]"`. `persist(key: expr)` says
what tells the copies apart:

```dil
struct Book { isbn: string, title: string }

Shelf : Column {
    property list<Book> books: []
    for book in books {
        Rectangle {
            width: 200; height: 40
            persist(key: book.isbn) property bool expanded: false
            TapHandler { onTapped: { expanded = !expanded } }
        }
    }
}
```

The store (`crates/rdil-ui/src/settings.rs`) is one text file of `key=value` lines,
in the app's internal storage on Android (`rdil_host_android::open_settings()`), not
SharedPreferences -- the same file and the same code in the preview, where it
is only kept on disk with `--settings <file>`, so a screenshot always starts
from the defaults. A write goes straight through to the file, via a temporary
renamed into place, since a persisted value moves rarely and losing one to a
kill is worse than the write; `rdil_ui::settings::set_autoflush(false)` holds them
for a burst.

**Back** walks a chain, the first that takes it ending it:

1. what is drawn over the screen: a popup, a menu, a combo box's list, a
   drawer that is out;
2. a row swiped aside;
3. a StackView with a page to go back to;
4. the screen's own `onBackPressed`, a handler on a component's root that
   returns whether it took the key -- a page component the screen holds is
   asked before the screen, and only while it is shown;
5. the app, which on Android leaves.

```dil
MainScreen : VerticalLayout {
    property int page: 0

    onBackPressed: {
        if (page != 0) {
            page = 0
            return true
        }
        return false          // falling off the end is false too
    }
}
```

The order is fixed by kind rather than by which was used first. Escape is Back
in the preview.

**Closing the app's window.** On the desktop the user closing the window -- its
close button, Alt+F4, the taskbar -- asks the ApplicationWindow's `onClosing`
first, as a `Window`'s is asked, and `close.accepted = false` keeps the window
up: the place to ask about unsaved work. `close()` on the window closes it as
the close button would, `onClosing` asked again, so an app that refused calls
it once it has its answer:

```dil
Main : ApplicationWindow {
    id: main
    property bool edited: false

    onClosing: (close) => {
        if (edited) {
            close.accepted = false
            saveFirst.open()          // Save / Discard / Cancel
        }
    }

    function save() { edited = false }

    Dialog {
        id: saveFirst
        title: "Save the changes?"
        standardButtons: Dialog.Save | Dialog.Discard | Dialog.Cancel
        onAccepted: {
            save()
            main.close()              // asks onClosing again: nothing unsaved now
        }
        onDiscarded: {
            main.edited = false
            main.close()
        }
    }
}
```

A quit that is not the user's close (`app_window::quit()`, a tray's Exit) asks
nothing. With a tray icon keeping the app running, a close that is not refused
hides the window, as before. On a phone the system ends the app and `close()`
does nothing; there `onClosing` is the screen's word on Back, as it is on the
desktop too when the root has no `onBackPressed` of its own -- with one, Back
goes to `onBackPressed` and `onClosing` hears the window's close alone.

**The host's half.** `crates/rdil-ui/src/screen.rs` is what a host pushes into, and
`rdil-ui` does it for both platforms:

```rust
// rdil-host-android (crates/rdil-host-android/src/app.rs) does all of this itself:
// the clipboard and URL hooks, the settings file, the display's scale and safe area each
// frame, configuration changes, and the lifecycle (DIL's dil::android::attach(),
// open_settings(), push_screen(), begin_fullscreen(), config_changed(), set_lifecycle()).
```

`rdil_host_android::scale()` follows the configuration, so the display-size setting
changes the scale without a restart. `crates/rdil-alarm/src/android.rs` is the whole of it,
including the surfaceless frame on `APP_CMD_STOP`.

### Starting programs: Process and rdil_process

Desktop only, and opt-in: the `process` feature builds it (Android and iOS
cannot start programs, so there the word changes nothing). Without the word a
desktop app that uses it fails to link with an undefined
`rdil_process::Process::start`.

```rust
use rdil_process::{Options, Process};

let o = Options {
    program: "adb".into(),                              // a path, or a name on PATH
    args: vec!["devices".into(), "-l".into()],
    cwd: project_dir.clone(),                           // "": this process's own
    env: vec![("ANDROID_SERIAL".into(), serial.clone())], // an empty value removes one
    ..Default::default()
};
let p = Process::start(cx, &o);
if !p.valid() {
    report(p.error());
}
p.on_stdout(|cx, chunk| listing(cx, chunk));
p.on_exit(|cx, code| done(cx, code));
p.write(b"input\n");                                    // queued; never blocks the frame thread
p.close_stdin();
```

Every callback runs on the frame thread, through `poster.post()`: each stream's
chunks in the order the program wrote them -- a line may be split between two --
and `on_exit` last, after the whole of both. `merge_stderr` sends standard error
down the output's pipe, interleaved as written. `write()` queues bytes for a
thread of the process's own, so a program that never reads its input cannot
stall anything. `kill()` ends it; `on_exit` still follows. A `Process` is a handle
that copies cheaply, and when the last copy goes the program is killed and no
callback of it runs again. With `kill_with_parent` (the default) it also dies with
this process, crash included: a kill-on-close job on Windows, `PR_SET_PDEATHSIG`
on Linux; macOS has no such thing. `split_command_line()` and
`join_command_line()` are Windows' quoting rules both ways.

For a shutdown that gives a child a grace period, `terminate()` asks it to end
(SIGTERM on Linux and macOS; false on Windows, which has no such request for a
program without a window), `wait_for_exit(ms)` blocks until it has, and `kill()`
is the last word. `detach()` gives a program up: no callback again, not killed
with the last handle, its output read and dropped so it never blocks on a full
pipe. `find_program(name)` is what a name means -- a path as it is, else the
first match on PATH (".exe" added on Windows) -- or "" when there is none.

A question for a command-line tool, answered in one call on the calling thread
(any thread, the frame thread included):

```rust
let o = rdil_process::Options { program: adb_path.clone(), args: vec!["devices".into(), "-l".into()], ..Default::default() };
let r = rdil_process::run(&o, 5000, true);   // ms; killed when it runs over
if r.started && !r.timed_out && r.exit_code == 0 {
    parse(&r.output);
}
```

`output` holds both streams as they arrived. After the timeout the program is
killed, unless `run(o, ms, false)`: that walks away and leaves it running, for
one that must not die half way (adb forking its daemon) -- give it
`kill_with_parent = false` as well.

In a `.dil` it is an element, as follows:

```dil fragment
Process {
    id: adb
    program: "adb"
    onStandardOutputReceived: { listing += data }
    onFinished: { status = exitCode == 0 ? "ok" : "adb failed" }
}
Button { onClicked: adb.startWith("adb", ["devices", "-l"]) }
```

`program`, `workingDirectory` and `mergeStandardError` are written; `arguments`,
`running`, `processId`, `exitCode` and `errorString` are read (a native object's
list is the class's to set: `setArguments()` or `startWith()` give it);
`start()`, `startWith(program, arguments)`, `setEnv(name, value)`, `write(text)`,
`closeWriteChannel()` and `kill()` are called; `started`,
`standardOutputReceived(data)`, `standardErrorReceived(data)`,
`finished(exitCode)` and `errorOccurred(message)` are handled. It is declared in
`controls/common/process.dil` over `rdil_process::object::ProcessClient`, and its program is
killed with the component that holds it. DIL's `dil/process/test` is its suite.

### The photo library: rdil_media

What a gallery needs: the device's photos and videos, the albums they are in,
their thumbnails and pictures, and trashing, deleting and moving them. Opt-in:
the `media_library` feature; without the word an app that calls it fails to
link with an undefined `rdil_media::...`.

On Android it is MediaStore, through Java of its own (`crates/rdil-media/java/dil/DilMedia.java`,
a dex embedded in `libmain.so` like `image_heic`'s). An **album is a folder**:
MediaStore's buckets, named by their path relative to the volume with
MediaStore's trailing slash (`"DCIM/Camera/"`, `"Pictures/Screenshots/"`), which
is what a gallery's "Photos on device" shows. Moving a picture to another album
moves its file. On a desktop and in the preview the same calls run over a folder
of pictures -- `set_desktop_root()`, `$DIL_MEDIA_ROOT`, else the user's Pictures
-- each subfolder an album, the trash a `.dil-trash` folder beside them, JPEG and
PNG decoded by rdil's own decoders: enough to run and test a gallery off the
phone.

```rust
use rdil_media::{Access, Query};

if rdil_media::access() != Access::All {
    rdil_media::request_access();                         // Android 11+: the all-files page; look again on resume
}

for a in rdil_media::albums().unwrap_or_default() {       // newest first
    show(&a.folder, &a.name, a.count, &a.cover_key());
}

let q = Query { folder: "DCIM/Camera/".into(), ..Default::default() }; // "" = everything; trashed: the trash
let items = rdil_media::items(&q).unwrap_or_default();   // newest first; id, kind, name, path, size, dates...

rdil_media::trash(&items[..1], true);                     // the system trash (Android 11+), 30 days
rdil_media::share(&items[..2], "Share");                  // the share sheet, content:// URIs granted
let went = rdil_media::ids();                             // every (kind, id) still there: cheap, for deletions
let dir = rdil_media::folder_path("DCIM/Camera/");        // where an album is on disk, to write a file into
rdil_media::scan(&[format!("{dir}IMG_1.jpg")]);           // made known to MediaStore now (waits)
rdil_media::move_to(&items[1..2], &rdil_media::album_folder_for("Trip")); // "Pictures/Trip/", made if new
let g = rdil_media::generation();                         // grows on any change: a cheap poll
```

Pictures for an `Image`: `register_image_providers()` (once, from `dil_main()`)
installs two sized providers, so

```dil fragment
Image { source: "image://dilthumb/" + key; asynchronous: true; sourceSize.width: cell }
Image { source: "image://dilmedia/" + key; asynchronous: true; sourceSize.width: width * Screen.devicePixelRatio }
```

show the system's cached thumbnail (`ContentResolver.loadThumbnail`: no decode
of the photo once the system has one, HEIC and videos included) and the picture
itself decoded at the size asked for (`ImageDecoder`: upright, HEIC included).
`key` is `Item::key()` -- `"i<id>"` or `"v<id>"` -- and anything after a further
`/` is ignored, so appending the modification time makes an edited photo a new
picture to the cache. Bitmaps cross through jnigraphics, never as a Java
`int[]`.

Every call blocks (a query or an update) and may come from any thread; lists
cross JNI as one packed `byte[]`, so ten thousand rows are one call. The
permissions are the app manifest's: `MANAGE_EXTERNAL_STORAGE` for a gallery
that trashes and moves other apps' pictures without a prompt per change,
`READ_MEDIA_IMAGES`/`READ_MEDIA_VIDEO` (or `READ_EXTERNAL_STORAGE` before
Android 13) to read, and `requestLegacyExternalStorage` for Android 10.
`watch_uris()` are the URIs a `rdil_work` content trigger watches for new
pictures ([Background work](#background-work)).

Keeping a copy of the library up to date costs little: read `generation()`
first, ask `items()` with `Query::since_generation` set to the last one seen
(MediaStore's `GENERATION_MODIFIED`, Android 11+: what is new or edited), and
compare `ids()` -- every item's kind and id, nothing else -- with the copy to
find what went. Generations are per volume and `generation()` adds them up, so
with an SD card too look at everything. The desktop backend keeps a made-up
change log so the same code runs (and is tested) there: each item takes the
generation at which it was first seen as it is.

### The system tray: SystemTrayIcon and rdil_tray

An icon in the desktop's tray -- the notification area on Windows, a
StatusNotifierItem on Linux, a status item in the macOS menu bar -- with a
tooltip, a menu, clicks and messages, and the app's own window shown, hidden and
closed-to-tray from it. Opt-in: the `system_tray` feature.

```dil fragment
SystemTrayIcon {
    id: tray
    shown: true                          // `visible`
    icon: ""                             // "": the app's own; else a PNG or JPEG file
    tooltip: "an app: {Srv.onlineCount} connected"
    closeHidesWindow: tray.available     // the window's close button hides it; tray.quit() ends the app
    menu: [
        TrayMenuItem { id: "status", text: Srv.statusText, disabled: true },
        TrayMenuItem { separator: true },
        TrayMenuItem { id: "show", text: "Show" },
        TrayMenuItem { id: "quiet", text: "Quiet", checkable: true, checked: app.quiet },
        TrayMenuItem { id: "more", text: "More" },
        TrayMenuItem { id: "log", text: "Open the log", parent: "more" },   // a submenu
        TrayMenuItem { id: "quit", text: "Exit" }
    ]
    onActivated: (reason) => { if reason == SystemTrayIcon.Trigger { tray.toggleWindow() } }
    onTriggered: (id) => {
        if id == "quit" { tray.quit() }
        else if id == "quiet" { app.quiet = !app.quiet }      // the tray does not flip it: the binding does
        else if id == "show" { tray.showWindow() }
    }
    onMessageClicked: { tray.showWindow() }
}
Button { text: "Tell"; onClicked: { tray.showMessage("Done", "3 photos received", SystemTrayIcon.Information) } }
```

| | |
| --- | --- |
| `shown`, `icon`, `tooltip`, `title`, `menu`, `closeHidesWindow` | what it shows and does; any of them may be bound, and a change is sent at once |
| `available`, `windowShown`, `iconError` | read only: the desktop has a tray; the app's window is up; `icon` could not be read |
| `activated(reason)`, `triggered(id)`, `messageClicked()` | callbacks, on the frame thread; `reason` is `SystemTrayIcon.Trigger`, `DoubleClick`, `MiddleClick` or `Context` (numbered) |
| `showMessage(title, text, icon)`, `show()`, `hide()`, `showWindow()`, `hideWindow()`, `toggleWindow()`, `quit()` | functions; `quit()` ends the app even while closing only hides its window |

`TrayMenuItem` is `{ id, text, disabled, checkable, checked, separator, parent }`:
a struct's fields start false, hence `disabled` rather than `enabled`; `parent`
names the item a submenu hangs from.

Rust has the same in `crates/rdil-tray/` (`set_menu()`, `set_tooltip()`,
`set_icon_file()` or `set_icon_rgba()`, `show()`, `show_message()`, and
`set_events()` for the callbacks) and the window in
`crates/rdil-ui/src/app_window.rs` (`show()`, `hide()`, `shown()`, `quit()`,
`set_close_hides()`, and `set_start_hidden()` from `dil_main()` for an app started in the
tray), which each desktop host answers -- Windows with
`ShowWindow`, Linux by unmapping on X11 and minimising on Wayland (which has no
hiding a window short of destroying it); elsewhere they answer false.

- **Windows**: `Shell_NotifyIcon` (version 4) and a native popup menu, owned by a
  hidden window of the frame thread; added again when Explorer restarts; the
  exe's own icon when `icon` is empty; messages are the shell's balloons (toasts
  on Windows 10 and 11). Windows 11 puts a new icon in the overflow until the
  user pins it.
- **Linux**: `org.kde.StatusNotifierItem` and `com.canonical.dbusmenu`, exported
  on a session-bus connection of the tray's own (rdil's own D-Bus client: no
  libappindicator, no GTK), answered on a thread of its own however busy the
  app is, and registered with `org.kde.StatusNotifierWatcher`
  -- again whenever the watcher comes back. KDE, XFCE, Cinnamon, MATE, LXQt and
  Budgie show it; GNOME with the AppIndicator extension. `available` is false
  with no watcher. The icon is the app id's name and the PNG beside the binary
  as pixels; messages go through `org.freedesktop.Notifications`. Written
  without a Linux desktop to try it on.
- **macOS**: an `NSStatusItem` with an `NSMenu` (a click opens the menu, as status
  items do); written without a Mac to try it on.
- **Android, iOS**: `available` is false and everything is a no-op.

One icon per app.

### The desktop's own state: autostart, volume, load, now playing, taskbar progress

Five small desktop modules, each opt-in with its own feature and each a
no-op that says so on Android and iOS. The macOS backends were written without
a Mac to try them on.

**Start at login** -- `autostart`, `crates/rdil-autostart/`:

```rust
let e = rdil_autostart::Entry {
    name: "an app Server".into(),    // what the system's startup list shows
    args: vec!["--tray".into()],          // after the executable
    ..Default::default()
};
let _ = rdil_autostart::set(true, &e);    // Err(why) when it cannot be written
let on = rdil_autostart::enabled(&e);     // read from the system each time
```

The per-user Run key on Windows (a value named after the app id), an XDG
`autostart/<id>.desktop` on Linux (an AppImage starts the image, not its
mount), a LaunchAgent plist with `RunAtLoad` on macOS. `enabled()` is true only
when the entry starts *this* executable with these arguments, so a moved copy
or an older build reads as off and `set(true)` puts it right.

**The master volume** -- `system_volume`, `crates/rdil-volume/`:
`level()` (0..100, -1 when it cannot say), `set_level()`, `adjust(delta)` (which
unmutes, as a volume key does), `muted()` (1, 0 or -1), `set_muted()` and
`toggle_muted()`, always on the current default output: Core Audio on Windows,
PulseAudio's default sink on Linux (PipeWire answers it too; libpulse is opened
at run time, and without it `available()` is false), CoreAudio on macOS. Each
call asks the system then and there, so a caller that shows the level polls it.

**How busy the machine is** -- `system_stats`, `crates/rdil-sysstats/`:

```rust
let mut s = rdil_sysstats::Sampler::new(); // keep it: rates are between two samples
let x = s.sample();                         // once a second or so
if x.cpu >= 0 {
    cpu_label = format!("{}%", x.cpu);
}
```

`cpu`, `ram_percent`, `ram_used_gib`, `gpu`, `net_down_kib`/`net_up_kib` (KiB/s),
`disk_percent`, `battery_percent` and `battery_charging`; each is -1 when the
machine cannot say -- a desktop has no battery, macOS gives a program no GPU or
disk load, and the first sample has no rates. PDH, `GlobalMemoryStatusEx` and
`GetIfTable2` on Windows (hardware interfaces only, so virtual adapters do not
count twice), `/proc` and `/sys` on Linux, Mach and IOKit on macOS.

**What is playing** -- `now_playing`, `crates/rdil-nowplaying/`: the
media session the taskbar's flyout, the lock screen or the menu bar shows,
whichever program owns it.

```rust
use rdil_nowplaying::{Command, Options};

let o = Options { artwork: true, ..Default::default() };   // the cover too
rdil_nowplaying::start(cx, o, |cx, s| {
    show(cx, if s.valid { format!("{} - {}", s.title, s.artist) } else { String::new() });
});
rdil_nowplaying::send(Command::Next);
```

`on_change` runs on the frame thread when anything but the position moves; the
position moves on its own while playing, so a caller that shows it reads
`live_position()` when it draws. A field the system does not report is empty or
-1, and `controls_known` false leaves `controls` meaning nothing. Windows reads
the Global System Media Transport Controls through WinRT's ABI (no Rust/WinRT,
no exceptions); Linux reads MPRIS over the session bus with `rdil_dbus` (the
first player that is playing, else the first with a track); macOS asks
MediaRemote, which macOS 15.4 and later refuse to programs Apple has not
entitled. One watcher per process.

**A progress bar on the app's button** -- `taskbar_progress`,
`crates/rdil-ui/`: the bar a copy or a download shows on the
taskbar button (Windows), the Dock icon (macOS) or the launcher icon (Linux).

```dil fragment
Button { text: "Copy"; onClicked: { Dil.taskbarProgress.start() } }   // indeterminate
// ... as it goes:
Dil.taskbarProgress.set(job.percent)     // 0..100, normal colour
Dil.taskbarProgress.pause()              // the bar as it is, paused colour
Dil.taskbarProgress.error()              // the bar as it is, error colour
Dil.taskbarProgress.end()                // gone
```

Rust has the same five in `rdil_ui::taskbar` (`start()`, `set(percent)`,
`pause()`, `error()`, `end()`) plus `available()`. `start()` is indeterminate
until the first `set()`; `set()` ends a pause or an error; `pause()` and `error()`
keep the value and change only the colour, a full bar while indeterminate. Each
takes a Window last, optionally (none is the app's own): only Windows has a
button per window -- the app's own and each `independent` Window -- so only there
does it choose; macOS and Linux have one icon and show the last call made.
Windows uses `ITaskbarList3` (put back when the shell makes the button again:
Explorer restarted, the window hidden and shown); Linux sends
`com.canonical.Unity.LauncherEntry` updates over the session bus, which KDE
Plasma, Ubuntu Dock, Dash to Panel, Plank and Latte show (stock GNOME does not),
with `error()` as `urgent` and indeterminate as an empty bar, matched by the
Linux manifest's `desktop_id` (default: the app id); macOS draws the bar over
the Dock icon itself (accent, yellow, red; a sliding segment while
indeterminate). A .dil that writes `Dil.taskbarProgress` without the word is a
rdilc error that names it. `samples/taskbarprogress` tries every call.

`tests/desktop-system` is their suite.

### Text editing

`TextInput` edits one line and `TextEdit` any number of them. Both are drawn by
rdil -- the text, the selection, the cursor, and on a phone the handles and the bar
of what can be done with a selection -- and measure and draw text through the
font interface in `crates/rdil-render/`, the same one a Text uses.

```dil
Entry : Column {
    property string code: ""

    TextInput {
        id: pin
        width: 110
        height: 24
        placeholderText: "0-9999"
        inputMethodHints: Dil.ImhDigitsOnly
        validator: IntValidator { bottom: 0; top: 9999 }
        color: acceptableInput ? "#e8e8f0" : "#e0a030"
        onAccepted: { code = pin.text }
    }

    TextEdit {
        width: 300
        height: contentHeight
        wrapMode: TextEdit.WordWrap
        placeholderText: "Notes"
    }
}
```

`text` reads and writes UTF-8, and every position -- `cursorPosition`,
`selectionStart`, what `select()` takes -- counts code points, as rdil's string
builtins do. Any character is kept and edited, and drawn with the face's own
glyph -- or its replacement character, when the face has none.

**What they take.** `text` and `cursorPosition`, set by a binding or a handler
and changed by the user as they edit, read back each frame; `color`,
`selectionColor`, `selectedTextColor`, `placeholderText` and
`placeholderTextColor`, `pixelSize` or `font.pixelSize`, `cursorWidth`,
`horizontalAlignment`, `readOnly`, `activeFocusOnPress`, `selectByMouse`,
`persistentSelection`, `clip` and `inputMethodHints` (`Dil.Imh*` flags,
joined with `|`). A TextInput also takes `echoMode` (`TextInput.Normal`,
`NoEcho`, `Password`, `PasswordEchoOnEdit`, whose dots are drawn rather than
typed), `passwordCharacter`, `maximumLength`, `autoScroll` and `validator` -- a
TextField takes `validator` too, which is a TextInput; a
TextEdit takes `wrapMode` (`TextEdit.NoWrap`, `WordWrap`, `WrapAnywhere`,
`Wrap`).

**What they report.** `length`, `selectionStart`, `selectionEnd`,
`selectedText`, `inputMethodComposing`, `preeditText`, `canUndo`, `canRedo`,
`canPaste`, `cursorVisible`, `contentWidth` and `contentHeight`; a TextInput's
`displayText` and `acceptableInput`, and a TextEdit's `lineCount`. Their signals:
`onAccepted`, `onEditingFinished` and `onTextEdited` on a TextInput --
Return, or Done on a phone's keyboard, accepts when the input is acceptable,
and losing focus finishes the edit -- and `onEditingFinished` on a TextEdit.
Their methods, from a handler: `selectAll()`, `select(start, end)`,
`deselect()`, `cut()`, `copy()`, `paste()`, `insert(position, text)`,
`remove(start, end)`, `undo()`, `redo()`, `clear()`, `positionAt(x)` -- a
TextEdit's `positionAt(x, y)` -- and `forceActiveFocus()`. `insert()` and
`remove()` leave the caret and the selection with the text they were in, as
They do: text put in or taken out before them moves them along, and nothing
else does.

**Keys.** As desktop editors have them. Ctrl+Left and
Ctrl+Right step by words, and a run of punctuation is a stop of its own, as is
a line break; Ctrl+Backspace and Ctrl+Delete take the same steps (an emoji or a
symbol is punctuation here, where some editors read it as a letter). Left, Right and
Delete go by whole characters as a reader sees them (a flag, an emoji family, a
letter with its accents); Backspace takes one code point, so an accent comes
off its letter, but an emoji whole. In a TextEdit, Up and Down keep to the
column they started from until something else moves the caret, and Shift+Down
on the last line selects to the end of the text. A TextEdit's lines wrap where
Unicode says a line may break (UAX #14), as a Text's do: after a hyphen and
between ideographs, not only at a space. End on a line broken inside a word
leaves the caret at that line's end (elsewhere it may go to the next line's start,
which is the same position). A one-line editor also takes
Ctrl+Home and Ctrl+End, which TextInput lets go.

**Input masks.** `inputMask` takes the mask characters -- `9` a digit, `0` an
optional one, `A`/`a` a letter, `N`/`n` a letter or digit, `X`/`x` anything,
`D`/`d` 1 to 9, `#` a digit or sign, `H`/`h` hex, `B`/`b` binary, `>` `<` `!` for
case, `\` to escape one, and `;c` at the end for the blank -- and anything else is
a separator. Each character typed is checked against the slot it lands in and
refused when it does not fit; separators are put in as they are reached, so
`19910203` typed into `"9999-99-99"` reads `1991-02-03`, and pasted or set text is
read through the mask the same way. `acceptableInput` is false until every
required slot is filled. The empty slots are not drawn (a
`placeholderText` says the shape) and the text holds what was typed so far rather
than a full-width template. A TextField passes it through.

```dil
TextField { inputMask: "9999-99-99"; placeholderText: "YYYY-MM-DD" }
```

**Validators.** Three of them, written as elements, as the value of
`validator`:

```dil
TextInput { validator: IntValidator { bottom: 0; top: 99 } }
TextInput { validator: DoubleValidator { bottom: 0; top: 10; decimals: 2; notation: DoubleValidator.StandardNotation } }
TextInput { validator: RegularExpressionValidator { regularExpression: /[A-Z]{2}-\d{3}/ } }
```

An edit that would leave the text Invalid does not happen; Intermediate is let
through and leaves `acceptableInput` false. IntValidator and DoubleValidator
follow the usual rules in the C locale; an IntValidator's `locale: "C"` is taken and
changes nothing. A pattern is written literally -- the usual
`/pattern/flags`, or a string with no braces in it, since those interpolate -- and
rdilc compiles it into a table the device matches with, so no parser is carried.
The subset: literals and escapes, `.`, classes and negated classes,
`\d \D \w \W \s \S`, `* + ?` and `{n} {n,} {n,m}`, groups, `(?: )` groups and
alternation, `^` at the start and `$` at the end, and the flag `i`. It is matched
against the whole text, and the same table answers Intermediate: the text so far
is the start of a match. Anything else -- lookarounds, backreferences, `\b`,
Unicode properties, other flags -- is a rdilc error that names it.

**Keys.** Typing; Left and Right, Home and End, with Shift to select and Ctrl a
word at a time; Backspace and Delete, with Ctrl a word; Ctrl+A, Ctrl+C, Ctrl+X,
Ctrl+V, Ctrl+Z, Ctrl+Y and Ctrl+Shift+Z. A TextEdit adds Up and Down, which keep
to the column they started from, Home and End on the line, and Return, which
types a line break; a TextInput's Return accepts and goes on. A key
at the edge -- Left at the start -- is not taken, so KeyNavigation around a field
still works, and a focused editor takes its typing and editing keys before any
`Shortcut` hears them.

**The pointer.** A mouse press places the cursor, and a drag selects from its first
move; with Shift held the press extends the selection to where it lands. A double
click selects a word, and a drag that follows it goes on by words; a third click
selects the line, or in a TextEdit the paragraph. Only the left button does any of
it: a right click leaves the cursor and the selection where they are and goes to
what is under the field, a menu's MouseArea say. A finger
acts on its release, so one that was scrolling a list does not move a field's
cursor: a tap places the cursor and shows a handle under it, a double tap selects
a word, and a long press selects a word and shows a handle at each end and a bar
with Cut, Copy, Paste and Select all, as each applies. A handle drags an end of
the selection; tapping the cursor's handle opens the bar; typing, or a press
anywhere else, puts them away. They are drawn in Material's look by rdil, above the
whole screen -- the overlay in `crates/rdil-ui/src/input.rs`, painted after the
component and asked about a press before any item -- and every colour and length
is a runtime field a theme can set.

**The clipboard** is the platform's: `rdil_ui::screen::clipboard::text(cx)` and
`set_text(cx, s)`, which the host glue defines -- ClipboardManager on
Android, the Win32 clipboard in the preview.

**The input method.** NativeActivity has no View that edits text, so an input
method can connect to nothing and sends raw key events at best. rdil brings one:
`crates/rdil-host-android/java/embedded/dil/DilInputView.java`, compiled by javac and d8 while the
app builds and carried inside `libmain.so` as bytes, then loaded with
`InMemoryDexClassLoader` -- on API 24 and 25, from a read-only file in the code
cache with `DexClassLoader` -- so the manifest keeps `hasCode="false"` and the APK
has no `classes.dex`. This choice may be revisited. `build.ps1` finds a JDK
(`JAVA_HOME`, Android Studio's, or one under Program Files) and uses its javac, with
d8 and android.jar; without one the app still builds, and editors hear raw key
events.

While an editor has active focus the bridge's one-pixel View has focus too. What
the input method does -- commits, composing text, deletions, selection -- reaches
the editor in its next `build()`: composing text shows underlined, as
`preeditText`, and becomes `text` when committed; Done accepts. An edit the
validator or `maximumLength` refuses goes back to the input method as the text the
editor has instead. `inputMethodHints` and `echoMode` pick Android's input type,
as Android picks it: digits, a phone number, an email address, a password,
no suggestions, capitals. Back still closes the keyboard before an editor hears
it, and a tap on a focused field brings the keyboard back.

#### Keyboard avoidance

The screen is laid out in what the soft keyboard leaves. While an editor is served
the bridge measures, each frame, how much of the display's bottom the keyboard
covers -- from API 30 the input method's window insets, before that the change in the
window's visible frame -- and tells the host, which shrinks the frame it lays out in.
Nothing in the app has to ask: the page, a `footer`, an `ApplicationWindow`'s
contents and every Popup that places itself against the screen (a Dialog centres in
what is above the keyboard, and goes back when it closes) lay out again in the
smaller room, and a footer bar rides up with the keyboard.
`Screen.keyboardHeight` and `Screen.visibleHeight` are there for a screen that wants
to show or use the numbers.

What the smaller room can hide is the field being typed into. An editor with focus
asks whatever scrolls around it, nearest first, to bring it into view --
`Item::reveal(rect, margin)`, which a Flickable (so a ScrollView, a ListView, a
GridView, a TableView) answers by scrolling: a TextField's whole box, with its
padding, or a TextArea's caret line. It asks when it takes focus and whenever its
room changes, and keeps asking for 30 frames (the first three get frames of their
own, so an idle screen still draws nothing) so it follows the layout as it settles; a
Flickable that is being dragged, or that has nothing to scroll, declines, so it never
fights a finger. A field in no scroller needs nothing, and an editor without focus
asks nothing: a page does not move for a keyboard that is not for it. An app with no
editor pays for none of this.

A field takes focus from a **tap**, as usual on Android: a finger that starts on a
field to scroll the page neither focuses it nor raises the keyboard. A mouse
focuses on the press. `activeFocusOnPress: false` keeps a tap from focusing it.

**In the preview** the computer's keyboard types, through its layout and dead
keys, and the Windows clipboard is the clipboard; there is no input method.

### Layout

Two passes. `measure(constraints)` asks each item how big it would like to be —
`Text` calls `rdil_render::font::measure()`, `Rectangle` wants nothing, a layout sums or
grids its children. `arrange(rect)` then hands out final rectangles, distributing
slack by `stretch` and placing each child by `alignment`.

`VerticalLayout` and `HorizontalLayout` are one runtime class, `BoxLayout`,
written in terms of a main axis and a cross axis. After layout, `tick()` walks
the tree for anything that moves on its own — today, scroll inertia.

A `BoxLayout` can lay its children out in an order the app keeps rather than
the order they are written in: native code sets `order_fn` (and `order_ctx`),
which is handed the children and puts them in order in place, and calls
`reorder()` when the order it wants changes. The hook runs again before the next
measure whenever the children change -- a Repeater in the layout whose model
changes builds them again in the written order. Painting, taps and Tab follow the
same order. Nothing is built again; unset, a layout pays one test of a bool.

Some rules follow implicit sizes:

- **A child that fills an item sized by its content** (`width: content` on the
  item, `width: fill` on the child, or the same for heights) counts at its own
  content size, and then fills whatever size the item ends up with. This is a
  control whose content fills it: the implicit size, taken from the content, and
  the content given the whole control. A Pane's and a Frame's column is such a
  child, so a Pane a StackView or anchors make taller than its content hands the
  room to a `Layout.fillHeight` child, as a Pane does.
- **`implicitHeight` is the height at the width it was last given** for a wrapping
  Text, for a column (`VerticalLayout`) and for a StackLayout -- a slot's holder --
  so what holds one by its implicit height is as tall as the wrapped lines in it,
  one layout pass later.

### Reading other elements

A binding can read another element by its `id`, and its enclosing element as
`parent`:

```dil
Reads : VerticalLayout {
    Rectangle { id: box; width: 100% - 40; height: 48 }
    Rectangle { id: band; height: 8; color: "#7a5af0" }
    Text { id: label; text: "a label" }
    ScrollView { id: list; height: 60; Column { Text { text: "rows" } } }

    Rectangle {
        width:  box.width / 2           // resolved geometry, in dp
        height: 40
        radius: height / 2              // its own height, unqualified
        color:  band.color              // another element's declared property
    }
    Rectangle { width: label.implicitWidth + 16; height: 20 }   // content size
    Text { text: "{list.offset} of {list.contentHeight}" }       // scroll position
}
```

| name | on | reads |
|---|---|---|
| `x`, `y` | every element | resolved position in dp, relative to its parent |
| `width`, `height` | every element | resolved size in dp: what layout gave it, not what it asked for |
| `implicitWidth`, `implicitHeight` | every element | what its content measures to with no constraints; a wrapping Text's is its one-line width |
| `offset`, `contentWidth`, `contentHeight` | ScrollView | scroll position and content size, in dp |
| any declared property | every element | `color`, `text`, `spacing`, ... as its binding last computed it |

A binding that reads resolved geometry is worked out again whenever the component
is given a new box -- which includes the first time it is laid out at all -- and
whenever the element it reads comes out of a layout with another size (or, when
it reads x or y, somewhere else), compared once a frame. So one
on an element whose size is all constants, in a StackView page not yet shown or in
a copy a block made there, reads its real size once the page is shown rather than
keeping the 0 it saw before (`radius: width / 2` on a swatch).

`alignment`, `horizontalAlignment`, `orientation`, `layoutDirection`, `flow`, a
Grid's item alignments and anchor lines only take literals and cannot be read.

A bare name resolves innermost first: the element's own properties, then the
component's. The component *is* its root element, so its properties and the root
element's share one namespace, and declaring a component property with the name
of one of the root element's own is an error. To reach past a shadowing name,
qualify it: `root.color`.

A handler can assign component properties, a ScrollView's `offset`, and any
element property except the literal-only ones such as `alignment`. The name
resolves innermost first, as a read does:

```dil
Writes : VerticalLayout {
    id: root
    property color accent: "#7a5af0"

    ScrollView { id: list; height: 60; Column { Text { text: "rows" } } }
    Text { text: "back to top"; onClicked: list.offset = 0 }
    Rectangle { height: 40; color: root.accent; onClicked: color = "#e0a030" }
}
```

Assigning an element property that has a binding replaces the binding for good,
once tapped, the rectangle above ignores `root.accent`. rdilc knows
which bindings a handler can replace, so only those carry a bit that records it.
A property with no binding that a handler writes gets a slot of its own, so that
whatever reads it is recomputed. The layout model treats a written property as
able to hold any value, since the handler decides it at run time.

The binding may be the one a component gives its own root: with
`Box : Rectangle { width: big ? 200 : 100 }` and a `Box { id: box }` in a
screen, a handler's `box.width = 50` replaces it as well, and `big` changing
later leaves the 50.

A length or a place that is not a number -- `x: (parent.width - width) / (n - 1)`
while `n` is 1 divides nothing by nothing -- is taken as 0 for as long as it
lasts and does no lasting harm: the item and what it holds are back where they
belong when the value is a number again. A Shape's or a Canvas's point that is
not a number is left out, as an HTML canvas leaves out the call, and an item
whose `scale` or `rotation` is not a number is not drawn. Whatever else draws
with such a number -- a `radius`, a letter spacing, a gradient's line -- is
left out of the frame for as long as it lasts: no vertex that is not a number
reaches the graphics backend.

### Layout passes

Resolved geometry only exists after layout, and a size computed from it means
laying out again. rdil decides how often at compile time.

Every binding gets a *level*: how many layout passes must run before it can be
evaluated. A binding that reads resolved geometry sits one level above the size
bindings that can change what it reads; anything else sits at the level of what
it reads. An update recomputes level 0, lays out, recomputes level 1, lays out
again if a size changed, and so on, up to a pass count fixed at compile time.
Nothing loops to convergence at run time.

To know which bindings can change a piece of geometry, rdilc models what each
layout actually does, axis by axis. A child's width in a VerticalLayout comes
from the column's width, not from its siblings' heights; a child that does not
stretch is exactly as tall as it measures. So `width: box.width / 2` is two
passes rather than a cycle. A real loop is a compile error that names the path:

```
error: layout cycle: a.width -> (layout) -> b.width -> (layout) -> a.width
```

The pass count is capped, at 3 unless you say otherwise, and a chain that needs
more is an error that prints the chain. The cap is per UI:

```rust
// build.rs
rdilc::build::app(&["ui/main_screen.dil"], &rdilc::build::Options { max_layout_passes: 5, ..Default::default() });
```

Two things stay cheap on purpose. Content size depends only on the element's own
subtree, so `implicitWidth` is measured on demand and costs no layout pass. And a
Text's height only counts as changing with its string if it wraps or the string
could hold a newline, so a status line of numbers does not push everything that
stretches against it a pass later.

An element given a length -- `height: 72`, `width: 50% - 8` -- measures to that
length whatever is inside it, and the model knows it: a child placed from its
parent's height (`y: parent.height - 20`) is one more pass, not a cycle through
the parent's content. With `content`, `fill` or nothing written, the parent's
size does come from its children, and the same read is a real cycle.

A ScrollView's position is polled after scrolling advances each frame; when it
moved, bindings that read it are recomputed before paint, in the same frame.

### Incremental layout

A layout pass measures and arranges only what changed since the last one. Every
generated write to a property that affects layout -- a binding, a handler, a
state, an animation, an alias -- marks the element it wrote, and marking an
element marks everything holding it. A pass still starts at the root, but an
element nothing marked answers `measure` from the size it kept for the same
constraints, and one given the same rectangle is not arranged again. A clock
ticking once a second on the demo's 2,500-item screen measured about 15,700 times
and arranged about 4,900 times per tick; it now measures 21 times and arranges
19, and the pages that are not shown cost nothing. On the test phone
(<serial>, landscape) that tick's frame went from 32–42 ms of CPU to 9.5–12 ms,
most of what is left being paint; on the animated controls page the worst frame
each second went from 22–26 ms to 9–12 ms, and the frames over 12 ms from 8–14 a
second to 0–1.

Only the page a StackLayout shows is laid out; another is laid out when it is
shown, writing `currentIndex` being what marks the stack. And an element that
moved without changing size -- a sibling above it grew -- is shifted, with all it
holds, rather than arranged again, unless something in it places its content
itself (a Flickable and the views built on one, a PathView, a MultiEffect,
which are arranged). On the preview, the demo's first frame now measures 5,980
times and arranges 1,544, where it measured 14,425 and arranged 10,021, and
tapping through its fourteen pages and back costs 10,518 measures and 5,463
arranges where it cost 19,299 and 15,743 (DIL's `tools/gaps3/h8/layout-tour.ps1`).
An item Rust adds whose `arrange()` places anything by where the item is says so
by overriding `shifts_by_frame()` to return false.

What the runtime changes itself marks the same way: an editor's text, a picture
landing, an anchor animation's progress, a Flickable's standalone scroll bar, a
container gaining or losing a child. `TableView.forceLayout()` marks every cell.
A change of scale, zoom or font lays out everything.

Rust that writes an item's fields itself -- a hand-built tree, a wrapper around a
native view -- calls `cx.tree.relayout(item)` afterwards (or `cx.tree.rearrange(item)`
when only where its children go changed, or `cx.tree.relayout_all()`). A generated
setter already does; see [what a wrapper must do](#what-it-costs-and-what-it-logs).

Two switches, for when a layout looks wrong:

- `cx.tree.set_incremental_layout(false)`, the preview's
  `--no-incremental-layout`, or `adb shell setprop debug.dil.layout 0` on the
  phone (then any input, to wake it), lays out the whole tree on every pass, as
  rdil did before. `1` turns it back on.
- `cx.tree.set_layout_check(true)`, the preview's `--check-layout` or rdil_test's
  `-layout-check` (`DIL_LAYOUT_CHECK=1`), lays out the whole tree again after
  each incremental pass and reports every item the two place differently. A
  report is a mark missing somewhere. The preview prints the first 40 and the
  dump lists them; a rdil_test fails the test.

## The framework

Everything between the platform and a rdil screen is rdil's, not the app's:
the host crate's `Application` (`crates/rdil-host-android/src/app.rs`,
`crates/rdil-host-windows/src/app.rs`, ...) owns the window and its graphics
surface (EGL on Android, a Direct3D 11 swap chain on Windows), the
render-on-demand loop, the lifecycle, input, configuration changes, the debug
switches and the startup and frame logs. An app supplies a screen and, if it
wants one, a per-frame callback.

```rust
// main.rs
include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));
include!(concat!(env!("OUT_DIR"), "/dil_host_app.rs"));

fn main() -> std::process::ExitCode {
    dil_start(|app| app.run::<blank::Blank>())
}
```

`dil_main` is the app's one entry point on every platform. `android_main` (in
`crates/rdil-alarm/src/android.rs`) and `wWinMain` (in `crates/rdil-host-android/src/app.rs`) are
the hosts', and each brings its platform up, builds the `Application` and calls
`dil_main`; what it returns is the process's exit code on Windows.

The screen is a template argument rather than an object the app makes, because
*when* it is built matters: building it is when its `persist property` values are
read back, and that can only happen once the settings store is open. The
constructor opens it — along with attaching to the JVM and adding the
accessibility overlay — and `run()` builds the screen and does not return until
the activity is destroyed.

An app with Rust of its own has two places to put it. Once-only work goes between
the constructor and `run()`, where the platform is already live:

```rust
fn main() -> std::process::ExitCode {
    dil_start(|app| {
        rdil_ui::pictures::add_image_provider("swatch", swatch);
        app.run::<main_screen::MainScreen>()
    })
}
```

and work that has to happen inside the loop goes to `run()`'s callback, called
at the top of every frame that is *drawn* — an idle app draws none:

```rust
app.run_with::<main_screen::MainScreen>(|cx| {
    FRAMES.with(|f| f.set(f.get() + 1));
})
```

The callback is a generic parameter rather than a boxed closure: an app that passes none
(`run()`) pays nothing for the feature.

While it runs, an Application answers for the things an app might need:

| | |
| --- | --- |
| `with_cx(f)` | the context, for anything to do before the screen is built (hooks, models) |
| `scale()` | dp → px |
| `request_frame()` | draw one more; safe from any thread, and wakes an idle loop |
| `quit()` | finish the activity, or close the window |

The rest a C++ Application answers for (DIL's `screen()`, `safe_area()`, `dt()`, `time()`,
`frames()`) is the context's in rdil, read inside the per-frame callback or a native
body (`cx.now_ms()`, `Screen.*` in a `.dil`).

### Timers for Rust

What the `Timer` element is to a `.dil` file, `crates/rdil-ui/` is to
the Rust behind it — a service that looks again in a minute, a queue that
retries in five seconds, "once this stack has unwound":

```rust
use rdil_core::timer::{after, every, TimerHost};

let tick = every(cx, 60000.0, |cx| scheduler::check(cx));
after(cx, 0.0, |cx| queue::pump(cx));    // the next frame's tasks, not this call
cx.timers().cancel(tick);
```

The callback runs on the frame thread, from the frame-task hook, where a
`rdil_net` completion runs — so it may touch a screen or a global, and never
runs inside another callback's stack. What is due runs in the order it fell
due. The clock is the steady one and the host is asked for a frame at the
soonest deadline, so an idle app sleeps until then. Nothing runs while the
host draws no frames (on Android, while the activity has no window); what fell
due meanwhile runs once on the first frame back — an `every` does not replay
the intervals it missed. Start and cancel from the frame thread. An app that
starts none links none of it.

Work done on a thread of the app's own comes back with `poster.post()`, the one
call here that any thread may make:

```rust
let poster = rdil_core::PostHost::posted(cx).poster();
std::thread::spawn(move || {
    let key = derive_slowly();                                     // a second of hashing, say
    poster.post(move |cx| screen_state::set_key(cx, key));         // frame thread, next frame
});
```

The task runs at the top of the next frame, before the timers and every other
frame-task hook, and the host is woken for it; tasks run in the order they were
posted, and one posted from inside a task waits for the frame after.
`rdil_core::post::run_posted(cx)` runs what is waiting, for a test program with no frame
loop.

A module that hands work to the frame thread adds a frame task to the context
(`rdil_core::frame`, run by `run_frame_tasks(cx)` at the top of each frame); a module's
`install(cx)` does it, so an app calls nothing.

#### When a frame is on screen

A value set from Rust is in the screen's next build, which is not yet on screen.
When the frame thread stalls, two key presses can then run in one frame, and the
first one's change is never seen. To wait until a change has been shown:

```rust
let named = cx.build_serial();              // right after setting the value
cx.add_frame_shown_hook(|cx| {              // frame thread, after each frame shown
    if cx.shown_build_serial() > named_somewhere(cx) {
        cx.post(|cx| { /* it has been seen: go on */ });
    }
});
```

`Cx::build_serial()` counts the builds of the screen; `Cx::shown_build_serial()` is the
newest one on screen (a frame that changed nothing still counts: the window shows it
already). `Cx::last_frame_ms()` is how long the frame just shown took from its start. The
Windows host reports each frame as it presents it; on the other hosts a build counts as
shown by the start of the next frame, and `last_frame_ms()` reads 0. A hook is a function
or a closure that captures nothing (what it needs is kept in the context:
`Cx::module::<T>()`), and one that changes the screen posts that work: a frame is not asked
for from inside one. an app (DIL's) uses this to play each key press only once the
previous picture has been seen.

### A background thread: SerialWorker and Coalescer

Two small pieces for Rust that owns a thread of its own -- a link to a device,
a call into an embedded engine that can take a moment -- neither of them a
`.dil` element, since nothing here is UI:

`crates/rdil-ui/`'s **`rdil_core::worker::SerialWorker`** is one thread, a queue of
posted tasks, and an optional recurring tick, all on that one thread:

```rust
use rdil_core::worker::SerialWorker;

let mut io = SerialWorker::new();
io.tick(50, move || ctrl.flush_writes());   // every 50 ms, on io's thread
io.post(move || link.send(&frame));         // queued, runs in order
```

The thread starts lazily, on the first `post()` or `tick()`, and stops in the
destructor (or `stop()`), dropping anything still queued rather than running
it out. A task and a tick firing both run on the worker's own thread, in the
order they became due, with a queued task always going first; call
`poster.post()` (above) from inside one to hand a result to the frame thread.
Checked first against `a poster's post()` (frame thread only, no thread of its own)
and the JNI thread bridge (one fixed thread already running Java) -- neither
is a general-purpose worker thread.

`crates/rdil-ui/`'s **`rdil_core::worker::Coalescer<Key, Value>`** is
last-value-per-key batching on a fixed window, with an immediate lane
alongside it for values that must not wait or be replaced:

```rust
use rdil_core::worker::Coalescer;

let writes: Coalescer<i32, f32> = Coalescer::new();
writes.on_flush(move |id, v| link.write_param(*id, *v));
writes.put(param_id, value);       // batched: only the last per id survives
writes.put_now(param_id, value);   // immediate: goes out on the next pump()
writes.pump();                     // once per window, e.g. from a tick() above
```

A knob dragged calls `put()` many times a second; only the value still
pending when `pump()` next runs is ever sent. A press/release pair calls
`put_now()` instead, so it is never dropped by a later `put()` for the same
key and never waits behind the batch; `put_now()` also drops whatever `put()`
had pending for that key, since an immediate value flushes ahead of the batch
and a stale batched one would otherwise land after it and overwrite it --
what SynthController's ~20 Hz coalesced parameter writes and its
`setParamNow` would do. `pump()` calls
`on_flush()` once per immediate value, in order, then once per key still
batched; nothing is left pending afterwards. `cancel(key)` drops a pending
batched value without sending it, for a caller that sends that key's frame
itself, outside `pump()`, and only needs the stale batch entry gone; `clear()`
drops everything pending, immediate and batched, without flushing any of it --
for tearing down the link this was batching writes for, where the queued
values are for a connection that is gone. Header-only (no thread, no
timer of its own): `put()`/`put_now()` may be called from any thread,
`pump()` from one at a time -- typically a `SerialWorker`'s tick.

### Slow work and its answer: background::run and Alive

`rdil_core::background` (DIL's `dil::async` and `dil::Alive`) is the thread,
the post back, and the question of whether what the answer is for still
exists, in one call:

```rust
use rdil_core::background::{self, Alive};

// work: a background thread.  done: the frame thread, with what work returned.
background::run(cx, move || count_words(&path), |cx, words| Stats::set_words(cx, words));

// With an owner -- an Alive, a field of what the answer is for: no answer once it is dropped.
background::run_owned(cx, &self.alive, move || load_profile(id), |cx, p| show(cx, p));

// In order, on a worker of the app's own (one database connection, one device).
background::run_on(cx, &mut db_worker, move || read_row(id), |cx, row| { /* ... */ });
```

`work` may take as long as it needs and returns anything `Send`. `done` runs
at the top of a frame with the context, and never leaves the frame thread: it
may hold `Rc`s and anything else that is not `Send` -- only the result
travels. Call these from the frame thread. With an owner, `done` is dropped
unrun when the owner has gone by the time the answer arrives; the work itself
is not interrupted (work that should stop early reads a flag of the app's
own).

Without a worker the work runs on a small pool every call shares: threads
started as work arrives (one per core, eight at most), each ending when there
is no more, so an idle app holds none. It starts in the order given and ends
in any order.

For work that reports as it goes, the same check is a post through the
`Alive`: `let report = self.alive.poster(&poster);` before the work starts, and
`report.post(|cx| ...)` from the worker is dropped once the owner is.
`alive.mark()` is the `Weak` it checks, for a callback the app carries further
itself.

(DIL's `dil::fmt` has no counterpart here: Rust's `format!` is it.)

### Everyday text: rdil_text::everyday

```rust
use rdil_text::everyday::*;

trimmed("\u{A0} a b \t")               // "a b": the no-break space is whitespace here
simplified("  a \n b ")                // "a b"
split("a,,b", ',', true)               // ["a", "b"]; with false, ["a", "", "b"]
lower("ÉCOLE")  upper(s)  equals_ci(a, b)  starts_with_ci(line, "etag:")
to_int_strict("42")                    // Some(42); "42x", "" and " 42" are None
to_int(" 42 ")  to_long(s)  to_uint(s)  to_ulong(s)  to_double("1.5")
number(0.1 + 0.2)  fixed(1.23456, 2)   // "0.3" (C's %.6g), "1.23";  format_g(v, n), shortest(v)
to_hex(bytes)  from_hex("0a1f")  html_escaped(s)
wide(path)  wide_z(path)  utf8(&units) // UTF-8 <-> UTF-16, for a Win32 call
```

DIL's `dil::text`, less what `str` already is: `starts_with`, `ends_with`,
`contains`, `replace`, `lines` and `join` are Rust's own and are not repeated.
What is here is what differs from them. "Whitespace" is what `is_space` says
(ASCII's, the no-break space and Unicode's other spaces; `str::trim` follows
Unicode's White_Space, `trim_ascii` only ASCII's). Case goes through DIL's
own table (Latin, Greek, Cyrillic), so an app compares names as its DIL build
does. Numbers are read and written as C's `strtol`, `%.6g` and `%.Nf` do --
what data a C++ program wrote holds. Each function stands alone, and an app
links the ones it calls.

### The file calls std::fs lacks: rdil_core::fs

```rust
use rdil_core::fs;

fs::replace_file(&path, text)?;     // whole, or not at all
fs::remove(&path)?;                 // Ok also when nothing was there
fs::remove_all(&folder)?;           // a folder with what it holds, or a file
```

DIL's `dil::fs`, less what `std::fs` and `std::path` already are: reading,
writing, listing, making folders, copying, renaming and a path's parts are
the standard library's. `replace_file` writes beside the file and then puts
it in place, so that after a crash or a full disk the file is the old one or
the new one, never half of one -- the one for settings and documents, where
`std::fs::write` truncates first. `remove` is Ok when nothing is there
afterwards, deletes a read-only file as any other, and removes a link rather
than following it; `remove_all` takes a folder with what it holds.

(DIL's `dil::Guarded<T>`, a value reached only through its lock, has no
counterpart here: `std::sync::Mutex<T>` is it.)

### A struct to JSON and back: rdil_ui::json_struct

```rust
use rdil_ui::json_struct;

let text = json_struct::write(&contact).dump();     // {"name":"Ada","tags":["a"],"kind":"Friend"}

let mut back = Contact::default();
if let Ok(j) = rdil_json::parse(&text) {
    let all_fit = json_struct::read(&j, &mut back);
}
```

By the fields' names, with nothing written per struct: rdilc writes the
`JsonValue` of every struct and enum a `.dil` declares whose fields all have a
place in JSON. A number, a bool and a string are JSON's; an enum is its
value's name; a colour is `"#aarrggbb"`; a `list<T>` is an array, a
`map<string, T>` and a struct an object. Reading leaves a field whose member
is missing or `null` as it was (read into a `default()` for the defaults, or
over a loaded value), replaces a list, ignores members the struct has no
field for, and answers `false` when a member was of the wrong kind -- having
read all that did fit. A struct of the app's own Rust joins by naming its
fields:

```rust
#[derive(Default)]
struct Server { host: String, port: i32 }
rdil_ui::json_fields!(Server { host, port as "tcpPort" });
```

### An app project

An app is a directory with its own `Cargo.toml`, its own `build.rs`, its own
`AndroidManifest.xml`, its `.dil` files and that `main.rs`. It does not have to
live in rdil's repository: `templates/app` is the one to copy.

```toml
# Cargo.toml (templates/app)
[package]
name = "blank"
version = "1.0.0"
edition = "2024"
publish = false

# its own workspace: rdil's crates are reached through rdil-install's patches
[workspace]

[[bin]]
name = "blank"
path = "main.rs"

# the same app on Android: libmain.so (build.ps1 builds it)
[[example]]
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

[package.metadata.rdil]
version_name = "1.0"
version_code = 1
```

```rust
// build.rs
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["blank.dil"], &rdilc::build::Options::default());
    rdilc::build::windows_app();
    rdilc::build::android_app();
    rdilc::build::linux_app();
    rdilc::build::macos_app();
}
```

`rdilc::build::app()` compiles the `.dil` files (and every control they reach) into
`OUT_DIR`, with what the app names besides them; `android_app()`, `windows_app()`,
`linux_app()` and `macos_app()` each do their platform's part when the build is for it,
and nothing otherwise (the APK's manifest, the Windows version resource and link
arguments, a Linux or Mac app's identity). `main.rs` includes `dil_app.rs` and
`dil_host_app.rs` from `OUT_DIR`: the generated modules and the host's entry point.
On Android, `build.ps1` builds the `main` example as `libmain.so`, the shared library
`NativeActivity` loads (which is what the manifest's `android.app.lib_name` says).

`rdilc::build::Options` (DIL's `dil_app()` arguments):

| | |
| --- | --- |
| the file list | the `.dil` files; the first is the screen, and the one the preview opens first |
| `style` | `material` (empty), `simple`, `material2`, `fluent`, `cupertino` or `materialyou` |
| `modules` | opt-in element sets (`nav`, `audio`, `taskbar`, ...), with their Cargo features |
| `requests`, `queries`, `routes` | the `.req`, `.qry` and `.nav` files |
| `accessibility` | `Accessible.*` kept (with the `accessibility` feature) |
| `dyn_components` | the components a data layout may name (DIL's `DYNAMIC X Y`) |
| `links`, `share_in` | the links and shared types that open the app (with `links`, `share_in`) |
| `max_layout_passes` | passed to rdilc |
| `translations`, `locales` | also readable from `[package.metadata.rdil]` |
| `argb_colors` | DIL's `COLORS argb` |

What the build packs comes from `[package.metadata.rdil]` in `Cargo.toml`: `assets`
(folders packed whole), `icons` (`.svg` folders rdilc compiles to paths, for icons a
run-time name picks; see [Vector icons](#vector-icons-svg)), `fonts`, `version_name`,
`version_code`, `target_sdk`, `translations`, `locales`, `variants`. What the app links
is its features: one per DIL keyword (`sql`, `pdfium`, `regex`, `bluetooth`, `audio`,
`notifications`, ...), each turning on the module's crate in the `rdil` facade. An
app's own native code, an engine built from source, is a dependency like any other
crate's (or a `cc` build in its own `build.rs`).

The manifest is the app's own business; `rdilc::build` reads only the package id and
label from it. `build.ps1` takes the package, the label and the permissions from it.

A project with more than one variant — two Android packages built from the same
sources, picking a package id, a label and a permission set — names each variant's
manifest `AndroidManifest.<variant>.xml` (and, optionally, its own launcher icon at
`res.<variant>/`), lists the variants in `[package.metadata.rdil] variants`, and reads
`RDIL_APP_VARIANT` (`env!` in its Rust, `std::env::var` in its `build.rs`) to branch on.
`build.ps1 -Variant <name>` builds one (`out\<app>-<variant>.apk`); `-Variant all` each.

### Building for Windows

The same app directory builds a Windows program. Nothing in `main.rs` or the
`.dil` files changes: `dil_start()` is the entry point on both (see [The
framework](#the-framework)), and the same `build.rs` serves both.

```
build.ps1 -Platform windows samples\blank             # samples/blank
build.ps1 -Platform windows -Project <app folder>
build.ps1 -Platform windows samples\blank -Run        # build, then start it
```

The result is `out\<app>-win64\<id>.exe` (and `out\<app>-win64.zip` with `-Zip`), built
by cargo with the release profile (`opt-level = "z"`, fat LTO, `panic = "abort"`). It is
one executable with no DLL of its own (a module that needs one ships it beside it:
`pdfium.dll`, FFmpeg's) and the app's assets inside it, in an `RCDATA` resource the
build script writes. `-HybridCrt` takes the C library from Windows' `ucrtbase.dll`.

What an app needs beside its program at run time -- programs it starts, read-only data it
finds where it is installed -- is shipped (DIL's `dil_ship()`). A folder that is always the
same is named in `Cargo.toml`:

```toml
[package.metadata.rdil]
ship = { plugins = "plugins" }       # name beside the program = folder or file of the crate
```

and one the build makes, in `build.rs`:

```rust
rdilc::build::ship("plugins", out_dir.join("plugins"));
```

The contents are copied, recursively, to `plugins\` beside the `.exe` in `out\<app>-win64`
(and the zip), beside the program in the Linux folder (and so in the AppImage), and into the
macOS bundle's `Contents/Resources/plugins`. A name may have folders of its own
(`"plugins/vlc/page.json"`). The path need not exist when `build.rs` runs, only when the app
is packaged. Android and iOS ignore it.

**`Manifest.json`**, beside `Cargo.toml`, is the app's central manifest: what
every platform says the same way (`rdilc/src/build_assets.rs`). Each platform
reads it first and its own manifest over it -- `WindowsManifest.json`,
`LinuxManifest.json`, `MacManifest.json`, `IosManifest.json`, `AndroidManifest.json` -- and a key the
platform file has replaces the central one, whole (a list or an object is not
merged item by item). With a `Manifest.json` a platform file is optional; keep in
it only what that platform says differently (Windows' short `id`, the exe's
name, and `publisher`; Linux's `categories`; Apple's `category`, `copyright`,
`usage`).

**`AndroidManifest.json`** is Android's platform file, optional and beside the
`AndroidManifest.xml` the APK is linked from (which stays required;
`AndroidManifest.<variant>.json` for a variant, else the plain one). It may
override any central key but the framework version and `platforms` -- on Android
that changes `version` / `version_code` and `name` (the label, when the `.xml`
has no `android:label`) -- and adds one key of its own:

```json
{ "abis": ["arm64-v8a", "armeabi-v7a"] }
```

`abis` lists the ABIs the app's APK and bundle carry: one or more of `arm64-v8a`,
`armeabi-v7a` and `x86_64`, each once. The first is the main lane (its build
gives the assets and the dex); every other one is the project compiled again for
that ABI. Without the key a build is arm64-v8a only. `-Abi` (`--abi`) on the
command line replaces the list for that build -- `--abi x86_64` for an emulator
-- and `-Armv7` (`--armv7`) still adds armeabi-v7a to whatever is built.
rdilc's build script refuses an unknown key or a malformed `abis`.

| key | |
| --- | --- |
| `version` | `"major.minor"` or `"major.minor.patch"`: versionName, `CFBundleShortVersionString`, the Windows version resource, the Linux build. The app's Rust has it as `env!("RDIL_APP_VERSION")` (`[package.metadata.rdil] version_name` wins over it) |
| `version_code` | optional whole number: versionCode, `CFBundleVersion`. Left out it is `major*10000 + minor*100 + patch` (`1.0` is `10000`); give it when minor or patch reaches 100, or when a store already has a higher one |
| `platforms` | `["android", "windows", "linux", "macos"]`: what the build-all scripts build the app for. Left out: every platform |
| `name`, `id`, `description`, `icon` | as in the platform tables below; on Android `name` is the label when `AndroidManifest.xml` has no `android:label` |
| `single_instance`, `min_size`, `default_size`, `file_associations` | the desktop keys below; a platform that has no use for one (iOS, Android) leaves it alone |
| `rdil` | the rdil version the app builds against: `"1.0"` (the newest `1.0.x.x`, installed under `RDIL_HOME` from the git tag), or `"local"` for this repository's working tree, which is also what no `rdil` means. Central only. See [Installed versions](#installed-versions) |

A platform file may also hold `version` and `version_code`, to ship another version
there. Unknown keys are an error in either file. The crate's own `version` in
`Cargo.toml` is Cargo's, not the app's: the app's is `Manifest.json`'s (or
`version_name` in the metadata).

The build-all scripts find apps the same way: `build-all-windows.ps1` and
`build-all-android.ps1` take every crate under `samples/` (and under an apps folder given
with `-AppsDir`) whose `Manifest.json` lists the platform, or that has the platform's own
manifest; `tools\rdil-apps.ps1` (`Find-RdilApps`) and
`tools/rdil-apps.py` are those helpers.

**`WindowsManifest.json`** is the counterpart of `AndroidManifest.xml`, beside
it. Only `name` and `id` are needed (from it or from `Manifest.json`); a key that
is not in the table is an error, so a typo is named.

| key | |
| --- | --- |
| `name` | the title bar, the version resource's product name |
| `id` | the exe's name and the data folder `%LOCALAPPDATA%\<id>`; a letter, then letters, digits, `.`, `_`, `-` |
| `publisher`, `description` | the version resource (`CompanyName`, `FileDescription`); Task Manager and the taskbar show `FileDescription` as the app's name, so set `description` to the display name (it defaults to `name`) |
| `icon` | a PNG; rdilc turns it into the `.ico` |
| `single_instance` | `true`: a second launch hands its command line to the first window and exits |
| `elevated` | `true`: the exe asks for administrator as it starts (UAC; `requireAdministrator` in its manifest instead of `asInvoker`) -- for a tool such as an installer, not an app |
| `min_size`, `default_size` | `[width, height]` in dp; the window remembers the size and place it was left at |
| `file_associations` | `[{"extension": ".epub", "name": "EPUB book", "mime": "application/epub+zip"}]`, registered under HKCU on first run (`--unregister` removes them) |

A root element (`app.run::<main::Main>()`'s) that writes a size of its own -- `width: 600`,
`height: content.height + 40`, bound or not, as `ApplicationWindow { width: 640;
height: 480 }` -- has the window's client area sized to it, at start and whenever the
written value changes (a binding moving, the same dp at another DPI); a side it does
not write stays as it was. `fill`, a percentage and a size taken from the content are
not written ones: those windows keep the manifest's and the remembered size. A written
size wins over the remembered one at start (the place is still remembered); the user
may drag the window afterwards, and the next change of the value sizes it again. The
manifest's `min_size` and ApplicationWindow's `minimumWidth` and kin still bound it,
and it is kept on its monitor's work area. Not while maximised or full screen.

A project with variants reads `WindowsManifest.<variant>.json`, as Android reads
`AndroidManifest.<variant>.xml`.

**What the host does.** `crates/rdil-host-android/src/app.rs` is a resizable, per-monitor
DPI-aware window drawn with Direct3D 11 (a flip-model swap chain; WARP when there
is no GPU, and the device is made again if the driver resets it), on the same
render-on-demand loop Android has: an idle app blocks in
`MsgWaitForMultipleObjectsEx` and draws nothing. The renderer is `rdil_render::gpu`, which
has the OpenGL backend the preview uses and the Direct3D 11 one behind one
interface; the shaders are compiled by `fxc` at build time. Mouse, touch and pen
come through `WM_POINTER`; the IME through IMM32 (composition, candidate window
placement); dark and light, accent colour and text scaling from the system
(`Screen.*`), following it while the app runs; F11 toggles full screen, Escape does
not close the window and the mouse's Back button is `Key_Back`. `Application`
answers `quit()` by closing the window.

**More than one window.** A `Window` written in a `.dil` is a window of its own
on Windows, owned by the window it belongs to (see "More than one window:
Window and Windows"): it stays above it, has no taskbar button, minimises with
it, and goes when it goes -- closing the app's window closes the app and every
Window with it, without asking their `onClosing`. An `independent` one is owned
by none and has a taskbar button. It has everything the app's window has: keys,
Tab and Shortcuts of its own (a `Shortcut` inside a Window fires only while
that window is active, and the app's own only in the app's window, 
`WindowShortcut`), the input method, every mouse button, hover, the wheel,
touch and pen, its monitor's DPI, and render on demand (a frame whose picture
came out as the one on screen is not presented again). `flags` picks the frame
when it is shown -- `Dil.Window` (the default), `Dil.Dialog` (no minimise or
maximise), `Dil.Tool` (a small caption), `Dil.FramelessWindowHint`,
`Dil.WindowStaysOnTopHint` -- and `modality` disables what it blocks while it is
up (the host's `blocked_by()`), counted, so two modal ones over the same
window may close in either order; one shown while a modal one is up that
blocks it opens disabled. `x`, `y`, `width`, `height` and `visibility` go both ways: written
(through a `property Window`, or `width` on the Window itself) they move, size,
maximise, minimise or full-screen it, and what the user does to it is read back.
A Window whose x and y were never written opens centred over the window it belongs to,
and a Window shown again opens where and how big it was left, as a hidden window keeps its
hidden window's. `showMaximized()`, `showMinimized()`, `showFullScreen()`,
`hide()`, `raise()`, `lower()` and `requestActivate()` are as usual. Nothing is
remembered from one run to the next; an app that wants that persists the values
itself.

Popups are windows of their own too: a `Menu`, a `ComboBox`'s list, a
`ToolTip`, a `Dialog` and a `Popup` -- everything but a `Drawer`, which is the
whole window -- open in a borderless window owned by the window they belong to,
so a list near the bottom of a small window hangs below it and a menu at its
right edge reaches past it, as native ones do. They never take activation: their
keys arrive in the window they were opened from, so typing in a dialog's field
and Escape work as they do inside one, and a ToolTip lets the pointer through to
what it describes. They are placed inside the work area of that window's
monitor, and close -- as a press outside does -- when the app loses the
foreground, when its window is moved, or on a press on a window's frame. Which
window a popup belongs to is the one its control is in, found from what it is
anchored to or where it was written (`rdil_ui::popup::Popup::origin`), not from which frame
happened to open it. The preview keeps popups over the device, which is a
phone's screen; its Window elements are windows of their own as the app's are.
`samples/multiwin` shows all of it; DIL's `tools/multiwindow/drive-posted.ps1` drives
it from outside with posted messages (the session may be locked) and
`drive.ps1` with real input.

**Command line** (all optional, for testing and support):
`--renderer gl|d3d11`, `--warp`, `--log` (a log file under the data folder's
`logs\`), `--console`, `--shot <bmp> [--shot-frames <n>]` (draw n frames, write
one screenshot and exit), `--click x,y`, `--log-input`, `--lose-device <frame>`,
`--ime-sim <text>`, `--test-capture <file>`, `--test-share <file>`,
`--unregister`. A bare argument is a file to open. A crash writes the faulting
address and the module + offset of each frame to the log.

**Opt-in parts**. Parts of the Windows host are in an exe only when the app's
features name them:

```toml
# Cargo.toml: the Windows host's extras, each a feature of the rdil facade
[features]
default = ["opengl", "camera", "share", "hybrid_crt"]
opengl = ["rdil/opengl_fallback"]   # the OpenGL renderer beside Direct3D 11
camera = ["rdil/camera"]            # rdil_ui::pick::capture_photo()
share = ["rdil/share"]              # rdil_ui::screen::platform share_file() / share_files() / share_text()
hybrid_crt = ["rdil/hybrid_crt"]    # the C library from Windows' ucrtbase.dll, not copied into the exe
```

`hybrid_crt` links the Universal C Runtime (printf, strtod, the math functions,
locales) from Windows' own `ucrtbase.dll` instead of copying it into the exe:
about 180 KB less for an app. The compiler's runtime (vcruntime: exception
tables, `memcpy`, startup) stays static, so there is still nothing to install
beside the exe. The UCRT is part of Windows 10 and later; Windows 7 and 8.1 have
it only with update KB2999226. Only the link changes (`-HybridCrt` in `build.ps1`).

DIL's `GLYPH_SMOOTHING UNHINTED|GASP` is the feature `glyph_smoothing_unhinted` or
`glyph_smoothing_gasp` (GASP wins when both are on): the Windows host sets the mode at
start, before any glyph is drawn (*Glyph smoothing* above). DIL's `KEY_DEBOUNCE [ms]` is
the feature `key_debounce` with its interval in `[package.metadata.rdil] key_debounce_ms
= 25` (1 to 500; 40 when not given): a press of a key that starts within that long of
the key's release is a worn switch bouncing, and is dropped with its release and what it
would have typed.

Without `opengl_fallback` Direct3D 11 is the only renderer (its WARP software
device where there is no GPU): `--renderer gl` logs a warning and is not heard,
and a machine where Direct3D 11 cannot start gets no window. Without `camera`
`can_capture_photo()` is false; without `share` a share returns false, as on a
host that has neither. The features change nothing on the other platforms.
`build.ps1 -Platform windows -Gl` links the OpenGL renderer into whatever it builds,
for comparing GL against Direct3D 11.

**`rdil_ui::screen::platform`** (`crates/rdil-ui/`) is what an app's Rust says
instead of reaching for `rdil_host_android::`, which is JNI and does not compile
anywhere else:

| | Android | Windows |
| --- | --- | --- |
| `files_dir()`, `cache_dir()`, `external_dir()` | the activity's internal data, cache and external files | `%LOCALAPPDATA%\<id>\files`, `\cache`; external is `files_dir()` |
| `app_id()` | the package | the manifest's `id` |
| `system_locale()`, `set_locale_hook()` | the configuration | the user locale; the hook fires on a change while running |
| `share_file(path, mime, title)` | the chooser through a `FileProvider` | the share UI (`DataTransferManager`), or the file selected in Explorer where there is none |
| `request_permissions(names, done)` | the runtime permission dialog | grants everything, `done` runs at once |
| `set_open_file_hook(hook)` | an `ACTION_VIEW` intent | a double-click, "Open with" or a second launch; a file that arrives before the hook is set is kept |
| `arguments()` | empty: an app is not started with arguments | the command line after the program's name, UTF-8 (`CommandLineToArgvW`; `/proc/self/cmdline` on Linux, `_NSGetArgv` on macOS): what a start-at-login entry passed, asked from anywhere, not only `main()` |

The `Screen.*`, `Platform.*`, `FileDialog` and `Clipboard` of a `.dil`, and the
Rust `capture_photo()` (`crates/rdil-ui/src/pick.rs`; there is no `Camera` element),
work on both. On Windows a `FileDialog` is the common dialog, the camera is a
one-shot Media Foundation capture (`CameraCaptureUI` needs a packaged app), the
clipboard is the system's. `rdil_bt` is the
WinRT Bluetooth LE central; Classic (RFCOMM) is not offered. Accessibility is a
UI Automation provider built from the same `rdil_ui::a11y` tree TalkBack reads
(Invoke on anything clickable, Toggle on check boxes and switches,
SelectionItem on radio buttons), so `Accessible.*` written once reaches
Narrator too -- in each Window's own window as well as the app's, every one a
UI Automation root of its own.

**Tests.** `tools\windows\windows-suite.ps1` runs the shipping host: the ShaderEffect
translator's cases, the pictures with Direct3D 11 and WARP against the OpenGL
goldens, every built sample rendered both ways and compared (each channel ±2 on
99.9 % of pixels), a lost device, and window geometry, input, theme, UI Automation
and file-open driven from outside. `build-all-windows.ps1` and
`build-all-android.ps1` build every app; `.\tools\size-report.ps1 -Windows` lists the exes
beside the APKs.

### Building on and for Linux

`build.sh` is the POSIX counterpart of `build.ps1` and builds both Android and Linux from a
Linux machine; `tools/linux/bootstrap.sh [--linux]` says what is missing and the `apt` line that
gets it. Nothing in an app changes: the same `main.rs`, `.dil`, `.req` and `.qry` files, and the
same `Cargo.toml` and `build.rs`.

```
./build.sh samples/demo                                  # Android: out/demo.apk
./build.sh --project samples/notes --abi arm64-v8a --install
./build.sh --platform linux samples/demo                 # out/demo-linux-x86_64/ and out/<Name>-x86_64.AppImage
./build.sh --platform linux --arch aarch64 samples/demo  # cross-built against the Debian 11 sysroot
./build.sh --platform linux --no-appimage samples/notes  # stop at the folder
./deploy.sh samples/demo                                 # build, adb install, start
```

**What it produces.** One executable linked only against `libc`, `libm`, `libdl`, `libpthread` and
`librt`, built with clang and lld against a Debian 11 sysroot (`tools/linux/make-sysroot.py`, no root
needed), so it needs glibc 2.31 and runs on any distribution from 2020 on; `tools/linux/check-glibc.sh`
fails the build on a newer symbol. Wayland, X11, xkbcommon, EGL/GL, fontconfig, libdecor, the D-Bus
services and so on are opened at run time through a typed `dlopen` loader (`crates/rdil-ui/`): a
missing library turns the matching feature off with one log line and never stops the app. The folder
holds the binary, `dil.assets`, the `.desktop` file and hicolor icons; the AppImage wraps it with the
static type-2 runtime (pinned, SHA-256 in `tools/linux/appimage-runtime.sha256`), which needs no
`libfuse2` on the target (`--appimage-extract-and-run` works without FUSE).

**The window.** Wayland when `WAYLAND_DISPLAY` is set, else X11 (`DIL_BACKEND=wayland|x11` overrides). The
Wayland backend is native (xdg-shell, fractional-scale + viewporter, xkbcommon keyboard with compose
and the compositor's repeat, wl_data_device clipboard, text-input-v3, touch, pointer-gestures pinch and
swipe, tablet pen, cursor-shape) and draws through EGL, desktop GL 3.3 core or GLES 3. Frames are paced
by frame callbacks and an idle app uses no CPU. Decorations: the compositor's (xdg-decoration), else
libdecor. `Screen.*` is the window's size in logical pixels and the density the output's scale.
`F11` toggles full screen, `Alt+Left`, mouse button 8 and a three-finger swipe right are Back.

**More than one window** (on GL; with `--renderer vulkan` Window elements and popups are drawn in the main
window). A `Window` is a toplevel of its own: transient for the window it belongs to (X11's
`WM_TRANSIENT_FOR`, Wayland's `xdg_toplevel.set_parent` or libdecor's parent), none for an `independent` one.
X11 places it where `x` and `y` say; Wayland cannot place a window, so there they are only read. `raise()` and
`requestActivate()` are `XRaiseWindow` on X11 and an xdg-activation token on Wayland, which the compositor may
refuse. A modal Window's blocked windows hear no presses and no key presses. Popups -- a `Menu`, a `ComboBox`'s
list, a `ToolTip`, a `Dialog`, a `Popup` -- are windows of their own, as on Windows and the Mac, and may reach
past the window's edge: on Wayland an `xdg_popup` without a grab (keys stay with the window it came from), placed
by a positioner the compositor slides back onto the output, see-through round it for its shadow, a tooltip with
no input region; on X11 an override-redirect window, never focused, opaque and exactly its size (no shadow: an
X11 window that shows through needs an ARGB visual EGL's config does not promise). Menu-like ones close when the
app loses the keyboard and, on X11, when the window manager moves a window of ours. `DIL_INLINE_POPUPS=1` draws
them inside the window they were opened from, as before; `DIL_LOG_WINDOWS=1` logs each popup window made.

**LinuxManifest.json** sits beside `AndroidManifest.xml` and `WindowsManifest.json`
(`LinuxManifest.<variant>.json` for a variant; DIL's `tools/linux/make-manifests.py` derives one):

| key | meaning |
|---|---|
| `name`, `description` | the window title and the `.desktop` `Name` / `Comment` |
| `id` | reverse-DNS (`org.example.App`): the Wayland `app_id`, the `.desktop` file name, the D-Bus name and the data folder |
| `desktop_id` | the `.desktop` file a launcher or dock knows the app by, without `.desktop` (default: `id`); what `rdil_ui::taskbar` names in its LauncherEntry. Set it when the app is installed under another file name; a variant's is suffixed as its `id` is |
| `icon` | a PNG, at least 16 px (the hicolor sizes up to its own are made); else `res/mipmap-xxxhdpi/ic_launcher.png`, else rdil's |
| `categories` | the `.desktop` `Categories` (default `Utility;`) |
| `mime_types`, `file_associations` | what the app opens (`MimeType=`) |
| `single_instance` | a second launch hands its files to the first, over D-Bus, and exits |
| `min_size`, `default_size` | `[w, h]` in dp |

**Services** run over D-Bus (DIL's `dil/support/dil_dbus.*`, our own client): the Settings portal (dark mode, accent
colour, text scale, followed live), the FileChooser and OpenURI portals, Inhibit for keep-awake, the
Secret Service for `rdil_secret`, `org.freedesktop.Application` for single instance. Data goes to
`$XDG_DATA_HOME/<id>`, caches to `$XDG_CACHE_HOME/<id>`, and `--log` writes `$XDG_STATE_HOME/<id>/logs`.

**Screen readers** (an app with the `accessibility` feature). The tree TalkBack reads is put on the desktop's
accessibility bus as AT-SPI2 objects (`rdil_dbus::atspi`, sent by `rdil-host-linux`'s `a11y.rs` over the same
D-Bus client: no libatspi and no ATK are linked or loaded), which is what Orca, Accerciser and dogtail read: the
application, its window as a frame, and an object for each node, with roles, names, descriptions, states, frames
and the node at a point; `click` for what takes a press, `increment` and `decrement` for a slider; and events for
focus, checks, names, children that come and go, the window activated, and announcements. Nothing is walked until
something reads -- the desktop says a screen reader runs, or a client has asked past the application object --
and with no accessibility bus there is one log line and no bridge. The main window only; an editor's text and a
slider's number are not in the tree, as on the other systems. The objects are unit-tested on every system; on
Linux itself this has only been type-checked so far.

**Tests.** `tests/rdil-test.sh` is the Linux counterpart of `rdil-test.ps1`; `--arch aarch64` runs under
`qemu-aarch64-static` against the aarch64 sysroot (what that shows and does not: real GPU drivers and
speed are not checked).

### Building on and for macOS

`build.sh --platform macos` builds a rdil app as a native Mac application on a Mac, from the same
project: the same `main.rs`, `.dil`, `.req` and `.qry` files and the same `Cargo.toml` and `build.rs`. A Mac is also a
development host for Android (`./build.sh samples/demo` builds the APK there, given the SDK, NDK and a JDK 17).
`tools/macos/bootstrap.sh` says what is missing; the Mac target needs only Xcode's command-line tools and
rustup's Mac targets.

```
./build.sh --platform macos samples/demo                      # out/demo-macos/DILMin.app and out/demo-macos.zip
./build.sh --platform macos --mac-arch x86_64 samples/notes   # one slice, faster while developing
./build.sh --platform macos --no-zip --run samples/fetch      # stop at the .app, and start it
./build.sh --platform macos --sign "Developer ID Application: You (TEAMID)" --notarize myprofile ../myapp
./build.sh --platform macos --sign "Developer ID Application: You (TEAMID)" --notarize myprofile --dmg ../myapp
./build.sh --platform macos --store --sign "Apple Distribution: You (TEAMID)" \
           --installer-sign "3rd Party Mac Developer Installer: You (TEAMID)" --profile MyApp.provisionprofile ../myapp
tools/macos/build-all-macos.sh                        # every app with a MacManifest.json
```

**What it produces.** `<App>.app`: one universal executable (arm64 and x86_64, macOS 12 Monterey or later) built
with Xcode's clang at `-Oz` with full LTO and `-dead_strip`, `Contents/Resources/dil.assets` (memory-mapped whole, as
on Linux), the icon (`AppIcon.icns`, made by `rdilc --png-to-icns`), and for an app that says `pdfium`,
`Contents/Frameworks/libpdfium.dylib`. It is signed ad hoc by default -- an arm64 binary must carry a signature to
run -- and zipped with `ditto`, so the signature survives. `--sign` signs with a Developer ID identity, the hardened
runtime on and only the entitlements the manifest's usages need; `--notarize <profile>` submits the zip with
`notarytool` (a keychain profile made with `xcrun notarytool store-credentials`) and staples the ticket. An app
downloaded unsigned is quarantined by Gatekeeper: right-click > Open the first time, or `xattr -d
com.apple.quarantine`. `--dmg` also makes `out/<app>-macos.dmg`, the app beside a link to `/Applications`, signed
and notarized as the app is (`tools/macos/make-dmg.sh`). `--store` makes the Mac App Store's package instead,
`out/<app>-macos-store.pkg`: the bundle signed with a distribution identity inside the App Sandbox, with the
store profile's identifiers, in a signed installer (`tools/macos/store-macos.sh`; `docs/RELEASE.md`, "The Mac App
Store", says what the sandbox changes for an app). `--notarize`, `--dmg` and `--store` were written without a Mac
and have not been run.

**The window.** A real Mac window: resizable, Retina-sharp (`Screen.*` is the content in points, 1 dp is 1 point,
and the backing scale is the density), and remembered (position, size, zoomed) in the app's data folder, put back
only if it is still on a screen. It draws through Metal, or through OpenGL 4.1 core where Metal cannot start (a
virtual machine with no Metal device) or with `--renderer gl`; GL is deprecated on the Mac and kept as the
fallback. Frames are drawn only when something changed, paced by a display link while an animation runs: an idle app
uses no CPU. `Window` elements are windows of their own, and menus, combo lists, tool tips and dialogs are borderless
child windows that can reach past the window's edge, as on Windows. A `Window` opens centred over the window it
belongs to and is kept above it (and its own above it) whenever that one comes to the front, as an owned window is
on Windows; an `independent` one opens at the screen's centre and is kept above nothing. `rememberAs` is saved on
every quit, ⌘Q and an AppleScript `quit` included. The red button and ⌘Q quit; ⌘W closes the window in front.

**Keys: Ctrl is ⌘.** The rule: in a rdil shortcut or a key handler's modifiers, `Ctrl` (`ControlModifier`) is the
Command key on the Mac, and the physical Control key reads as `Meta`. An app changes nothing: `Ctrl+S` is ⌘S. Text
fields take the Mac's own editing keys: ⌘←/→ to the line's ends, ⌘↑/↓ to the text's, ⌥←/→ by words, ⌘⌫ and ⌥⌫,
⌃A/⌃E, ⇧⌘Z to redo; Home and End scroll rather than move the caret, as in a Cocoa field. Back is Esc, ⌘[, a
two-finger swipe right and mouse button 4; F11 and ⌃⌘F are full screen. The input method is the system's
(`NSTextInputClient`): Japanese and Chinese with the candidate window at the caret, press-and-hold accents,
dictation and the emoji picker (⌃⌘Space). The trackpad's pinch and rotate reach `PinchHandler`/`PinchArea` as two
touch points; precise scrolling keeps the system's momentum.

**The menu bar.** Every app gets the application menu (About, Hide, Hide Others, Show All, Quit), Edit (Undo, Redo,
Cut, Copy, Paste, Select All, routed to the focused field) and Window (Minimize, Zoom, Enter Full Screen). A
`MenuBar` the app declares is not drawn in the window: its `MenuBarItem`s become menus between Edit and Window,
with their `MenuItem`s (text, enabled, checkable and checked, `MenuSeparator`, submenus), and picking one triggers
it (`crates/rdil-ui/src/menubar.rs`; `tools/macos/menuprobe` is the example).

**MacManifest.json** sits beside the others (`MacManifest.<variant>.json` for a variant; `build.sh --platform
macos` requires it, and `tools/linux/make-manifests.py --mac` writes one from the `LinuxManifest.json` and the
`AndroidManifest.xml`):

| key | meaning |
|---|---|
| `name`, `description` | the bundle's name (the menu bar, the Dock, Finder) and its Get Info string |
| `id`, `bundle_id` | reverse-DNS; `bundle_id` (default: `id`) is `CFBundleIdentifier`, the data folder, the Keychain service and the unified log's subsystem |
| `icon` | a PNG (1024 px is best); else `res/mipmap-xxxhdpi/ic_launcher.png`, else rdil's |
| `category` | `LSApplicationCategoryType`, e.g. `public.app-category.productivity` |
| `copyright` | `NSHumanReadableCopyright` |
| `min_size`, `default_size` | `[w, h]` in points (default size clamped to 80 % of the screen) |
| `file_associations` | `[{ "extension": ".epub", "name": "EPUB book", "mime": "...", "uti": "org.idpf.epub-container", "role": "Viewer" }]`: `CFBundleDocumentTypes` and the imported type; a file double-clicked in Finder reaches the running app's open-file hook |
| `usage` | `{ "camera": "...", "microphone": "...", "bluetooth": "..." }`: the sentences macOS's permission prompts show. Without one, using the device is refused with a log line (macOS would otherwise end the app) |
| `titlebar` | `"standard"` (default) or `"transparent"`: the content under a see-through title bar |
| `allow_http` | plain `http://` is allowed (App Transport Security's `NSAllowsArbitraryLoads`) |

The version comes from `VERSION_NAME`/`VERSION_CODE`, as for the APK.

**rdil_ui::screen::platform on the Mac** (`crates/rdil-ui/`, DIL's `dil/support/macos/`):

| | |
|---|---|
| data, cache, logs | `~/Library/Application Support/<bundle id>`, `~/Library/Caches/<bundle id>`; the log goes to the unified log (Console.app, subsystem = the bundle id) and, with `--log` or in a debug build, to `~/Library/Logs/<bundle id>` |
| dark mode, accent | `NSApp.effectiveAppearance`, `controlAccentColor`, followed live; the title bar follows the app's own light or dark |
| locale, 24-hour clock | the system's, followed live |
| fonts | the system UI font (SF) where a style asks for the system font; CoreText finds a font for any character no packed font has (CJK, symbols). Colour emoji (`sbix`) and faces with `hvgl` outlines (macOS 26's PingFang) are not drawable by rdil's rasteriser and are passed over for one that is |
| clipboard, open URL | `NSPasteboard`, `NSWorkspace` |
| file pickers | `NSOpenPanel` / `NSSavePanel`, as sheets |
| share | `NSSharingServicePicker` beside the window |
| camera | an AVFoundation one-shot (needs `usage.camera`) |
| permissions | camera, microphone and Bluetooth prompt through macOS; every other Android permission name is granted |
| keep awake | an `IOPMAssertion` while the app is in front |
| secrets | the Keychain: a generic password under the bundle id; the sealed blob is only its name |
| network | the system's libcurl (in the dyld shared cache) on SecureTransport: the system's roots, a request's own CA as the only trust, pinning in the handshake, HTTP/2; reachability from `NWPathMonitor`. A private CA must be a real CA certificate (`basicConstraints CA:TRUE`): macOS refuses a bare self-signed leaf as an anchor |
| Bluetooth | a CoreBluetooth LE central (`usage.bluetooth`); a device's "address" is the identifier this Mac gave it, not its MAC (CoreBluetooth has none); Classic is not supported |
| accessibility | VoiceOver through NSAccessibility over the same tree TalkBack reads: roles, labels, frames, focus, check state, press |

**Tests.** `tests/rdil-test.sh` runs on the Mac too: the suites build for the Mac and run headless there.
The Mac host is written and type-checked (`cargo check --target aarch64-apple-darwin`); its runs on a Mac are
owed.

### Building for iOS and iPadOS

Not in rdil yet. DIL builds a native iPhone and iPad app from the same project
(`build.sh --platform ios`); rdil has no iOS host crate, so its `build.sh`
takes `linux`, `macos` and `android` only. Porting DIL's iOS host is owed.

## Using a component

A host that is not a host crate's `Application` — the preview, a test harness, an app
embedding rdil in a window of its own — drives a component itself:

```rust
// A host of your own drives a component itself: what the rdil-host-* crates do each frame
// (and rdil-test's Screen, the plainest of them).
use rdil_ui::generated::Component;
use rdil_ui::{Ctx, Cx};

let mut cx = Cx::new();
let mut screen = main_screen::MainScreen::new_root(&mut cx);
let mut dl = rdil_render::draw::DrawList::default();

fn frame(cx: &mut Cx, screen: &mut main_screen::MainScreen, dl: &mut rdil_render::draw::DrawList, c: Ctx, now: f64) {
    cx.set_now(now * 1000.0);
    cx.begin_drawn_frame(c.scale, c.bounds, dl);
    screen.build(cx, &c, dl);      // input routed, what went dirty recomputed, laid out, painted
    cx.end_drawn_frame(now, dl);
    cx.take_tree_wants(now);       // what the items asked for, into the context's note
}
```

`build()` routes the frame's input, syncs, recomputes, lays out if needed, and
paints into the draw list; the host renders the list (`rdil_render::gpu`). The host
feeds it the input; see [Pointer input](#pointer-input). `c.bounds` is the region it
lays out in, so a screen can paint inside part of a window you already opened.

### When to draw the next frame

A screen that is not changing does not need drawing. After the frame, ask:

```rust
match cx.frame_wanted_in() {
    Some(ms) if ms <= 0.0 => { /* draw the next frame as soon as the display can */ }
    Some(ms) => { /* nothing to do for `ms`, unless input comes (a timer or an animation's next step) */ }
    None => { /* nothing to do until input comes: idle is free */ }
}
```

What changes by itself says so while the frame is drawn: an animation running, a
follower on its way, a positioner's items sliding, a flick coasting, a scroll bar
fading, a timer's next trigger, a GIF's next frame, a picture decoding, a caret's
next blink, a finger held down, and a component written to after its recompute.
Input is the host's to wake on. The times are the clock `cx.set_now()` is given,
and a frame drawn after a pause is simply given the long `dt`: timers, animations and a
fading scroll bar all catch up. Code of your own that changes what is on screen by
itself calls `cx.tree.want_next_frame()` or `cx.want_frame_in(ms)`.

This is the Android host's loop: its `Application` turns the answer into the
timeout it gives `ALooper_pollOnce()`, so a screen that is not changing costs no
frames and no CPU at all. Work that finishes on another thread has to wake it, which is
what the posts' wake is for:

```rust
// the host's: ALooper_wake() on Android, a posted message on Windows
rdil_core::PostHost::posted(cx).set_wake(move || wake_the_loop());
```

A picture decoded on a worker, text from the input method and TalkBack's
clicks all call it, and the frame that takes them follows. A host that draws
every frame anyway installs no hook, and those places ask for a frame instead.

### The component interface

Every generated component implements `rdil_ui::generated::Component` -- and
`AnyComponent`, the same behind a `Box`, which is what a container's list of created
instances drives each frame -- so a host that does not know the concrete type can still
run it:

```rust
pub trait Component: Sized + 'static {
    fn new_root(cx: &mut Cx) -> Self;      // one with nothing holding it
    fn root(&self) -> ItemId;
    fn build(&mut self, cx: &mut Cx, c: &Ctx, dl: &mut DrawList);
    // ... fast frames, windows of the host's own; and AnyComponent, the same behind a Box
}
```

Calling `build()` on the concrete type, as above, is resolved at compile time; through
`AnyComponent` the vtable is all it costs.

### Creating components by name

`rdilc::build::Options::registry` writes a table of every component a set of files
declares, for a host that cannot name their Rust types, such as the desktop preview:

```rust
// build.rs: Options { registry: vec!["ui/main_screen.dil".into()], .. } writes dil_registry.rs:
// DIL_REGISTRY, every component of those files by name, for a host that picks one at run time
if let Some(e) = rdil_ui::registry::pick(DIL_REGISTRY, "MainScreen") {
    let screen = (e.make)(cx);          // a Box<dyn AnyComponent>
    // ... build it every frame ...
}
```

`rdil_ui::registry::pick()` looks a name (or a file's name) up; the slice is ordered as
the files were given. An `Entry` has the `name`, the `file` it came from, and `make`. The
registry is for hosts and tools, not apps: an app's build does not ask for one, so an
app never links one.

## Networking

`rdil_net` is an HTTP client for a rdil app: `crates/rdil-net/` is the whole
API, and it is reached from Rust -- a `native { }` block, a `bind`, or an app's
own code -- rather than from an element. On the phone it is `java.net.URL` and
`HttpURLConnection` over plain JNI, so there is no `.java`, no `classes.dex` and
no JDK involved in making a request, and the manifest's `android:hasCode="false"`
stays true. In the desktop preview it is WinHTTP, honouring the same API down to
pinning and a private CA, so a screen that fetches previews with real data.

All an app adds to its manifest is what it needs:

```xml
<uses-permission android:name="android.permission.INTERNET" />
<uses-permission android:name="android.permission.ACCESS_NETWORK_STATE" />
```

-- the second only if it asks what the network *is*; without it the answer is
"unknown" and requests still work.

Four things hold everywhere in this module, and the rest of the section is
detail on top of them:

- **Async by default.** Every call returns at once, having put the request on a
  small worker pool.
- **One thread rule.** Every callback `rdil_net` makes -- the handler, progress,
  a chunk of a streamed body, a change of network -- runs on the **frame
  thread**, in order, at the top of the next frame drawn. Writing a screen's
  property from one is as ordinary as writing it from an `onClicked`. The single
  exception is a `BodySource`, which is a pull and runs where the bytes go out.
- **Nothing throws.** The device runtime is built `-fno-exceptions`, so a
  failure is a value: `Response::error`, an enum, with `Response::message`
  saying what the platform said.
- **Pay for what you use.** The module is split across translation units, and an
  app that never names `rdil_net` links none of it -- no HTTP, no worker pool,
  no JNI networking glue. One that names `get()` and nothing else links no
  cookie jar, no multipart and no `Client`.

`samples/fetch` is the worked example: five pages over the whole of this
section, running the same code on the phone and in the preview.

Requests can also be declared rather than written: a `.req` file is compiled
into a class per request over this API, and a `.dil` sends one with a
`Request` element -- see [Declared requests](#declared-requests-req).

### A request

```rust
rdil_net::get(cx, "https://example.com/status", |_cx, r| {
    if r.ok() {
        println!("{}, {} bytes", r.status, r.size());
    } else {
        println!("{}", r.summary());
    }
});
```

The free functions cover what most code does:

| | |
| --- | --- |
| `get(url, done)`, `get(url, headers, done)` | a GET, with headers if it needs them |
| `head(url, done)`, `del(url, done)` | a HEAD and a DELETE |
| `post(url, body, content_type, done)` | and `put`, `patch`, the same shape |
| `download(url, path, done, progress)` | straight to a file, with a bar |
| `upload(url, path, content_type, done, progress)` | a file as the body |
| `send(request, done)` | anything the others do not say |
| `send(request)` | **synchronous**, on the calling thread |

Start them from the frame thread -- which is where a screen starts one. The
synchronous `send()` is the escape hatch for code that is already on a thread of
its own; called on the frame thread it stops the app, frames and input included,
for as long as the server takes.

Anything the free functions do not say is said by writing the request out.
`Request` is a plain struct with chainable setters, so it reads as one
expression:

```rust
let note = r#"{"text":"from rdil"}"#;

let r = rdil_net::Request::new(rdil_net::Method::Post, "https://example.com/notes")
    .header("Accept", "application/json")
    .content(note, "application/json")
    .param("draft", "1")
    .timeout(5000, 20000)
    .retries(2);

rdil_net::send(cx, r, |_cx, done| println!("{}", done.summary()));
```

| field | |
| --- | --- |
| `method`, `url`, `headers`, `body` | what goes out; `body` is a `String` holding bytes, zeroes included |
| `connect_timeout_ms`, `read_timeout_ms` | 15 s and 30 s. The read timeout is the longest gap between two pieces of the answer, not a deadline for the transfer |
| `follow_redirects`, `max_redirects` | rdil's own, not the platform's -- see below |
| `proxy` | `"host:port"`; empty means whatever the system says |
| `use_cookies` | does nothing until `cookies::enable()` |
| `retry`, `tls` | their own structs, below |
| `on_chunk`, `download_to`, `upload_from`, `body_source`, `body_length` | streaming, below |
| `on_progress` | how far along, below |

and the setters `header()`, `content()`, `param()`, `form()`, `basic()`,
`bearer()`, `timeout()`, `retries()` and `pin()`.

**Redirects are followed here rather than by the platform.** A backend performs
one hop and returns the 3xx as it stands; `crates/rdil-net/src/core.rs` reads the `Location`,
resolves it against the URL it asked for and goes again. So `http` to `https` is
followed, a POST answered with 301, 302 or 303 continues as a GET with no body
-- what every browser does -- `max_redirects` means the same thing on every
platform, and `Response::url` is where the answer really came from.

**URLs** are parsed for rdil's own questions, and are also usable on their own:

```rust
if let Some(mut u) = rdil_net::Url::parse("https://example.com/v1") {
    u.add_param("q", "a b&c");          // escaped: q=a%20b%26c
    println!("{} {}", u.origin(), u.str());
    let next = rdil_net::Url::resolve(&u, "../v2/items");   // RFC 3986
}
```

`percent_encode()`, `percent_decode()`, `query_string()`, `base64_encode()` and
`base64_decode()` are beside them.

### What comes back

```rust
fn arrived(s: &mut Screen, r: &rdil_net::Response) {
    if r.failed() {                        // no answer at all
        s.set_outcome(format!("{}: {}", rdil_net::error_name(r.error), r.message));
    } else {
        s.set_outcome(r.summary());        // "200 OK"
    }
    s.set_bytes(r.size() as i32);
    s.set_payload(r.text());
}
```

| | |
| --- | --- |
| `status`, `status_text` | the status line; 0 when there was no answer |
| `headers` | ordered, looked up without case, `all()` for a name that repeats |
| `body`, `text()`, `data()`, `size()` | the bytes, whole -- empty when the body was streamed |
| `error`, `message` | why there was no answer; `Error::None` otherwise |
| `url`, `elapsed_ms` | where it came from after redirects, and how long it took |
| `downloaded`, `uploaded`, `attempts` | what moved, and how many tries it took |
| `saved_to` | the file, when `download_to` was set and the write worked |
| `peer_pin` | the server's own pin, when `Tls::report_peer_pin` asked |
| `ok()`, `failed()`, `summary()`, `json()` | |

**A 404 is not an error.** A server that answered has `error == Error::None` and
a status; `ok()` is false because of the status. `failed()` means there was no
answer at all, and `Error` says which kind: `BadUrl`, `Offline`, `Resolve`,
`Connect`, `Timeout`, `Tls`, `Io`, `TooManyRedirects`, `Cancelled`,
`Unsupported`, `Internal`. `error_name()` spells one in a word for a screen or a
log, and `summary()` is the one line worth showing either way.

### Where a handler runs, and when a frame is drawn

A worker puts the finished response on a queue and wakes the host. The
host wakes, starts a frame, and runs the frame tasks (`rdil_core::frame`) at the top of it
-- before the app's per-frame callback and before the screen is built -- which
is where the handler is called. So:

- a handler runs on the frame thread, and may write the screen's properties, push
  a model, start another request;
- what it writes is in **that** frame, not the one after it;
- an app that is otherwise idle draws **no** frames while the request is in
  flight and exactly **one** when it lands.

That last one is worth watching: `samples/fetch`'s toolbar counts frames, and
its "Slow GET" takes three seconds, during which the count stands still.

`rdil_net::pump()` is what the frame task calls, and nothing in an app has to call it.
A host of its own -- something other than a host crate's `Application` and the
preview -- calls `rdil_core::frame::run_frame_tasks(cx)` at the top of each frame and
sets the posts' wake; see
[When to draw the next frame](#when-to-draw-the-next-frame).

`rdil_net::in_flight()` is how many requests are queued or running and have not
reached their handler yet, readable at any moment, which is what a spinner binds
to.

### A handle: status, progress and cancelling

Every call gives back a `Handle`: a small, copyable, reference-counted name for
one request. Dropping every copy does not cancel anything -- the call holds a
reference of its own until it is finished -- so code that only wants the handler
may ignore it.

```rust
thread_local! {
    // The one thing a screen cannot hold for itself: the request in flight.
    static TRANSFER: RefCell<Option<rdil_net::Handle>> = const { RefCell::new(None) };
}

fn start(cx: &mut Cx) {
    let h = rdil_net::download(
        cx,
        "https://example.com/big.bin",
        "/data/big.bin",
        |cx, r| {
            Screen::set_busy(cx, false);
            Screen::set_outcome(cx, r.summary());     // "cancelled: ..." if it was
        },
        Some(rdil_net::progress_handler(|cx, p| Screen::set_progress(cx, p.fraction()))), // -1 when there is no total
    );
    TRANSFER.with_borrow_mut(|t| *t = Some(h));
    Screen::set_busy(cx, true);
}

fn cancel() {
    TRANSFER.with_borrow(|t| if let Some(h) = t { h.cancel() });
}
```

| | |
| --- | --- |
| `status()` | `Idle`, `Queued`, `Running`, `Finished` |
| `finished()` | the answer is there -- true from the moment the worker ended, before the frame that runs the handler |
| `response()` | it, once finished; a default `Response` until then |
| `progress()` | how far along, right now |
| `cancel()`, `cancelling()` | |
| `valid()`, `operator bool` | whether it names a request at all |

**Cancelling finishes the request exactly once.** A request still in the queue
never starts; one already on the wire is broken out of its blocking read -- on
Android by closing the connection under the worker, on Windows by the async
WinHTTP call the backend makes for this reason. Either way the handler still
runs, on the frame thread, with `Error::Cancelled`, so a screen that clears
`busy` there needs no second path. It is idempotent, harmless after the answer
landed, and called from the frame thread.

`Progress` carries `sent`, `to_send`, `received`, `to_receive` and `attempt`,
with `fraction()` giving 0..1 for whichever half is moving and **-1** when the
total is not known -- which is when a bar should go indeterminate rather than
lie. A progress handler is coalesced to the latest value per frame drawn, so a
fast connection cannot outrun the screen.

### A client

Everything a group of requests to the same place has in common. It holds no
connections of its own -- the pool is the process's -- so it is cheap to make,
to copy, and to keep in an app's state beside the screen.

```rust
fn api() -> rdil_net::Client {
    rdil_net::Client::new("https://example.com/v1/")
        .agent("MyApp/1.0")
        .header("Accept", "application/json")
        .bearer("a-token")
        .timeout(5000, 15000)
        .retries(2)
}

fn refresh(cx: &mut Cx) {
    api().get(cx, "users/42", |cx, r| {     // resolved against the base URL
        Screen::set_payload(cx, r.text());
    });
}
```

A request made through it keeps whatever it set for itself and takes the rest
from the client; `apply(Request&)` does that filling in for a caller that wants
to see the result or send it another way. A relative `url` is resolved against
`base_url` the way RFC 3986 (section 5.2) says, as a redirect's `Location` is:
`"users/42"` replaces the base path's last segment, `"/users"` the whole path,
`"?page=2"` only the query, and `"#top"` keeps the base's path and query. `base_url`, `headers`, `user_agent`,
`proxy`, the timeouts, `follow_redirects`, `max_redirects`, `use_cookies`,
`retry` and `tls` are all fields, and `get`, `head`, `del`, `post`, `put`,
`patch` and `send` are all there.

### Bodies: forms, multipart and auth

```rust
let fields = vec![("name".to_string(), "Ada".to_string()), ("note".to_string(), "from rdil".to_string())];

let r = rdil_net::Request::new(rdil_net::Method::Post, "https://example.com/sign-up")
    .form(&fields)                  // application/x-www-form-urlencoded
    .basic("ada", "hunter2");       // Authorization: Basic ...

rdil_net::send(cx, r, |_, _| {});
```

`form()` escapes both sides and sets the content type; `basic()` and `bearer()`
set the header, and `basic_auth()` / `bearer_auth()` give the value on its own
for code that puts it somewhere itself.

`multipart/form-data` is what a file-upload form sends:

```rust
let m = rdil_net::Multipart::new()
    .field("note", "from rdil")
    .file("photo", "/data/photo.png", "image/png");

let mut r = rdil_net::Request::new(rdil_net::Method::Post, "https://example.com/upload");
m.apply(&mut r);                    // content type, body source and length

rdil_net::send(cx, r, |_, _| {});
```

A file part is **read as it is sent** rather than loaded first, so the body may
be far larger than memory -- and the length is still exact, so the server gets a
`Content-Length` and a progress bar gets a total. `bytes()` sends data already in
hand as a file part; an empty content type is guessed from the extension.

### Downloads, uploads and streaming

Three ways for a body not to sit in memory, all of them on `Request`:

| | |
| --- | --- |
| `download_to` | the answer is written to that file as it arrives; `Response::body` stays empty and `saved_to` names the file |
| `on_chunk` | the answer in pieces, in order, **on the frame thread** |
| `upload_from`, `body_source`, `body_length` | the request's body pulled from a file or a callback |

```rust
let r = rdil_net::Request::new(rdil_net::Method::Get, "https://example.com/events")
    .on_chunk(|cx, data| Screen::set_payload(cx, String::from_utf8_lossy(data).into_owned())) // frame thread
    .on_progress(|cx, p| Screen::set_progress(cx, p.fraction()));

rdil_net::send(cx, r, |cx, done| {
    Screen::set_outcome(cx, done.summary());   // body is empty; `downloaded` is not
});
```

A chunk handler that cannot keep up makes the **worker** wait rather than the
queue grow: about a megabyte of slack, then the reader slows to the screen's
speed. A partial download is removed rather than left to be mistaken for the
whole thing.

`BodySource` is the one callback that does **not** run on the frame thread: it
is a pull, and a pull that waited for a frame would hold a connection open
across it. Fill up to `cap` bytes, return how many, return 0 to end it, and do
not touch a screen from inside it. `upload_from` and `Multipart::file()` need no
such care -- they are files, and rdil reads them.

### Retrying

Off unless asked for, and then only over the failures worth repeating: a
connect, a timeout, a broken connection, and the statuses a server uses to say
"not now" -- 408, 425, 429, 502, 503 and 504. A 4xx that means what it says is
left alone, and so is any answer to a request that is not idempotent, unless
`idempotent_only` is cleared.

```rust
let mut r = rdil_net::Request::new(rdil_net::Method::Get, "https://example.com/flaky");
r.retry.attempts = 3;              // extra tries after the first
r.retry.initial_backoff_ms = 500;  // then 1 s, then 2 s
r.retry.multiplier = 2.0;
r.retry.max_backoff_ms = 30000;
r.retry.jitter = true;             // so a fleet does not synchronise

rdil_net::send(cx, r, |_, done| println!("took {} tries", done.attempts));
```

A `Retry-After` in seconds wins over the backoff. A body pulled from a
`BodySource` that cannot be rewound is never replayed.

### Cookies

One jar for the process, as a browser has one, and rdil's own rather than the
platform's: the same code stores and sends cookies on the phone and in the
preview, and persisting it is one value in the settings store rather than a walk
through a Java `CookieStore`. Nothing happens until `enable()` -- and an app
that never calls it links none of this.

```rust
fn session(cx: &mut Cx) {
    rdil_net::cookies::enable(cx, true);     // true: kept in the settings store

    println!("{} cookies", rdil_net::cookies::count());
    for c in rdil_net::cookies::all() {
        println!("{}={} for {}{}", c.name, c.value, c.domain, if c.session() { " (session)" } else { "" });
    }
}
```

With `enable(true)` the jar is loaded from the settings store at once and
written back whenever it changes, so a login survives the app being killed;
`rdil_ui::settings::open()` must have happened first, which the host does before it
builds the screen. Domains, paths, `Secure`, `Max-Age` and `Expires` are all
honoured, `clear()` and `clear_session()` empty it, and `header_for(url)` and
`set_from(url, line)` are there for code doing its own thing.

**A jar of the app's own.** `cookies::Jar::make()` is a second jar -- two
accounts signed in side by side, or a call that must not carry the app's
session -- that a `Request` or a `Client` names in `cookie_jar`; a request that
names none uses the process's. A jar made with a key persists under that key,
as `enable(true)` does under `dil.net.cookies`.

```rust
fn two_accounts(cx: &mut Cx) {
    let work = rdil_net::cookies::Jar::make(cx, "app.cookies.work");   // persisted under its own key
    let home = rdil_net::cookies::Jar::make(cx, "");                   // this run only

    let mut r = rdil_net::Request::new(rdil_net::Method::Get, "https://mail.example.com/inbox");
    r.cookie_jar = Some(home);                                         // this one request
    rdil_net::send(cx, r, |_, _| {});

    let mut office = rdil_net::Request::new(rdil_net::Method::Get, "https://intranet.example.com/");
    office.cookie_jar = Some(work.clone());
    rdil_net::send(cx, office, |_, _| {});

    println!("{} at work", work.count());
}
```

**The public suffix list.** A `Domain=` naming a public suffix -- `co.uk`,
`github.io`, anything on Mozilla's list, private section included -- is
refused, so a site cannot set a cookie every other site under that suffix
would be sent; naming the host itself when the host *is* a suffix keeps the
cookie host-only. The list is compiled into its own translation unit
(`crates/rdil-net/src/psl.rs`, about 46 KB deflated, inflated on first use) and
DIL's `tests/net-http/gen-psl.py --fetch` brings it up to date. `cookies::public_suffix()`,
`registrable_domain()` and `is_public_suffix()` answer the same questions for
an app's own use.

### TLS: pinning, a private CA, and cleartext

```rust
let r = rdil_net::Request::new(rdil_net::Method::Get, "https://example.com/")
    .pin("sha256/47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=");
rdil_net::send(cx, r, |_, _| {});

// How an app learns the pin it is going to pin, rather than being told it.
let mut ask = rdil_net::Request::new(rdil_net::Method::Head, "https://example.com/");
ask.tls.report_peer_pin = true;
rdil_net::send(cx, ask, |_, done| println!("{}", done.peer_pin));   // "sha256/..."
```

A pin is `"sha256/<base64>"` of the leaf's public key -- which survives the
certificate being renewed with the same key -- or `"cert-sha256/<base64>"` of
the whole leaf. The connection is kept only if the server's leaf matches one of
them, and a wrong pin is `Error::Tls`.

A server with the wrong key is **sent nothing** -- not the body, and not the
headers either, so an `Authorization` or a `Cookie` never reaches it. On
Android the pins are checked **inside** the handshake, by a trust manager in
rdil's embedded dex (`DilPinning`). On Windows WinHTTP offers no such hook, so
they are checked in its `SENDING_REQUEST` callback: **after** the handshake and
before the first byte of the request is written. DIL's `tests/net-http/pin-leak-test.ps1`
holds that to account with a TLS server that writes down what every connection
sent it: the wrongly pinned one sent 0 bytes.

`Tls::ca_pem` trusts a PEM certificate **instead of** the system store for that
request -- what a private CA or a test server needs -- and it replaces rather
than adds on both platforms. Plain `http://` is refused with
`Error::Unsupported` unless `Tls::allow_cleartext` says otherwise; on Android
the manifest's `usesCleartextTraffic` and the network security config have a say
on top of that, and the stricter of the two decides.

### Digest authentication

`basic()` sends its password with the first request. Digest is answered *when
the server asks*, so it needs a request that gets a 401 first -- which rdil does
for you, once:

```rust
let r = rdil_net::Request::new(rdil_net::Method::Get, "https://nas.local/books")
    .digest("ada", "hunter2");       // or any_auth(): Digest if offered, else Basic
rdil_net::send(cx, r, |_, _done| { /* 200, not 401 */ });
```

`Client::digest()` / `any_auth()` set the credentials for every request the
Client makes. Things worth knowing:

- **The challenge is remembered per origin** (scheme, host, port; at most 32), so
  the next request to that server is authorised at once, with a rising `nc`, and
  costs no extra round trip. A password the server no longer accepts is
  forgotten.
- **One answer.** A second 401 is the result, not a loop -- except `stale=true`,
  a fresh nonce for the same credentials, which is answered once more.
- **The credentials go only to the origin they were given for.** A redirect to
  another host is followed without them. A request that already carries an
  `Authorization` header of its own is left alone.
- MD5, MD5-sess, SHA-256 and SHA-256-sess, with or without `qop=auth`; the
  strongest offered wins. `auth-int`, SHA-512-256 and `userhash` are not
  supported. A request whose body comes from a `body_source` cannot be
  answered (it cannot be sent twice); a file or a string body can.
- Optional, like the cookie jar: an app that never says `digest()` or
  `any_auth()` links none of it. `digest_md5_hex()`, `digest_sha256_hex()` and
  `digest_response()` are the hashes and the formula, for a test or a server.

### Proxies that ask for credentials

A proxy that answers 407 is answered with `proxy_user` and `proxy_password`
-- Basic, Digest, NTLM (v2) or Negotiate, whichever it offers, strongest first
-- and only ever the proxy is told them, never the server behind it.
`"DOMAIN\\user"` gives NTLM its domain. Credentials may also be written into
the proxy itself, escaped as a URL escapes them, or set once for every request
that goes through a proxy:

```rust
fn behind_the_firewall(cx: &mut Cx) {
    rdil_net::proxyauth::set_proxy_credentials("proxy.corp:3128", "CORP\\ada", "s3cret"); // "" = any proxy

    rdil_net::proxyauth::on_proxy_auth_required(cx, |_cx, c| {
        // No credentials, or wrong ones: the request's answer was the 407.
        // Ask the person, set_proxy_credentials(), and send again.
        println!("{} wants {} ({})", c.proxy, c.schemes.first().map_or("?", |s| s.as_str()), if c.refused { "refused" } else { "asked" });
    });

    let mut r = rdil_net::Request::new(rdil_net::Method::Get, "https://example.com/");
    r.proxy = "http://ada:s3cret@proxy.corp:3128".into();   // or .proxy_login("ada", "s3cret")
    rdil_net::send(cx, r, |_, _| {});
}
```

On **Windows** WinHTTP answers the proxy itself once it has the credentials,
and with `proxy_system_credentials` it answers NTLM or Negotiate with the
signed-in user's own logon -- off unless asked for, since it tells the proxy
who is signed in. On **Android** `HttpURLConnection` can answer a proxy only
with Basic, so a request that carries proxy credentials goes out over rdil's own
HTTP/1.1 client on a `java.net.Socket` instead, tunnelling with `CONNECT` for
https, with the same TLS options (a CA, pins checked before a byte is written,
verification off): one exchange per connection, HTTP/1.1, and NTLM computed by
rdil itself (Kerberos is not offered). That client is linked only when
`set_proxy_credentials()`, `on_proxy_auth_required()`, `proxy_login()` or
`enable_proxy_auth()` is called -- an app that fills in `proxy_user` directly
calls `enable_proxy_auth()` once. A request whose body is a drained
`BodySource` cannot be sent twice, so its 407 is its answer.

### The HTTP cache

Off until `cache::enable()`. Then every GET is looked up and every cacheable
answer kept, on disk, in a private cache in RFC 9111's sense -- the app's own,
the same on the phone and in the preview:

```rust
fn offline_first(cx: &mut Cx) {
    let o = rdil_net::cache::Options { max_bytes: 20 << 20, ..Default::default() }; // dir: "dil-http" under the cache dir
    rdil_net::cache::enable(cx, &o);

    // What was stored, fresh or not, without asking; the network only on a miss.
    let mut quick = rdil_net::Request::new(rdil_net::Method::Get, "https://api.example.com/feed");
    quick.cache_mode = rdil_net::CacheMode::PreferCache;
    rdil_net::send(cx, quick, |_, r| println!("{}{}", r.summary(), if r.from_cache { " (cached)" } else { "" }));

    // Then the real answer -- which is stored for next time.
    let mut fresh = rdil_net::Request::new(rdil_net::Method::Get, "https://api.example.com/feed");
    fresh.cache_mode = rdil_net::CacheMode::NetworkOnly;
    rdil_net::send(cx, fresh, |_, _| {});
}
```

| `CacheMode` | |
| --- | --- |
| `Default` | HTTP's rules: fresh is used as it is, stale with a validator is revalidated (`If-None-Match`, `If-Modified-Since`) and a 304 revives it (`from_cache` and `revalidated`) |
| `PreferCache` | anything stored, fresh or stale, without asking; the network on a miss |
| `CacheOnly` | never the network: a miss is `Error::Offline` |
| `NetworkOnly` | always the network, and a cacheable answer is still stored |
| `NoStore` | neither looked up nor stored |

Freshness is `Cache-Control: max-age`, else `Expires` against `Date`, else --
for a status HTTP calls heuristically cacheable, with a `Last-Modified` -- a
tenth of the document's age, at most a day. `no-store` is never stored,
`no-cache` is stored and always revalidated, `Vary` is honoured (one variant
per URL is kept), and a request's own `Cache-Control: no-cache` / `max-age=0` /
`no-store` is honoured too. A POST, PUT, PATCH or DELETE that succeeds throws
away what was stored for its URL and its `Location`. What is kept is the body
the app saw -- already decompressed -- up to `max_entry` (8 MB by default), and
a request that streams (`on_chunk`, `download_to`) is served and stored like any
other. A `Set-Cookie` is never replayed from the cache. The least recently used
answers go first when the directory passes `max_bytes`; `clear()`, `remove(url)`
and `size()` are there for a settings screen.

### Two clocks instead of one timeout

`read_timeout_ms` is one number for two questions: how long until the server
answers at all, and how long an answer may go quiet. A download from a server
that thinks for ten minutes and then streams needs a long first and a short
second:

```rust
let r = r.phases(600000, 60000);    // first byte within 10 min; then never quiet for 60 s
```

The **first-byte** clock starts with the request and is pushed back while the
request body is still being sent; it ends when the status line and headers are
in. The **stall** clock restarts on every piece of the body. A phase left at 0
falls back to `read_timeout_ms`. Expiry is `Error::Timeout`, and the message
says which clock ran out. `Client::phases()` sets it for a Client. It is a
watchdog above both backends (Android has one read timeout only), linked only
by an app that calls `phases()`.

### UDP and the device's addresses

```rust
use rdil_net::udp::{interfaces, Options, Socket};

let sock = Socket::open(cx, &Options::default(), |cx, d| {
    // frame thread: d.from_host, d.from_port, d.bytes
});
if let Ok(sock) = &sock {
    sock.send("224.0.0.251", 5353, &query);       // an mDNS question, no group join needed
}

for i in interfaces() {                           // name, address, netmask, broadcast, up, loopback
    // ...
}
```

IPv4 only; `Options` has a bind port and address, `reuse`, `broadcast`, and a
multicast group to join. Names are not resolved -- a discovery knows the
addresses it wants. `interfaces()` is what a `/24` sweep starts from. Both live
in their own modules (`udp.rs`, `ifaddr.rs`), and the linker drops what an app does
not call.

### A TCP stream

One long-lived connection with bytes both ways -- a protocol of an app's own,
which HTTP cannot carry:

```rust
use rdil_net::tcp::{Events, Options, Socket};

let ev = Events {
    on_connected: Some(Box::new(|_cx| { /* the link is up */ })),
    on_data: Some(Box::new(|_cx, bytes| { /* a chunk, as it arrived */ })),
    on_closed: Some(Box::new(|_cx, why| { /* refused, timed out, dropped; "" when the peer closed */ })),
    ..Default::default()
};
let o = Options { connect_timeout_ms: 4000, ..Default::default() };   // name lookup included
let sock = Socket::connect(cx, "127.0.0.1", 47653, o, ev);
sock.send(&frame);                     // once connected; false before
sock.close();                          // or drop the last reference
```

The socket's own thread looks the name up, connects (in slices, so `close()` is
heard at once) and reads; every event runs on the frame thread, through the same
frame-task hook as the rest of rdil_net, and `on_closed` comes exactly once and
never after `close()`. `send()` writes straight away without blocking and leaves
what the kernel would not take for the thread to finish, in order. `no_delay`
(TCP_NODELAY) and `keep_alive` are on by default. A socket connects once:
reconnecting, and whatever backoff suits the protocol, is making another, which
keeps the policy with the app. `tcp.rs` is its own module.

The other end, for an app that is the server -- a desktop companion a phone
connects to:

```rust
use rdil_net::tcp::{Events, Server, ServerOptions};

let so = ServerOptions::default();     // address "127.0.0.1": this machine only
match Server::listen(cx, 47653, so, |cx, conn| {
    let c = conn.clone();
    conn.set_events(cx, Events {
        on_data: Some(Box::new(move |_cx, bytes| { c.send(&reply(bytes)); })),
        on_closed: Some(Box::new(|_cx, _why| { /* gone */ })),
        ..Default::default()
    });
    keep_session(conn);                // a connection nobody keeps is closed
}) {
    Ok(server) => keep_server(server),
    Err(err) => report(&err),          // the port is taken: said here, not later
}
```

`listen()` binds before it returns (port 0 picks a free one: `port()` says
which); `address` "0.0.0.0" or "" takes connections from every interface.
`on_accept` runs on the frame thread, and an accepted connection reads nothing
until it has returned, so the events set there hear everything the peer sent.
`close()` stops listening and leaves accepted connections open: they are the
app's. No socket, listening or accepted, is inherited by a program the app
starts. Three things serve either end: `queued()` is what `send()` accepted
that the kernel has not taken yet, `on_drained` says it has all gone (a sender
that paces large pieces by it never piles up memory behind a slow peer), and
`peer()` is the other end's `address:port`.

### Blocking sockets: rdil_net::sock

`rdil_net::tcp` and `udp` deliver on the frame thread, which suits a screen
talking to a device. What moves gigabytes, or runs where there is no frame at
all -- a server's sessions, a `rdil_work` task, a headless desktop process --
wants plain calls that block, on a thread of its own. That is
`crates/rdil-net/src/sock.rs`:

```rust
use rdil_net::sock::{Datagram, Listener, Stream};

let l = Listener::listen(47800, "")?;                     // "" = every IPv4 interface; port 0 = any
let mut s = l.accept(1000);                               // invalid on a timeout; l.close() wakes it
s.set_timeouts(60000, 60000);                             // per read / write; 0 = for ever
let mut hdr = [0u8; 12];
if s.read_exact(&mut hdr) {
    s.write_all(&reply);                                  // false: closed, timed out, shut down
}
s.peer_is_loopback();                                     // an `adb reverse` arrives from 127.0.0.1

let c = Stream::connect("192.168.0.10", 47800, 3000)?;
let d = Datagram::open(0, true, false)?;                  // broadcast allowed
d.send_to("255.255.255.255", 47801, b"who is there?");
let got = d.receive(1500);                                // Some((bytes, from_host, from_port))
```

One thread reads and one writes a `Stream` at a time; `shutdown()` and `close()`
come from any thread and wake a read, write or accept blocked on another (every
wait is a `poll()` in slices, since a local shutdown does not wake `WSAPoll`).
Handles are move-only; destroying one closes it. Plain BSD sockets on Android,
Linux and macOS, Winsock on Windows, in one translation unit
(`sock.rs`) that an app naming none of it does not link.

### WebSocket

`rdil_net::ws` (`crates/rdil-net/src/ws.rs`) is a WebSocket client, RFC 6455, with
the same thread rule as the rest: `open()` returns at once, and every handler
runs on the frame thread, in order.

```rust
use rdil_net::ws::{Options, Socket};

fn chat(cx: &mut Cx) -> Socket {
    let o = Options { protocols: vec!["chat.v2".into()], ping_interval_ms: 30000, ..Default::default() };
    let s = Socket::open(cx, "wss://chat.example.com/room", o);
    s.on_open(cx, |_, protocol| println!("open, speaking {protocol}"));
    s.on_message(cx, |_, m| println!("{}", m.text()));
    s.on_close(cx, |_, code, reason| println!("closed {code} {reason}"));
    s.on_error(cx, |_, _e, why| println!("{why}"));
    s.send_text("hello");          // queued until the handshake is done
    s                              // keep it: dropping the last one closes it
}
```

A `Socket` is a copyable handle; when the last copy goes the connection is
closed (1001) and no handler runs again, so a screen that keeps one in its
state closes it by leaving. `close(code, reason)` sends the close and waits up
to five seconds for the server's before dropping the connection. The handshake
carries the cookie jar's cookies (and keeps what it sets), `Options::headers`,
`origin` and `protocols`; `tls` and `proxy` mean what they mean for a request,
and plain `ws://` needs `tls.allow_cleartext`.

On **Android** the framing is rdil's own -- masking, fragments reassembled,
pings answered, UTF-8 checked, a message over `max_message` closed with 1009 --
over `java.net.Socket` and `SSLSocket`, through the system proxy with `CONNECT`
(answering its 407 as a request does). On **Windows** it is WinHTTP's own
WebSocket, which answers pings and sends keep-alives itself: `ping()` returns
false there, and `ping_interval_ms` is WinHTTP's keep-alive (15 s at least).
No extension is offered, so there is no `permessage-deflate`.

In a `.dil` it is an element, `WebSocket { }`, as follows:

```dil
Live : VerticalLayout {
    property string heard: ""

    WebSocket {
        id: live
        url: "wss://echo.example.org"
        active: true
        onTextMessageReceived: { heard = message }
        onStatusChanged: { heard = "status " + live.statusText }
    }

    Button {
        text: "Say hello"
        onClicked: { live.sendTextMessage("hello") }
    }
    Text { text: heard }
}
```

`url`, `active` (true opens, false closes, and a new `url` while active
reconnects), `requestedProtocols` ("a, b"), `origin`, `cleartext`,
`pingInterval` and `proxy` are written; `status` (0 connecting, 1 open,
2 closing, 3 closed, 4 error), `statusText`, `errorString`, `protocol`,
`closeCode`, `closeReason`, `bufferedAmount` and `handshakeStatus` are read.
`sendTextMessage()`, `sendBinaryMessage()` (base64, rdil having no byte type),
`open()`, `close()`, `closeWith(code, reason)` and `setHeader(name, value)` are
called; `opened`, `textMessageReceived`, `binaryMessageReceived`, `closed`,
`errorOccurred` and `statusChanged` are handled. It is declared in
`controls/common/web_socket.dil` as a `native object` over
`rdil_net::ws_object::WebSocketClient`, and is closed with the component that holds it.

### What the network is doing

`status()` answers whether there is a network, whether it costs money, and what
kind it is. It is informational on purpose: a request is never refused because
this said offline, and the answer is stale the instant it is read -- so it is
what a screen *says*, not what code decides on.

```rust
fn watch(cx: &mut Cx) {
    rdil_net::status::watch_status(cx, |cx, n| {
        Screen::set_net_status(cx, n.summary());   // "wifi", "cellular, metered", "offline"
        Screen::set_online(cx, n.online);
    });
}
```

`Reachability` carries `online`, `metered`, `transport` (`Wifi`, `Cellular`,
`Ethernet`, `Bluetooth`, `Vpn`, `Other`, `None`, `Unknown`), `known` -- false
when nothing could be asked, which is when `online` is a guess -- and
`simulated`. Two answers that say the same three facts are the same answer.

`status()` reads what the watcher last saw, so it costs nothing in a `bind`.
`status_now()` asks the platform there and then, on any thread and with no
watcher started -- for a background job deciding whether to go (a backup that
waits for Wi-Fi); it is a query each call, and a simulated answer holds there
too.
`watch_status()` returns a number for `unwatch_status()` and calls the handler
once straight away, so a screen has something to show before anything moves;
handlers run on the frame thread and only when the answer actually **changed**.
`simulate_status()` and `use_real_status()` are what the preview panel's
network buttons do, and what a test uses to take the machine out of the
question.

Underneath, nothing polls where the platform will say. On Windows
`NotifyIpInterfaceChange` wakes a re-read of the Network List Manager. On
Android the platform says nothing an app may hear without a Java class -- a
`NetworkCallback` is abstract, so registering one needs a subclass and a
subclass needs a dex -- and a recent Android will not let an app bind the
kernel's netlink route socket either, though rdil tries and uses it where a
kernel allows it. What is left is asking every two seconds, **and only while the
app is on screen**: off screen the thread parks on an untimed wait and costs
nothing, and coming back is an immediate re-read, so an app returning from the
background shows the right network on its first frame.

Android needs `ACCESS_NETWORK_STATE` for any of it. Without it the answer is
`Unknown` with `online` true, so a screen shows nothing rather than something
wrong.

### Reaching it from a .dil

There is no `HttpRequest` element. A screen reaches the network through
[Native Rust](#native-rust) and `bind`, which is enough for the whole API and is
what the declarative layer over it is being written on top of:

```dil
Now : VerticalLayout {
    id: page

    property string url:     "https://example.com/now"
    property bool   busy:    false
    property string outcome: ""
    property string body:    ""

    // Readable at any moment, so a binding may watch the module itself.
    property int inFlight: 0 bind "rdil_net::in_flight()"

    padding: 16
    spacing: 8

    function fetch() native {
        self.set_busy(true);
        let (url, me) = (self.url().to_string(), self.me());
        rdil_net::get(self.cx(), &url, move |cx, r| {
            let (outcome, body) = (r.summary(), r.text());
            me.with(cx, |s| {
                s.set_busy(false);
                s.set_outcome(outcome);
                s.set_body(body);
            });
        });
    }

    Button {
        text: "Now"
        enabled: !page.busy
        onClicked: { page.fetch() }
    }
    Text { text: page.busy ? "fetching..." : page.outcome }
    Text { width: fill; wrapMode: Text.WordWrap; text: page.body }
}
```

The body captures `self.me()`, a handle to the component, not the component: the
handler runs later, on a frame of its own, and `me.with(cx, |s| ..)` reaches the
component then, or does nothing if it is gone. It reads what it needs from the response
first (`r` is only lent to the handler). `set_<name>()` is the generated setter, which
ORs the dirty mask, so the binding
on `busy`, the text that reads `outcome` and everything downstream of them is
recomputed in the frame the handler ran in.

An app of any size puts those bodies in a module of its own instead, as
`samples/fetch` does in `app.rs`, and writes one line in the `.dil`:

```dil fragment
function fetch() native { crate::app::fetch(self); }
```

A `native` function that a **binding** calls must declare what it reads with
`reads(...)`, and is const. A function reached from a handler, which is what
starts a request, needs no list.

### JSON

`rdil_json` (`crates/rdil-json/`) is enough JSON to talk to an API and no
more: parse text into a value, read what is in it, build one, print it back. It
is one translation unit, and `Response::json()` is another, so an app that
fetches without parsing links no parser and one that parses without fetching
links no network.

```rust
fn landed(s: &mut Screen, r: &rdil_net::Response) {
    let doc = match r.json() {
        Ok(v) => v,
        Err(e) => return s.set_outcome(e.summary()),    // "3:17: expected ',' or '}'"
    };
    s.set_title(doc["slideshow"]["title"].to_str("").to_string());
    s.set_author(doc["slideshow"]["author"].to_str("unknown").to_string());
    s.set_count(doc["slideshow"]["slides"].size() as i32);

    for slide in doc["slideshow"]["slides"].elements() {
        println!("{}", slide["title"].to_str(""));
    }
}
```

**One value type does everything.** A `Value` is null, a bool, an int64, a
double, a string, an array or an object; it owns what is under it and copies and
moves like any other value, and the same type that comes out of `parse()` goes
into `dump()`. An object keeps the order it was parsed in; a lookup is a
backwards scan, so a duplicate name behaves as a browser's `JSON.parse()` leaves
it.

**Reading never fails, and never creates.** A name that is not there, or one
holding the wrong kind of thing, reads as the default:
`doc["a"]["b"].to_int(-1)` is `-1` whether `a` is missing, is a string, or is an
object with no `b`, and nothing in between has to be checked. That is the
**const** `operator[]`; the non-const one is the one that builds, which is why a
document being read is held as a `const Value` -- as `parse()` and
`Response::json()` hand it over.

| | |
| --- | --- |
| `type()`, `is_null()` … `is_object()`, `operator bool` | what it is |
| `to_bool()`, `to_int()`, `to_double()`, `to_string()`, `str()` | each taking the default to read as |
| `size()`, `empty()`, `has()`, `get()`, `at()`, `members()`, `begin()`/`end()` | arrays and objects |
| `make_object()`, `make_array()`, `set()`, `push_back()`, `remove()`, `clear()`, `reserve()` | building one |
| `dump(indent)`, `dump_to()` | 0 for one line, more to pretty-print |

**Numbers keep their kind.** An integer literal with no fraction and no exponent
that fits in an `int64` stays one, so a nineteen-digit id survives a round trip
exactly rather than landing on its nearest double. Anything else is a double,
printed back with the shortest text that reads as the same number, and with a
`.0` kept so that a double stays a double. `to_int()` and `to_double()` convert
either way, so a screen never has to know which the server sent.

```rust
fn post_one(cx: &mut Cx) {
    let mut body = rdil_json::object();
    body.set("from", "rdil".into());
    body.set("version", 13.into());
    body.set("exact", 9007199254740993i64.into());   // comes back unchanged
    let tags = body.entry("tags");
    tags.push("net".into());
    tags.push("json".into());
    body.entry("user").set("name", "Ada".into());    // makes the object on the way

    rdil_net::post(cx, "https://example.com/echo", body.dump(), "application/json", |cx, r| {
        Screen::set_payload(cx, r.json().map(|v| v.dump_indented(2)).unwrap_or_default()); // pretty
    });
}
```

**Parsing is strict and says where it stopped.** RFC 8259 exactly: no leading
zeros, no `NaN` or `Infinity`, no comment and no trailing comma, control
characters in a string escaped, `\u` surrogates paired, and UTF-8 validated on
the way in -- an overlong spelling, a lone surrogate or anything past U+10FFFF
is refused rather than passed on to bite a renderer later. `Error` carries a
line, a column, an offset and a message. `Options` turns on the two relaxations
a hand-written file wants (`comments`, `trailing_commas`) and caps `max_depth`
(128), which is what a hostile document meets instead of the stack.

```rust
fn load(text: &str) {
    let relaxed = rdil_json::Options { comments: true, trailing_commas: true, ..Default::default() }; // a file a person wrote, not a server
    match rdil_json::parse_with(text.as_bytes(), relaxed) {
        Ok(config) => use_config(config),
        Err(e) => println!("{}", e.summary()),
    }
}
```

`Response::json()` parses every time it is called and keeps nothing, so a
handler that wants the value twice keeps what it got. Turning an array into
typed rows a view repeats is a loop over it into a
[`rdil_ui::model::VecModel<T>`](#models) -- twenty lines in
`samples/fetch/app.rs`, which is the honest measure of what a screen
needs doing for it.

### JSON, streamed

`crates/rdil-json/src/stream.rs` reads JSON that arrives in pieces or is too big to
hold, with `parse()`'s rules exactly: the same strictness, the same `Options`,
and -- whatever the split -- the same error at the same line, column and
offset. Three shapes over one engine that takes a byte at a time:

```rust
use rdil_json::stream::Reader;

fn big_list(cx: &mut Cx) {
    // Each element of the array at a JSON Pointer, whole, as it completes --
    // and then forgotten: memory is one row, whatever the size of the list.
    let mut r = rdil_net::Request::new(rdil_net::Method::Get, "https://api.example.com/rows");
    let rows = rdil_net::stream_elements(&mut r, "/data/rows", |row| {
        println!("{}", row["name"].to_str(""));
        true                                          // false stops
    }, Default::default());
    rdil_net::send(cx, r, move |_, done| {
        let mut rows = rows.lock().unwrap();
        if done.ok() && !rows.finish() {              // only the handler knows the body is over
            println!("{}", rows.error().summary());
        }
    });

    // Pull: a token at a time, stepping over what is not wanted.
    let mut input = Reader::of(r#"{"skip": {"a": [1, 2]}, "keep": 7}"#);
    input.next();                                     // {
    input.next();                                     // "skip"
    input.skip();                                     // the whole object after it
    let key = input.next().text.clone();              // "keep"
    let n = input.next().i;                           // 7
    println!("{key} {n}");
}
```

| | |
| --- | --- |
| `json::Parser` | push: `feed()` any split of the bytes, `finish()` at the end; a `Handler`'s `begin_object()` ... `integer()`, `number()`, `string()` are called as things are found, and any may return false to stop |
| `json::Reader` | pull: `next()` gives one `Token` (`NeedMore` when the text so far is used up and more may be `append()`ed), `skip()` steps over a whole value, `read_value()` builds the next one |
| `json::ElementStream` | each element of the array a JSON Pointer names (`""` the document, `"/data/0/rows"`, `~0` `~1` escapes), or `ElementStream::ndjson()` for one value per line |

Its own translation unit, and `stream_elements()` / `stream_ndjson()` -- which
set `Request::on_chunk` -- another, so an app that parses whole documents links
none of it.

### The ground for a declarative layer

v13 stops at the Rust API. The declarative layer over it -- an element a `.dil`
writes instead of a `native` block -- is being written on top of what follows,
so this is the part of `rdil_net` that is a promise rather than an
implementation detail.

**Every fact about a request is readable, not only deliverable.** Nothing has to
be learned from a callback:

| what a wrapper wants | where it is |
| --- | --- |
| is it running, queued, done | `Handle::status()`, `Handle::finished()` |
| the answer | `Handle::response()` -- a default `Response` until it is there |
| how far along | `Handle::progress()`, the same value a progress handler is given |
| was it cancelled | `Handle::cancelling()` |
| is anything in flight at all | `rdil_net::in_flight()` |
| what the network is | `rdil_net::status()` -- a read of what the watcher last saw |
| how many cookies | `rdil_net::cookies::count()` |

All of them are cheap and none of them allocates on the happy path, so a
property may be `bind`-ed straight to one and polled once per frame drawn:

```dil fragment
property int  inFlight: 0     bind "rdil_net::in_flight()"
property int  cookies:  0     bind "rdil_net::cookies::count() as i32"
property bool online:   true  bind "rdil_net::status::status_now().online"
```

**A handle is a stable name for one request.** It is refcounted and copyable;
dropping every copy does not cancel or free anything, because the call holds a
reference until it is finished. So a wrapper may keep one in an element, copy it
into a closure, hand it to a screen and compare two of them, and a request that
outlives the element that started it still finishes cleanly.

**Every completion is on the frame thread, in order, through one queue.** The
handler, progress and a streamed chunk all arrive at the top of a frame, before
the screen is built. A wrapper therefore needs no thread of its own, no lock
around the state it publishes, and no "post this back to the UI thread" step.
The one thing it must not do is start a request from another thread: that is
where the frame-task hook is installed.

**What a wrapper must do to keep a screen's bindings dirty.** Writing an element
field directly bypasses rdil -- nothing that reads the property is recomputed.
There are exactly two ways to make a change visible, and a wrapper uses both:

1. **Call the generated setter** (`self.set_status(...)`, `screen->set_busy(false)`)
   from inside the handler. That ORs the property's transitive dirty mask, and
   because the handler ran at the top of the frame, everything downstream is
   recomputed in the same frame. This is the path for anything event-shaped: the
   answer landing, an error, a transfer being cancelled.
2. **`bind` a property to a value that is readable at any moment**, from the
   table above. `sync()` reads it once per frame drawn and calls the setter only
   when the value actually changed, so a bound property that sits still costs one
   comparison. This is the path for anything continuous: progress, in-flight
   counts, the network.

A `bind` is only read in a frame that is *drawn*, which is the other half of the
contract: `rdil_net` already wakes the host for every event it queues,
so the frame that shows a change happens without the wrapper asking for it. A
wrapper that computes something a request did *not* tell it about -- a timeout of
its own, say -- asks with `cx.tree.want_next_frame()`.

**Rows are a model, not a property.** An array from a response becomes a
`rdil_ui::model::VecModel<Row>` the Rust side owns and the screen names with
`property model<Row> rows bind "..."`; one `assign()` is one notice, and the view
makes its rows again rather than working out what changed. See
[Models](#models).

### What it costs, and what it logs

```
adb shell setprop debug.dil.net 1
adb logcat -s dilnet
```

Every request logs the method and URL going out, any redirect it followed, any
retry it waited for, and the status, the size and the time coming back.
`rdil_net::set_logging(true)` turns it on regardless of the property, on either
platform. `set_max_workers(n)` says how many requests may be on the wire at once
(4 by default); workers are made as they are needed and go away after a while
idle.

An app that makes no request pays **nothing**. The demo, notes and blank rebuild
to the same APK byte for byte with `rdil_net` and `rdil_json` in the tree, and
the check is the symbol table rather than a size that might have moved for
another reason: `llvm-nm` finds **0** `rdil_net` and **0** `rdil_json` symbols
in each of the three, and 268 and 37 in `samples/fetch`.

Within an app that does fetch, the split is by translation unit, so a feature
not used is a line that is not there. `tools/size-report.ps1` on `samples/fetch`
-- which uses everything but `Client` -- reads:

```
other: dil_net                     14,460     the core: URLs, redirects, retries,
                                              cancellation, streaming, the pool
other: dil_net_android             12,176     HttpURLConnection over JNI
other: dil_json                     6,756     the value, the parser, the printer
other: dil_net_cookies              5,056     the jar
other: dil_net_status_android       1,880     ConnectivityManager
other: dil_net_status                 728     reachability, the portable half
other: dil_net_body                   524     forms, multipart, auth
other: dil_json_net                   324     Response::json()
```

`dil_net_client` is absent from that list because the sample never makes a
`Client`. An app that calls `get()` and nothing else links the core and the
backend alone.

## Searching a list as the user types: `rdil_search`

`rdil_search` (`crates/rdil-search/`, the `search` feature: `rdil::search`) is the
engine under a "type to find" box: how well a typed needle matches a name, as a
number to sort by. A small crate of generic functions that depends on nothing.

```rust
use rdil_search::{Folded, Options, letter_mask, score};

let opt = Options::files();
let name = Folded { text: &folded, starts: Some(&starts), mask: letter_mask(&folded) };
let mut hits = Vec::new();   // the letters matched, to highlight
let s = score(&name, &needle, /*partial*/ true, &opt, Some(&mut hits));
```

`score()` is 0 for no match and higher for better: the needle held as written
(the whole name, then its start, then a word's start, then anywhere; earlier
and in a shorter name first), then its words in any order, then -- with
`partial` -- its letters in order ("vsc" in "Visual Studio Code"), letters
side by side and at word starts counting most. `find()` answers the cheaper
question: does it match at all, and where.

The engine does not fold text. Case, accents and width are the app's: each
system has its own idea of them, and a list searched at every key is usually
folded once and kept. `Folded` is a name folded ahead of time; any other type
is one by the `Name` trait: `size()`, `at(i)` (unit `i`, folded as the needle
is), `word_start(i)`, and, for the options that ask, `stem()` (where the
extension's dot is) and `letters()`. Units are `u8`, `u16`, `u32` or `char`, the
same in the name and the needle; the places in `hits` count those units.

Every rule and every weight is a field of `Options`, so lists that want
different things share the code and each keeps its order
(`Options { stem: false, ..Options::files() }`):

| option | what it switches |
| --- | --- |
| `wildcards` | `*` and `?` make the needle a pattern over the whole name |
| `words_any_order` | "studio visual" finds "Visual Studio" |
| `one_letter_at_word` | a one-letter needle only at the name's start or a word's |
| `stem` | the name but its extension counts as the whole name |
| `letter_mask` | a needle with a letter the name lacks is refused early |
| `strict_len` | needles up to this length must begin at a word's start |
| `order_bounded` | letters-in-order always scores under held-as-written |
| `first_way_past` | past this length, the first placing found, not the best |

and the weights (`held`, `at_start`, `whole`, `at_word`, `ends_word`,
`letter_beside`, `gap_cost`, ...) are beside them. Two sets are given:
`Options::files()` for file names (patterns, extensions) and
`Options::launcher()` for a launcher's names (words in any order, a lone letter
only at a word's start).

The scores are the ones DIL's `dil::search` gives: `tools/search-parity` runs
both engines over the same made-up names. `tests/search` has the engine's tests.

## Declared requests: `.req`

A `.req` file declares an app's HTTP requests the way a `.qry` declares its SQL: `rdilc`
reads it and writes a Rust class per request over `rdil_net`, with a typed setter per
field, the url, headers, timeouts, retries and body built from the declaration, and the
answer mapped into the app's own classes and models. A `.dil` sends one with a `Request`
element, checked against the file when the screen is compiled. No `.req` text reaches
the device, nothing is parsed at run time, and an app that names no `.req` links none of
it. `samples/api` is the worked example: three requests against a public JSON API, sent
from a screen with no Rust in between.

```rust
// build.rs: each .req compiles to a module req_<file>, re-exported from crate::req
rdilc::build::app(&["ui/main.dil"], &rdilc::build::Options { requests: vec!["api.req".into()], ..Default::default() });
```

Several files may be given. The same line hands the files to `rdilc` when it compiles the
app's `.dil` files, and to the preview.

### The file

```req
native {                                  // Rust the generated module needs, copied out as it is
use crate::app::User;
}

Common {                                  // a block with no url is only ever reused
    id: common
    base    "https://api.example.com/v1/"
    header  string "Accept": "application/json"
    timeout connect 15000 read 30000
    retry   2
}

GetUser {                                 // the block's name is the Rust struct
    id: user                              // the id is the registry key, and mandatory
    use request Common                    // everything Common declares
    url "users/{Number}"                  // joined to the base

    param string "Number"                 // interpolation only: nowhere on the wire
    param get bool "verbose": false       // ?verbose=false
    header string "X-Trace": null         // left out when it was never set

    result json object {
        type native "app::User"           // a type the app has (crate::app::User): written field by field
        member int    "id"
        member string "name"
        member string "email": ""                   // a default when the answer has none
        member string "city" path "/address/city"   // a JSON Pointer; the member's name otherwise
    }
}
```

**Blocks and `use`.** Every block has an `id`, and its name is the class `rdilc` writes.
`use request X` takes everything another block declares; `use headers X` and
`use params X` take only those. An own declaration always beats a reused one, a later
`use` beats an earlier, a cycle is an error, and a chain is at most 8 deep. A field
replaces a reused one of the same name in the same place only: a `param get "X"` beside
a reused `header "X"` is an error, not a silent swap. A block that
ends up with no `url` has no `send()`. `base` is joinable and inherited; `url` is the
block's own, resolved against the base when it is relative (RFC 3986 section 5.2, as
`rdil_net::Url::resolve` does it, and as the `.http` file beside the code shows it). A block's name is a Rust
class in namespace `req`, so it cannot be a C++ keyword or a name the generated code
declares itself (`std`, `Result`, `Place`, `FieldDesc`, `FieldType`, `BodyKind`,
`AuthKind`, `RequestDesc`, `ResultKind`, `jmap`, `Register`, `kAll`, `g_register`,
`kDigestOn`, `kPhasesOn`, `map_...`), nor the file's stem when the file has a struct of
its own (that is the structs' namespace). A bare `param` no template names is warned
about -- it is set and never sent -- and so is a `{` in `agent` or `proxy`, which are
sent as written. Counts (`timeout`, `retry`, `redirects`) are 32-bit.

**Fields.** `header <type> "<name>"` is a request header. `param get` goes in the query
string, `param post` in the body, and a bare `param` only into a `{Name}` in a url, a
header or an `auth` line. The types are `string`, `int`, `real`, `bool`, `list<string>`
(a query parameter that repeats) and `file` (a path on the device, sent as a multipart
part). A field with no default is required: sending without it fails with
`MissingField` before anything goes out. `: null` makes it optional and left out when
unset. A field's setter is its name made an identifier (`"X-Trace"` is `set_X_Trace`),
and `as key` names it yourself. `{Name}` in a `base` or `url` is percent-encoded, so a
value cannot add a path segment of its own. A `param raw string` is the exception, for a
whole address the app has already built and encoded (a server's root with its scheme,
port and a path prefix). Only an interpolation-only string can be raw. `{id}`, `{now}`,
`{cache}`, `{files}` and `{external}` are always there: the block's id, the time, and the
platform's directories.

**Every `rdil_net` setting is a line**, shared through `use` like anything else:

```
verb    get | post | put | patch | delete | head     // GET when not said
timeout connect 15000 read 30000                     // either, or both
timeout first-byte 600000 stall 60000                // the two-clock watchdog
retry   2
redirects 5 | redirects off
cookies on | off                                     // DIL's own jar, persisted
proxy   "host:port"
agent   "my-app/1.0"
auth    basic "{User}" "{Password}" | bearer "{Token}" | digest "..." "..." | any "..." "..."
tls     pin "sha256/..." | ca "certs/private-ca.pem" | cleartext on
discard body                                         // keep the mapped payload, not the raw body too
```

The Digest and watchdog units are linked only when a block asks for them, so a `.req`
that does not costs nothing.

**Bodies**, for a verb that carries one:

```
body form                                    // x-www-form-urlencoded: the default for `param post`
body json                                    // the post params as one JSON object, in their types
body multipart                               // a part each, and a file part for a `file` field
body raw "<text with {Name}>" type "<content type>"
body file "<path>" type "<content type>"     // read as it is sent
body json type "application/vnd.api+json"    // any kind may say its Content-Type
```

A body writes its own `Content-Type`, so a `header "Content-Type"` beside one is
an error that points at `type`. A multipart type gets the boundary the parts were
written with appended (`multipart/related; boundary=...`), so it names none
itself. A `head` request takes no `result`: its answer has no body. A url-less
block is only reused, so the verb and body checks wait for the block that sends it.
A `param raw` value holding a control character or a space is refused when the
request is built (`BadUrl`): the request line could not carry it.

**Results**, exactly one per request:

```
result string                                        // .text
result bytearray                                     // .bytes
result json object                                   // .json: an rdil_json::Value
result json object { ... }                           // .value: mapped into a type
result json array path "/items" { ... }              // .rows: a Vec<T>
result json array path "" into model "app::rows()"   // straight into an app model
result json array path "" into model "app::rows()" key "id"   // merged by key
result file "{cache}/photos" "{id}-{Number}.jpg"     // .path and .filename: streamed to disk
```

A mapped `type` is either `native "app::User"`, a class the app already has (a data
class, a `.dil` struct, the row type behind a model), or a bare name like `"Created"`,
which `rdilc` writes as a struct in a namespace named after the file. Two blocks may map
one such type from differently shaped answers (a list endpoint's `path "/full_name"`, a
detail endpoint's `"/name"`) as long as the members' kinds, names and defaults agree:
where a member is read from is each block's own mapping. A member is written
through `set_<name>()` when the class has one and through the field otherwise, decided by
the Rust compiler where it is written. `member object<T>` and `member list<T>` nest, with
paths relative to their element. Reading is lenient between scalars (`"7"` reads as an
int, `1` as a bool); a value nothing converts is `BadMember`, and a JSON `null` counts as
absent. Mapping runs on the worker, so a megabyte of JSON costs no frame. Only an
`into model` update waits for the frame thread, and with `key` a row that is still there
keeps its place and its delegate.

In a `result file`, a bound value loses its path separators (`/ \ :` and the other
characters a filename cannot hold become `_`) in the directory exactly as in the name, so a
value cannot walk the file out of the tree; `{cache}`, `{files}` and `{external}` stay
directories. A field that carries a whole directory the app built itself — an absolute
path — must be `param raw string "Dir"`, or `C:/Users/me/books` arrives as one folder named
`C__Users_me_books` under the working directory.

### From Rust

```rust
use crate::req;

fn load(cx: &mut Cx, n: i32) {
    req::GetUser::new()
        .set_Number(n.to_string())
        .set_verbose(true)
        .send(cx, |cx, res| {                          // on the frame thread
            if res.success {
                show(cx, &res.value.name, &res.value.city);
            } else {
                show_error(cx, &res.summary());        // "HttpStatus 404: Not Found", ...
            }
        }, None);
}
```

`send()` returns `rdil_net`'s own `Handle`, so `cancel()`, `status()` and `progress()`
work as they do anywhere else, and an optional second argument takes progress.
`send_into(obj, done)` fills an object the app holds, leaving alone what the answer does
not name. `send_blocking()` is for code already off the frame thread, and `build()` gives
the `rdil_net::Request` it would send.

Every result carries an `Outcome`: `success`, `status`, `failure` (`Failure::Offline`,
`Timeout`, `HttpStatus`, `MissingField`, `BadJson`, `MissingMember`, `BadMember`,
`FileWrite` and the transport's own), `message`, `total_ms`, `receiving_ms`, `sent`,
`received`, `attempts`, the final `url`, the response `headers` and the raw `body`.
Nothing throws.

**By id.** Every block is in a registry too, so a screen driven by configuration, a test
or a tool can make a request from two maps of strings:
`make_request("user", headers, params, done)`, or `prepare_request("user")` to fill a
`Prepared` with `set_header()` / `set_param()` and send it later. The typing is gone
there: an unknown param is `UnknownField`, a value that does not parse is `BadField`,
and an unknown header is sent as it stands. The answer is the raw body. The registry is
in its own translation unit, so an app that only uses the classes links none of it.

`crates/rdil-net/` puts a request's progress on a screen:
`rdil_net::req::progress_into(screen)` writes whichever of `progress`, `sent`,
`received` and `attempt` the screen declares, so a binding follows it and an
`onProgressChanged` written in the `.dil` runs.

### The `Request` element

```req
Common {
    id: common
    base "https://jsonplaceholder.typicode.com/"
}

ListPosts {
    id: posts
    use request Common
    url "posts"
    param get int "userId"
    result json array path "" {
        type "Post"
        member int    "id"
        member string "title"
    }
}

CreatePost {
    id: newpost
    use request Common
    url  "posts"
    verb post
    param post int    "userId"
    param post string "title"
    body json
    result json object {
        type "Created"
        member int "id"
    }
}
```

```dil requests
PostsPage : VerticalLayout {
    id: page
    property int    userId: 1
    property string draft:  ""
    property string line:   ""

    Request {
        id: posts
        request: "posts"                   // the id, checked when this file is compiled
        userId: page.userId                // a field, typed: a string here is an error
        onFinished: { page.line = "{result.count} posts" }
        onFailed:   { page.line = "{failure}: {message}" }
    }

    Request {
        id: poster
        request: "newpost"
        userId: page.userId
        title: page.draft
        onFinished: { page.line = "created {result.id}" }
    }

    Button { text: "Load"; enabled: !posts.busy; onClicked: { posts.send() } }
    TextField { text: page.draft; onTextEdited: { page.draft = text } }
    Button { text: "Post"; onClicked: { poster.send() } }
    ProgressBar { value: posts.progress < 0 ? 0 : posts.progress }
    Label { text: posts.failure == ReqFailure.Offline ? "no network" : page.line }
}
```

`request:` names a block by id, and is resolved when the `.dil` is compiled: the id,
every field name and every field's type are checked where they are written, with a
"did you mean". A field the block declares without a default has to be given one, and a
block with no url says it cannot be sent. A field's rdil name is its setter's name
(`"X-Trace"` is `X_Trace:`). A field is written, never read back.

`busy`, `progress` (-1 while the size is unknown), `sent`, `received`, `attempt`,
`success`, `status`, `failure`, `message` and `url` are read, polled once a frame, so a
binding follows a request with no handler at all. `failure` is a `ReqFailure`, the Rust
`Failure` name for name, so `failure == ReqFailure.Offline` is checked and
`"{failure}"` prints the word.

`send()` and `cancel()` are called from a handler. A field bound to a property is
evaluated again by `send()`, so `page.userId = 3; posts.send()` sends 3. A second
`send()` supersedes the first, and a cancelled, superseded or orphaned request (its
element destroyed, a delegate recycled) runs neither `onFinished` nor `onFailed`, which
is what makes a `Request` inside a `ListView` delegate safe.

`result` is read a member at a time in a handler: `result.<member>` for each member of a
mapped object whose type rdil has (`int`, `real`, `bool`, `string`), `result.text` for a
string, `result.length` for bytes, `result.path` and `result.filename` for a file, and
`result.count` for an array or an `into model`. A nested object, a list member and an
untyped JSON document are Rust's to read, or are reached through the model they filled.

A screen that holds no `Request` links nothing of `rdil_net`.

### Tooling

- `rdilc --dump-req api.req` prints every block as it stands once `use` has been
  resolved, which is what the device's descriptors will say.
- Every build writes `target/rdil-req/<app>/<stem>.req.http` and `<stem>.req.curl.sh`: the
  same requests as something a person can fire by hand, in an editor's REST client or a
  shell. Credentials are redacted: the auth, a declared value or a query value whose name
  looks secret, the user and password written in a url or a proxy. (`rdilc api.req -o <dir>
  --dump-secrets` writes them as declared.) Digest and any-auth come out as `--digest` and
  `--anyauth` (in the `.http`, a comment: there is no header to write before the server's
  challenge). A key pin is curl's `--pinnedpubkey 'sha256//...'`; a `cert-sha256/` pin has
  no curl form and is a comment. Neither file is compiled into anything.
- `debug.dil.req` on Android (`adb shell setprop debug.dil.req 1`), `DIL_REQ_LOG`
  elsewhere: one line per request naming the block, where it went and what came back.
  `rdil_net::req::set_log_sink()` sends the same lines anywhere else.
- In the preview, the panel's **requests** section lists every block the app can send,
  takes a value for each field (the declaration's default is shown when it is left
  empty), sends it through `prepare_request()` and shows the outcome, the headers and the
  first 4 KB of the body. Under it, the request log shows every request anything sent,
  the previewed screen's own included. A send from the panel writes nothing the screen
  holds.
- The Zed extension (`rdilc --lsp`) highlights `.req` files and reports their errors as
  you type.

## Bluetooth

`rdil_bt` (`crates/rdil-bt/`) is Bluetooth for an app's Rust: BLE central --
scanning and a GATT client -- and Classic RFCOMM, the serial-port link an
HC-05 speaks. Backends: Android (BLE and Classic, `android.rs`) and Windows (a WinRT
BLE central, `win.rs`), Linux (BlueZ over rdil-dbus, `bluez.rs`) and the Mac (a
CoreBluetooth LE central, `apple.rs`: a peripheral is known by the identifier this Mac
gave it, not a MAC address); Classic -- discovery, RFCOMM, `paired()` beyond Windows' paired
LE devices and BlueZ's paired devices -- is Android's alone. Tests can put in the fake backend (`fake.rs`,
`rdil_bt::fake::use_fake(cx)`). The status per platform is in `docs/BLUETOOTH.md`. An
app without the `bluetooth` feature has none of it, its Java included
(`DilBluetooth.java` is a dex of its own, packed only by an app that asks).

```rust
use rdil_bt::{GattEvents, GattOptions, LinkConfig, RfcommOptions, ScanOptions, StreamEvents, WriteType};

rdil_bt::request_access(cx, Box::new(|cx, granted| { /* ... */ })); // BLUETOOTH_SCAN + _CONNECT (12+), fine location before
rdil_bt::on_power_changed(cx, Some(Box::new(|cx, p| { /* the adapter switched on or off */ })));
rdil_bt::request_power_on(cx);                       // the system's "turn Bluetooth on?"

let so = ScanOptions { services: vec!["180d".into()], ..Default::default() }; // short UUIDs are the base UUID's
let scan = rdil_bt::start_scan(cx, so,
    Box::new(|cx, a| { /* address, name, rssi, services, manufacturer data */ }),
    Box::new(|cx, why| { /* "" when duration_ms ran out */ }));

let go = GattOptions { mtu: 247, ..Default::default() };   // asked for before on_ready
let ev = GattEvents {
    on_ready: Some(Box::new(|cx| { /* connected, services() discovered */ })),
    on_notify: Some(Box::new(|cx, svc, chr, value| { /* ... */ })),
    on_closed: Some(Box::new(|cx, why| { /* "" for the device disconnecting */ })),
};
let dev = rdil_bt::connect_gatt(cx, &address, go, ev);
dev.subscribe(cx, "180d", "2a37", true, Box::new(|cx, r| { /* r.ok, r.error */ }));
dev.read(cx, "180a", "2a29", Box::new(|cx, r| { /* r.value */ }));
dev.write(cx, svc, chr, &bytes, WriteType::Default, done);

let se = StreamEvents { on_data: Some(Box::new(|cx, bytes| { /* ... */ })), ..Default::default() }; // rdil_net::tcp's shape
let link = rdil_bt::connect_rfcomm(cx, &address, RfcommOptions::default(), se); // SPP by default; `secure` pairs first
link.send(b"AT\r\n");
```

Every callback runs on the frame thread, never inside the call that caused it.
The `shared_ptr` a start or connect returns is what keeps it alive: dropping it
closes it, and after `close()` no callback of it runs again. GATT operations
queue -- Android runs one at a time and silently drops what arrives meanwhile
-- and each `done` comes exactly once: with the answer, `timed out`
(`op_timeout_ms`), or `disconnected`. Android's status 133 on a connect is
retried (`retries`), and every failure carries Android's status as text
(`GATT status 62 (the connection failed to establish)`). `paired()` lists the
bonded devices, `Discovery` finds Classic ones that are not.

The manifest is the app's: `samples/btprobe/AndroidManifest.xml` has the
permission set by Android version, with `neverForLocation` on the scan. Before
Android 12 a scan also needs location switched on; `scan_needs_location_on()`
says when that is what is stopping it. `samples/btprobe` is the whole API on
a screen: scan, connect, pick a characteristic and read, write or subscribe,
and an RFCOMM terminal.

### A remembered device: rdil_bt::Link

`rdil_bt::Link` (`crates/rdil-bt/src/link.rs`) is what sits above
`Scan`/`Gatt` for an app that talks to one particular kind of gadget behind a
settings screen with a device picker: scan by name prefix, connect, and stay
connected -- reconnecting is just running the same loop again.

```rust
use rdil_bt::{Link, LinkConfig, LinkEvents};

let cfg = LinkConfig {
    name_prefix: "an app".into(),
    services: vec!["180d".into()],   // optional: scan only for this service's advertisers
    ..Default::default()
};
let ev = LinkEvents {
    // GattEvents::on_notify is connect_gatt()'s own slot, and Link is the one that
    // connects -- LinkEvents::on_notify is how a caller that never sees that call still
    // reaches it, for the life of one accepted connection.
    on_notify: Some(Box::new(|cx, svc, chr, value| { /* ... */ })),
    on_ready: Some(Box::new(|cx, g| {
        if g.find("180d", "2a37").is_none() {
            return false;                              // not one of ours -- keep looking
        }
        g.subscribe(cx, "180d", "2a37", true, Box::new(|_, _| {}));
        true                                           // keep it
    })),
    on_disconnected: Some(Box::new(|cx, why| { /* ... */ })),
    on_connect_failed: Some(Box::new(|cx, address, why| { /* ... */ })),
    ..Default::default()
};
let link = Link::create(cfg, ev);
link.set_remembered(&saved_address);   // "" = none yet
link.start(cx);
```

The idle loop, run at `start()` and again after every disconnect or
rejection: a remembered address connects directly (`Gatt::connect()` needs no
prior scan -- Android opens a GATT link from a bare address), and a
name-prefix scan runs instead with nothing remembered, or as a fallback after
`remembered_attempts` (3) failed attempts in a row on the remembered address
-- one round scans, taking the remembered address whatever its name (unless
its last try connected and `on_ready` refused it) or any other name-prefix
match, then the next round tries the address again; `remembered_attempts = 0`
never scans while something is remembered. Every scan the loop makes is
filtered by `LinkConfig::services` when that is set (Android refuses an
unfiltered scan while the screen is off). `on_ready` decides whether a
connected candidate is kept -- `false` (a required characteristic is
missing) is exactly like the device never having been found, and the loop
moves on to the next candidate, or retries after `retry_delay_ms`. An attempt
that fails before `on_ready` fires `on_connect_failed(address, why)` and waits
`retry_delay_ms`; a connection that was up and is lost reconnects at once (the
next frame), and only a failure of that first attempt waits.

Selector mode (`open_selector()`/`close_selector()`) is a second idle state
for a device-picker screen: a continuous scan with no name filter (every
device this radio can see, not just name-prefix matches; the service filter
only with `selector_uses_services`) populating `discovered()`,
never auto-connecting. `connect_now(address)` is the picker's "Select"
action -- works on any address, remembered or not; persisting it as the new
remembered device is the caller's own job (a setting, a database row), same
as with `remembered()` generally: Link only acts on what it is told.

Not Android-only itself: `Link` is written only against `Scan`/`Gatt`'s
interface, so it builds and runs anywhere those do -- the fake peripheral
below included.

### A fake peripheral for tests: rdil_bt::fake

`rdil_bt::fake` (`crates/rdil-bt/src/fake.rs`) is a whole
alternative implementation of `rdil_bt`'s platform functions (`Scan::start`,
`connect_gatt`, `power()`, ...) -- the same role `none.rs` plays where there is no
backend, but backed by a scriptable in-process peripheral instead of answering
`unsupported` to everything. A test turns it on with `fake::use_fake(cx)` (per
context, never both a real and a fake backend at once), and every `rdil_bt`/`Link`/
app-level Bluetooth code above it runs unmodified against it:

```rust
use rdil_bt::fake::{self, Peripheral};

fake::use_fake(cx);
let peer = Peripheral::new("AA:BB:CC:DD:EE:FF", "an app");
peer.add_characteristic("180d", "2a37", rdil_bt::NOTIFY | rdil_bt::READ | rdil_bt::WRITE, b"");

// ... start the code under test (an rdil_bt::Link, an app's own BleLink) ...

peer.notify("180d", "2a37", &[0x01, 0x02]);        // as if the device sent it
verify!(peer.write_log().len() == 1);              // what the code under test wrote
peer.disconnect_now("out of range");               // on_closed fires, Link's loop restarts
```

A `Peripheral` advertises and accepts connections for as long as it exists;
more than one can exist at once, for a selector-mode scan that should list
several. `advertising`, `connectable`, `fail_next_connect` and
`connect_delay_ms` script the scan/connect paths `Link`'s own reconnect logic
exercises; `advertised_services` is what its advert carries (empty: every
service it declares) -- what a scan's `ScanOptions::services` filter is
matched against, and what `Advert::services` reports;
`write_log()`/`clear_write_log()` are what a suite asserts a protocol's
frames against.

The radio is scripted too: `fake::set_power(Power::Off)` ends every running
scan (`on_stopped("bluetooth is off")`) and closes every connection (`"bluetooth
is off"`), new ones fail with the same words until `set_power(Power::On)`,
and `on_power_changed` hears each change; `set_power_on_answer(bool)` is what
`request_power_on()` gets while off. `fake::set_access(false)` refuses the
permission (`has_access()` false, scans and connects fail with `"no
permission"`), and `set_access_answer(bool)` is what `request_access()`'s
dialog answers. `fake::reset_radio()` puts all of it back -- a fixture's
`cleanup()`. `crates/rdil-bt`'s own tests are the suite for `Link` and these knobs.
Everything runs through the same `rdil_core::timer::after()` the real backends use, so a suite drives it with the ordinary
`run_posted()`/`run_due_timers()` pump (`rdil_core::post`, `rdil_core::timer`: the
`pump_until()` pattern), never a special case for the fake.

`samples/btguide/tests/pulse_link_test.rs` is the worked example (a link
discovering, reading,
writing and reconnecting against a fake an app peripheral, with nothing about
`BleLink` itself aware that the radio underneath it is not real.

## Notifications and background work

System notifications -- now, at a time, and from a push message -- and work the
system runs when the app is closed, downloads included. Three
modules, each with a Rust API and `.dil` builtins:

| | Rust | `.dil` | Android | Windows |
|---|---|---|---|---|
| notifications | `rdil_notify` (`crates/rdil-notify/`) | `Notification.*` | NotificationManager, AlarmManager | WinRT toasts, ScheduledToastNotification |
| background work | `rdil_work` (`crates/rdil-work/`) | `Work.*` | JobScheduler | Task Scheduler |
| downloads | `rdil_work::download`, `system_download` | `Work.download`, `Work.systemDownload` | rdil_net in a job; DownloadManager | rdil_net in a task; BITS |
| push | `rdil_push` (`crates/rdil-push/`) | -- | Firebase Cloud Messaging | none (no WNS) |

### What an app asks for

The Rust is in `dil_support` like everything else and costs an app that names
none of it nothing. What the linker cannot drop -- classes the *system*
instantiates from the manifest, the manifest entries, the exported `JNI_OnLoad`,
Firebase -- comes only with a feature of the app's:

```toml
# Cargo.toml
[features]
default = ["notifications", "background_work", "downloads", "push"]
notifications = ["rdil/notifications"]      # DilNotify*, the tap trampoline, alarm + boot receiver
background_work = ["rdil/background_work"]  # DilWork, the JobService
downloads = ["rdil/downloads"]              # the DownloadManager receiver (implies background_work)
push = ["rdil/push"]                        # implies both

[package.metadata.rdil]
push_config = "google-services.json"
```

Each flag's `<service>`, `<receiver>`, `<activity>` and `<uses-permission>`
entries are merged by build.ps1 into a copy of the app's manifest
(`build\<abi>-<app>\gen\AndroidManifest.merged.xml`), which is what aapt2
links; `hasCode` becomes true for the `classes.dex` the flags bring. The app's
own `AndroidManifest.xml` is never written to and needs none of these entries.
On Windows the same flags turn on the host's headless entries and the toast
registration; PUSH does nothing there. An app with none of the flags builds
exactly as it did before they existed.

### Notifications

```rust
use rdil_notify::{Channel, Importance, Notification};

rdil_notify::create_channel(cx, &Channel {
    id: "news".into(), name: "News".into(), description: "Headlines as they happen".into(), importance: Importance::High,
});

let n = Notification {
    channel: "news".into(),
    title: "Backup done".into(),
    body: "412 photos".into(),
    payload: "open:backups".into(),     // comes back when it is tapped
    ..Default::default()
};
let id = rdil_notify::show(cx, &n);

rdil_notify::schedule(cx, &n, now_ms + 3600000, 0);             // in an hour, app closed or not
rdil_notify::schedule(cx, &n, tomorrow_9am_ms, 86400000);       // and every day after
rdil_notify::cancel(cx, id);
```

A notification with the same `id` replaces the one up, which is how a
progress bar moves (`progress`, `progress_max`, `ongoing`, `silent`). On
Android 13 and later the app must be granted `POST_NOTIFICATIONS`:
`rdil_notify::request_permission(done)` asks, `permitted()` answers (Windows has
nothing to ask: the person's switches are in Settings, which `request_permission`
opens on the notifications page when they are off for the app). A scheduled
notification is exact when the app may set exact alarms (Android 12+:
`can_schedule_exact()`, `open_exact_alarm_settings()` for the switch), and
otherwise within a few minutes; it survives the app's process and, through the
boot receiver, a reboot. The status-bar icon is the app's
`res/drawable-*/ic_notification.png` when it ships one -- white on transparent,
as Android draws a small icon; the launcher icon, opaque, comes out a plain
square -- and the launcher icon otherwise (rdil_alarm's notifications follow
the same rule).

**The tap** comes back to a hook, on the frame thread -- the one that launched
the app included, kept until a hook is set:

```rust
rdil_notify::set_tap_hook(cx, Some(|cx, t| router::open(cx, &t.payload)));
```

On Android a tap goes through `DilNotifyTap`, a trampoline with no UI that
queues the payload and brings the app up as its launcher icon would (a
NativeActivity never hears `onNewIntent`); the queue is drained each time the
activity comes to the front. On Windows the toast is raised under the
AppUserModelID `DIL.<id>`, registered per user the first time, and a tap is a
launch of the `dil-<id>:` URL protocol registered beside it, which the running
instance is handed (or which starts the app). `--unregister` takes both out.

From a `.dil` screen:

```dil
Label { text: Notification.permitted ? "on" : "off" }           // follows the answer
Label { text: "last tap: " + Notification.lastTap }             // and Notification.tapCount
Button { text: "Ask"; onClicked: { Notification.requestPermission() } }
Button { text: "Now"; onClicked: { Notification.show("Saved", "3 files", "open:files") } }
Button { text: "Later"; onClicked: { Notification.scheduleIn("Stand up", "It has been an hour", 3600000) } }
Button { text: "At"; onClicked: { Notification.schedule("Meeting", "Room 4", Date.ymd(2026, 9, 2, 9, 30)) } }
Button { text: "Tomorrow"; onClicked: { Notification.schedule("Backup", "Nightly", Date.now().addDays(1)) } }
Button { text: "Clear"; onClicked: { Notification.cancelAll() } }
```

`show`, `schedule` and `scheduleIn` answer the id. `schedule` takes the moment
as a [`date`](#dates-and-calendars) and `scheduleIn` a delay in milliseconds: a
moment in milliseconds since 1970 does not fit an `int` (32 bits), and a moment
is written as a `date` rather than as a bare `real`, so a number there is an
error that says so. Reading `lastTap` or
`tapCount` is enough to start hearing taps; a screen needs no Rust for it. Without
the NOTIFICATIONS flag, and in the preview, `show()` logs the notification and
puts it on screen as a toast.

### Background work

A task is a Rust function registered under a name before anything runs (in `main()`,
before `dil_start()`: the app's start-up and a task's own process both go through it):

```rust
fn sync(_cx: &mut Cx, _t: &mut rdil_work::Task) -> rdil_work::Result {
    let q = rdil_net::Request::new(rdil_net::Method::Get, FEED_URL);
    let r = rdil_net::send_blocking(&q, Default::default());   // a task's own thread: it may wait
    if !r.ok() {
        return rdil_work::Result::Retry;      // the system tries again later
    }
    store::save(r.data());
    rdil_work::Result::Success
}

// main.rs, before dil_start(): what DIL's DIL_TASK lines do (the app's start-up and a
// task's process alike)
rdil_work::register_task("sync", sync);
```

and is scheduled by name, from Rust or a handler:

```rust
let q = rdil_work::Request {
    task: "sync".into(),
    period_ms: 3600000,      // hourly (Android's floor is 15 minutes)
    network: true,           // also unmetered, charging, idle
    ..Default::default()
};
rdil_work::schedule(&q);     // the same tag again replaces it; cancel("sync")
```

```dil
Button { text: "Sync soon"; onClicked: { Work.schedule("sync", "", 30000) } }
Button { text: "Hourly"; onClicked: { Work.schedulePeriodic("sync", "", 3600000) } }
```

The system runs it when it is due and its conditions hold: with the app open, in
the background, or long gone -- then in a process started for it, with no screen.
So a task touches no screen. It has files, rdil_net (synchronous `send()` is
fine: a task has a thread of its own), rdil_sql, rdil_json and rdil_notify; a
task that has to hand something to a screen that may be up uses `poster.post()`.
An asynchronous task answers `Result::Pending` and calls `task.finish()` later;
the runner pumps rdil's frame tasks meanwhile, so `rdil_net`'s callbacks arrive.
When the system wants it to stop (`task.stopped()`, `task.on_stop(...)`) it has
a few seconds, and should answer `Retry`.

- **Android**: `JobScheduler`. `DilWorkService` loads `libmain.so` (a no-op in
  the app's own process) and calls the task on its own thread; about ten minutes
  a run. A persisted job survives a reboot.
- **Windows**: a Task Scheduler task per tag, under `\DIL\<app id>\`, running
  `<exe> --dil-task <name> ...` -- no window, the task, and out; per user, no
  elevation. A one-shot removes itself once it ran; `Retry` schedules another in
  five minutes. The log goes to `%LOCALAPPDATA%\<id>\logs\<id>.log`.
- **The preview**: nothing is scheduled; `rdil_work::run("sync", data)` runs a
  task in-process, which is also how a test calls one.

**When content changes** (Android): a request with `content_uris` runs when any
of them changes -- `rdil_media::watch_uris()` for a photo taken -- even with the
app closed. It is JobScheduler's content trigger: one run, `content_delay_ms`
after the changes stop and at most `content_max_delay_ms` after the first, and
neither periodic nor persisted (Android allows neither), so the task schedules
itself again to keep watching -- under another tag, since scheduling a job under
the id of one still running stops it -- and a periodic request beside it is what
brings the watch back after a reboot. Elsewhere the URIs are ignored.

```rust
let q = rdil_work::Request {
    task: "an app's file".into(),
    tag: "org.example.app".into(),
    content_uris: rdil_media::watch_uris(),
    content_delay_ms: 8000,       // a burst of photos is one run
    content_max_delay_ms: 60000,
    persisted: false,
    ..Default::default()
};
rdil_work::schedule(&q);
```

**At once, behind a notification** (Android): JobScheduler runs a content
trigger when it sees fit -- minutes after the change for an app in a good
standby bucket, hours for a rarely used one. An app whose point is reacting at
once (a photo backup) keeps a foreground service instead: the `keep_alive` feature and
`crates/rdil-keepalive/`.

```rust
let o = rdil_keepalive::Options {
    task: "an app's file".into(),                  // a registered task, run in this process
    title: "an app".into(),
    text: "Backing up new photos".into(),
    watch_uris: rdil_media::watch_uris(),
    delay_ms: 3000,                              // after the last change
    ..Default::default()
};
rdil_keepalive::start(&o);                       // from the app while it is in front
rdil_keepalive::set_text("an app", "Backed up · 405");   // the notification, any thread
rdil_keepalive::stop();                          // and kept stopped after a reboot
```

`dil.DilKeepAlive` is a foreground service of type `specialUse` (no daily limit,
unlike `dataSync` on Android 15) with a minimum-importance notification that
opens the app (the app's icon, or the system's sync icon for an app with
none: a foreground service's notification without one gets the app killed);
ContentObservers on the URIs run the task on a thread of its own
`delay_ms` after the changes stop, and once when it starts; with `watch_network`
also when a network comes up (a default-network callback: back home on Wi-Fi). It is sticky -- the
system brings the process back if it dies -- and a boot receiver starts it again
after a reboot or an update while it was on; its options live in
SharedPreferences for that. Android 12+ starts it only while the app is in
front; Android 13+ shows its notification only with `POST_NOTIFICATIONS`. On
the test phone a photo taken with the app's process gone reached the server
in under four seconds. Elsewhere `available()` is false.
DIL's `dil/keepalive/test/keepalive-device-test.ps1` checks all of it on a plugged-in
phone with a small app of its own: the service in the foreground, its task run
by a new picture with the app in the background, the restart after its process
is killed (MIUI/HyperOS refuses that to an app it does not know, so it is a
skip there), and what the helpers below answer.

The same header covers what else decides whether an app may run in the
background, which no permission request reaches:

```rust
if !rdil_keepalive::battery_exempt() {
    rdil_keepalive::request_battery_exemption();   // Android's "always run in the background?" (MIUI: its battery page)
}
let screen = rdil_keepalive::vendor_screen();      // "Autostart" on Xiaomi, "App launch" on Huawei, ...; "" elsewhere
if !screen.is_empty() {
    rdil_keepalive::open_vendor_screen();          // that screen, else the app's own info page
}
```

`battery_exempt()` is `PowerManager.isIgnoringBatteryOptimizations` and is worth
reading again when the app comes back to the front. The makers' screens --
Xiaomi/Redmi/POCO's Autostart, Huawei/Honor's App launch, Oppo/Realme/OnePlus's
Auto launch, Vivo/iQOO's Background startup, Samsung's sleeping apps, Asus's
auto-start manager -- are their system apps' own activities, opened by component
name (the packages are under `<queries>` in the manifest fragment) and tried in
turn; none of them can be read, so an app says what to do there. Only Xiaomi's
has been tried on a phone.

### Alarms

An alarm clock's alarm is more than a scheduled notification: it has to wake
the device, open the app over the lock screen, ring at the alarm volume with
the app's process gone, and take a Snooze from the notification. That is
`rdil_alarm` (`crates/rdil-alarm/`, an app), behind one more flag:

```toml
[features]
alarms = ["rdil/alarms"]          # implies notifications
```

```rust
use rdil_alarm::{Action, Alarm};

let a = Alarm {
    id: 1,                                     // the same id again replaces
    at_unix_ms: next_ring_ms,
    title: "Alarm".into(),
    body: "07:00 · Work".into(),
    payload: "an app's files".into(),    // to the task, the hooks, and the tap
    task: "an app's file".into(),                 // a registered task: the ring itself
    actions: vec![Action::new("snooze", "Snooze"), Action::new("dismiss", "Dismiss")], // up to three buttons
    ..Default::default()
};
rdil_alarm::set(&a);                           // false where there is no alarm clock: fall back
rdil_alarm::cancel(1);

fn ring(cx: &mut Cx, t: &mut rdil_work::Task) -> rdil_work::Result {
    start_ringing(cx, t.data(), t.finisher());  // rdil_audio, the vibration pattern; finish(Success) when it ends
    rdil_work::Result::Pending
}
rdil_work::register_task("an app's file", ring);
rdil_alarm::set_fired_hook(cx, Some(|cx, f| { /* the task is starting */ }));
rdil_alarm::set_action_hook(cx, Some(|cx, a| if a.action == "snooze" { snooze(cx) } else { dismiss(cx) }));
```

On Android the alarm is `AlarmManager.setAlarmClock()`: exact, allowed while
the device idles, with the alarm icon in the status bar and the next alarm on
the lock screen. When it falls due a receiver starts `DilAlarmService`, a
foreground service that posts the alarm's notification -- high importance,
category alarm, no sound of its own, with a full-screen intent, so the system
opens the app over the lock screen when the screen is off or locked and shows a
heads-up with the buttons when the phone is in use -- takes a wake lock, loads
`libmain.so` and runs the task on a thread of its own, exactly as a `rdil_work`
job runs; the task's runner pumps rdil's frame tasks, so the app's timers and
`a poster's post()` work with no screen up. The service, and its notification, end
when the task does: a ring the app ends from its ring page is the task's
`finish()`. A button reaches the action hook; the notification's tap, and the
full-screen intent, reach the app as a tap with source `"alarm"` and the
payload. The app's manifest names **`dil.DilActivity`** -- a `NativeActivity`
that shows over the lock screen and turns the screen on when the intent that
starts or returns to it says so, and hands a new intent to native code as a
tap -- with `android:launchMode="singleTask"`; everything else about the host
is unchanged. After a reboot, an update or a change of the clock or the zone,
the stored alarms are armed again, and one already past rings at once.

The flag merges `USE_EXACT_ALARM` (the alarm clock's own, granted without a
prompt), `USE_FULL_SCREEN_INTENT`, `WAKE_LOCK`, `VIBRATE`, the foreground
service permissions and types (`systemExempted`, `mediaPlayback` beside it)
and the receiver. Android 14 may withdraw the full-screen permission:
`can_use_full_screen()` says, `open_full_screen_settings()` opens its page.
The activity the full-screen intent woke stays over the lock screen until
`show_over_lock_screen(false)` -- call it when the ring is over, and the phone
goes back behind its keyguard; the next alarm's intent turns it on again.

Two small things beside it, for the ring itself: `rdil_audio::StreamOptions::usage`
(`Usage::Alarm` plays on the alarm stream -- the alarm volume, through Do Not
Disturb as the system allows, focus asked for as an alarm; `mixer::set_options()`
reopens the shared stream with it, `mixer::options()` reads it back), and
`rdil_ui::screen::platform::vibrate_pattern(ms, repeat_from)` / `stop_vibration()` -- off,
on, off, on milliseconds, repeated from an index, unclamped, with alarm
attributes, working with no activity -- beside the 80 ms `vibrate()` pulse.

On Windows the alarm is a Task Scheduler one-shot under `\DIL\<app id>\`
("alarm <id>": it wakes the machine, and one slept through starts as soon as
the machine is back) that starts the exe with `--dil-alarm <id>`, beside a
record of the alarm under `<files>\dil_alarm\`. That launch shows the alarm's
toast -- scenario alarm, so it stays until acted on; silent, since the task
rings; the buttons as protocol activations, which the host hands on as it hands
a tap -- and then hands the alarm to the instance already running or, with
none, goes on as the app itself with no window shown: the task rings in that
process (the app's own sound, through `rdil_audio`), and when the task is over
the process quits, unless a tap on the toast or a second launch showed the
window meanwhile. Make the app `single_instance` (WindowsManifest.json), so a
launch while the hidden one rings shows it rather than starting another.
`dismiss_notification(id)` takes the toast down: call it when the ring ends,
from the screen or the auto-silence. `can_use_full_screen()` is true,
`show_over_lock_screen()` does nothing, and `--unregister` removes the tasks and
records with the rest.

Everywhere else, and in the preview, `set()` answers false and the log says
so: the app falls back to what it has (a scheduled notification, say, and its own
clock while it runs).

### Downloads

Two kinds, chosen per call:

```rust
// The system's downloader: keeps going with the app closed, shows its own
// progress, needs nothing of the app's.
let s = rdil_work::SystemDownload {
    url: "https://example.com/big.zip".into(),
    path: "Download/big.zip".into(),      // Android: public Downloads; else the app's external dir
    on_done_task: "unpack".into(),        // runs even if the app is closed then
    ..Default::default()
};
let a = rdil_work::system_download(&s);

// rdil_net in a task: the app's own headers, TLS pins, and a resume from where
// a stopped run left off (Range into <path>.part).
let d = rdil_work::Download {
    url: "https://api.example.com/export".into(),
    path: "exports/latest.json".into(),   // under files_dir()
    title: "Exporting".into(),            // a notification with a bar, with notifications
    headers: vec![("Authorization".into(), format!("Bearer {token}"))],
    ..Default::default()
};
let b = rdil_work::download(&d);

rdil_work::set_download_hook(cx, Some(|cx, s| { /* Done / Failed */ }));
```

`download_status(id)` answers either kind at any time; `cancel_download(id)`
stops one and removes its partial file. An on-done task gets
`"<id>\n<done|failed>\n<path>"` as its data. From a `.dil`:
`Work.download(url, path, title)` and `Work.systemDownload(url, path, title)`
answer the id as an `int` (0 when the download could not be started), which is
what `Work.cancelDownload(id)` takes back: rdil_work numbers its own downloads
from 2^30 up to the end of an int for exactly that, and a system downloader's
ids are small. Keep it in an `int`: `cancelDownload` takes the `int` it was
given and refuses a `real`. On
Windows the system's downloader is BITS, which starts the exe as
`--dil-download-done <job>` when a job ends.

### Push

```rust
rdil_push::set_token_hook(cx, Some(|cx, t| my_server::register_device(cx, t)));
rdil_push::set_message_hook(cx, Some(|cx, m| inbox::add(cx, &m.get("id"))));
rdil_push::subscribe("news");
```

`push` fetches a pinned Firebase Messaging -- 23.2.1, the newest whose code is
not Kotlin, with its whole dependency tree (`crates/rdil-push/fcm_artifacts.txt`,
DIL's list) -- into `third_party/fcm` (or `RDIL_FCM_DIR`) at its first build, dexes it with rdil's service, links the AARs' resources and merges
their manifests. `PUSH_CONFIG` is the `google-services.json` the Firebase console
gives for the app; rdil initialises Firebase from it (`DilFcmInit`), with no
Gradle plugin. A message with a notification part is shown by the system while
the app is not in front, and its tap reaches `rdil_notify`'s tap hook with source
`"push"`. Every message reaches the message hook -- at once if the app is
running, else when it next runs. With the app closed two data keys are acted on
without any Rust: `dil_title`/`dil_body` (and `dil_payload`, `dil_channel`) post a
notification, `dil_task` (and `dil_data`) runs that `rdil_work` task. Sending is
the server's: FCM's HTTP v1 API, or the console's test message with the token.

### What it costs

Measured on `samples/notifywork` (arm64): NOTIFICATIONS, BACKGROUND_WORK and
DOWNLOADS together bring a 20 KB `classes.dex` (the APK is 353 KB); the Rust is
whatever the app names, as always. PUSH adds about 2.2 MB of dex (Firebase and
the support libraries it names), taking the same APK to 1.5 MB. An app with no
flag is byte-for-byte what it was (`samples/blank`: 270,553 bytes before and
after).

### Limits

- A notification tap reaches a NativeActivity that is brought back, not
  recreated, only through rdil's own notifications' trampoline: a push
  notification the system showed itself delivers its tap when the activity is
  (re)created with that intent.
- One job run on Android lasts about ten minutes; `download()` resumes across
  runs, and Android 14's user-initiated transfer jobs are not used.
- Windows has no channels, and a repeating scheduled toast is queued as its
  next 32 occurrences, topped up whenever the app schedules it again.
- No push on Windows (WNS) and none in the preview.

`samples/notifywork` is the probe for all of it.

## Links, shares and drops

What other apps hand this one. An app says once, in its
build, which links open it and what it takes from a share sheet:

```toml
[features]
default = ["links", "share_in"]
links = ["rdil/links"]
share_in = ["rdil/share_in"]
```

```rust
// build.rs
rdilc::build::app(&["ui/main.dil"], &rdilc::build::Options {
    links: vec!["myapp:".into(), "https://example.com/app".into()],   // a custom scheme, a verified link
    share_in: vec!["text/plain".into(), "image/*".into(), "*/*".into()], // MIME types from the share sheet
    ..Default::default()
});
```

and a screen listens with `Inbound`, an element that draws nothing:

```dil
Links : Item {
    property string page: ""
    property list<string> attached: []
    Inbound {
        id: inbound
        onLinkOpened: { page = url }        // the link that started the app too
        onShared: { attached = files }      // readable copies; text and mimeTypes beside them
    }
    Text { text: inbound.launchUrl }
}
```

`Inbound` has `launchUrl` (the link that started the app, `""` when the launcher
did), `lastUrl` and `linkCount`, `lastText`, `lastSubject`, `lastFiles` and
`shareCount`; `onLinkOpened` has `url`, `onShared` has `text`, `files` and
`mimeTypes` (a list each, in the same order). What arrives before the screen
exists -- the link that started the app -- waits for it and comes as the first
`onLinkOpened`. Rust listens with `rdil_ui::screen::platform::add_link_listener()` and
`add_share_listener()` (`crates/rdil-ui/src/inbound.rs`). **Opt-in:** with neither
word the app links none of it, and `Inbound` is unknown to rdilc.

What each word writes:

| | `LINKS myapp:` | `LINKS https://host/path` | `share_in` |
|---|---|---|---|
| Android | `VIEW` filters on a trampoline activity (`dil.DilInbound`, in `classes.dex`) | the same with `autoVerify` (App Links) | `SEND` / `SEND_MULTIPLE` filters; files copied into the cache before the app comes up |
| iOS | `CFBundleURLTypes` | `applinks:` associated domains (Universal Links) | a share extension, `PlugIns/Share.appex` |
| macOS | `CFBundleURLTypes` | -- | -- |
| Windows | the scheme under `HKCU\Software\Classes`, registered on first run per version (`--unregister` takes it out) | -- | -- |
| Linux | `x-scheme-handler/myapp` in the `.desktop` file, `Exec=... %U` | -- | -- |

A link given to a second launch goes to the running app and the launch exits --
on Windows and Linux even for an app that is not `single_instance`. Verified
links are inert until each host serves the file the build writes a template of,
in `gen/links/`: `/.well-known/assetlinks.json` (fill in the signing
certificate's SHA-256) and `/.well-known/apple-app-site-association` (the team
id). Hosting them is the app's own business.

On iOS the share extension copies what it is given into the app group
`group.<bundle id>` and opens the app by `<bundle id>-dilshare:`; the app takes
it then and each time it comes to the front. A device build signs the extension
with its own profile: `build-ios.sh --share-profile <file>` (for
`<bundle id>.share`, granting the app group); without one the extension is left
out. A free Personal Team cannot have an app group: text and links still travel,
files do not.

To try it: `adb shell am start -a android.intent.action.VIEW -d "myapp://item/42"`,
`adb shell am start -a android.intent.action.SEND -t text/plain --es
android.intent.extra.TEXT hello`, `start myapp://item/42` (Windows, after one
run), `open myapp://item/42`, `xdg-open myapp://item/42`. The preview takes
`--link <url>`, `--share-text <text>` and `--share-file <path>`.
`samples/links` shows all of it, with a drop area and the rich clipboard.

Windows has no share target (it needs a packaged MSIX app), so "Open with" and
the command line are how files reach a Windows app; `share_file()` there is
unchanged.

## Audio

`rdil_audio` (`crates/rdil-audio/tests/audio.rs`) plays sound and
records it. **It is opt-in:** an app that does not say `audio` links none of it,
and the elements below are not even known to rdilc -- writing `Audio { }`
without it is an error that says which word to add.

```toml
[features]
default = ["audio", "audio_mp3", "audio_ogg", "audio_flac", "audio_record"]   # audio alone: WAV, Audio, MediaPlayer, SoundEffect
audio = ["rdil/audio"]
audio_mp3 = ["rdil/audio_mp3"]
audio_ogg = ["rdil/audio_ogg"]
audio_flac = ["rdil/audio_flac"]
audio_record = ["rdil/audio_record"]
```

| word | what it adds | what it costs (`libmain.so`, arm64, `-Oz`, stripped; DIL's `tests/media-audio/size-variants.ps1`) |
| --- | --- | --- |
| `audio` | the streams, the mixer, WAV, and the elements; on Android the focus listener's dex, inside `libmain.so` | 30 KB for a `SoundEffect` alone, 47 KB for an `Audio`, 55 KB for both |
| `mp3` | MP3 (minimp3) | 24 KB |
| `ogg` | Ogg Vorbis (stb_vorbis) | 26 KB |
| `flac` | FLAC, native and in Ogg (dr_flac) | 40 KB |
| `record` | `AudioRecorder`, `rdil_audio::In` and `Recorder`; `RECORD_AUDIO` in the Android manifest | 11 KB |
| `opensl` | OpenSL ES behind AAudio, for Android 7 (API 24/25, which have no AAudio) | 2 KB and a link to `libOpenSLES.so` |
| `opus` | Ogg Opus: `Player`/`Clip` play `.opus`, and `rdil_audio::encode_opus()` (`crates/rdil-audio/src/codec.rs`) writes it; libopus 1.5.2, vendored in `third_party/opus` (BSD) | not measured |
| `mp3enc` | `rdil_audio::encode_mp3()`: PCM to MP3; shine 3.1.1, vendored in `third_party/shine` (LGPL-2.0) | not measured |

`audio_mp3`, `audio_ogg` and `audio_flac` with an `Audio` is 137 KB over the same app with no audio (DIL's measurement). Without `opensl`, Android 7 has no sound:
the elements say so in `errorString` and everything else runs.

A sound named by a run-time `source` must be packed with `assets = ["<dir>"]` in `[package.metadata.rdil]`, and
that directory has to sit under the directory of one of the app's `.dil` files (the build refuses it otherwise); it
is packed at its path relative to that directory, which is what `source` spells — `ui/sounds/click.wav`
next to `ui/main.dil` is `source: "sounds/click.wav"`. See [Build integration](#build-integration).

### The elements

```dil
Audio {
    id: music
    source: "music/theme.ogg"          // an asset (ASSETS), or an absolute path
    loops: Audio.Infinite
    volume: 0.8
    onFinished: { click.play() }        // a chime at the end
    onFocusLost: { music.pause() }     // the app decides; nothing pauses by itself
}
SoundEffect { id: click; source: "sounds/click.wav" }
Button {
    text: music.playing ? "Pause" : "Play"
    onClicked: { click.play(); music.toggle() }
}
Slider {
    to: music.duration
    value: music.position
    onMoved: { music.seek(value) }
}
```

- **`Audio`** plays a file or an asset: `play()`, `pause()`, `stop()`,
  `toggle()`, `seek(ms)`; `playing`, `paused`, `position` and `duration` (ms),
  `status` (`Audio.NoMedia`, `Loading`, `Loaded`, `EndOfMedia`, `Invalid`),
  `volume`, `muted`, `loops` (`Audio.Infinite` is -1), `autoPlay`,
  `errorString`. Signals: `playingChanged`, `positionChanged` (every
  `notifyInterval` ms while playing, 50 by default), `durationChanged`,
  `statusChanged`, `finished` (once, at the end of the last loop),
  `errorOccurred`, `focusLost(transient, canDuck)`, `focusGained`.
- **`MediaPlayer`** is the same player under the longer names and numbers,
  for code ported code: `playbackState` (`MediaPlayer.StoppedState`,
  `PlayingState`, `PausedState`), `mediaStatus`, `error` and `errorString`,
  `setPosition()`, `hasAudio`, `seekable`, and the `playbackStateChanged`,
  `mediaStatusChanged` and `errorOccurred(error, errorString)` signals. Elsewhere there may be
  volume on an `AudioOutput`; here `volume` and `muted` are on the player.
  Audio only: `hasVideo` is false.
- **`SoundEffect`** is a sound effect: the sound is decoded once when `source` is
  set and kept, and each `play()` is a voice of its own, so presses in quick
  succession overlap instead of restarting. `loops`, `volume`, `muted`,
  `playing`, `status` (`Null`, `Loading`, `Ready`, `Error`), `loaded`,
  `isLoaded()`, `SoundEffect.Infinite` (-2).
- **`AudioRecorder`** (with `record`) records the microphone into a 16-bit WAV:
  `outputLocation` (a relative path is under `rdil_ui::screen::platform::files_dir()`),
  `record()`, `stop()`, `recorderState`, `recording`, `duration`, `level` (the
  peak since the last frame, 0..1, for a meter), `actualLocation`,
  `errorString`. `record()` asks for the microphone permission first; an Apple
  app's manifest JSON gives the `microphone` usage string.

A `play()` before the file has loaded plays as soon as it has. Every handler
runs on the frame thread.

### From Rust

```rust
// A tone, straight from the audio thread: the synth-grade layer.
fn start_tone() -> rdil_audio::Out {
    let mut phase = 0.0f64;
    rdil_audio::Out::open(&rdil_audio::StreamOptions::default(), Box::new(move |out: &mut [f32], frames: usize, channels: usize| {
        let step = 2.0 * std::f64::consts::PI * 440.0 / f64::from(rdil_audio::callback_rate());
        for i in 0..frames {
            for c in 0..channels {
                out[i * channels + c] = 0.2 * phase.sin() as f32;
            }
            phase += step;
        }
    }))
}
```

- **`Out`** and **`In`** are the callback streams. Ask for a rate, a channel
  count (1 or 2) and a `Latency` class (`Normal`, `Low`, `PowerSaving`);
  `granted()` says what the device gave. The callback runs on a high-priority
  thread the backend owns: no locks, no allocation, no I/O there. A device that
  goes away (headphones out) is followed to the new default, and the callback
  carries on (`reopened()` counts it). `underruns()` counts the device playing
  silence because a callback was late.
- **`mixer`** is the one shared `Out` every element plays through: `play()` a
  `Voice` (anything that fills frames at its own rate and channel count) with a
  gain and an end callback; `set_gain`, `set_paused` and `stop` ramp rather
  than click. A voice at another rate than the device's is resampled
  (windowed sinc, 32 taps). The stream closes five seconds after the last voice
  ends (`set_idle_close_ms`), or never, with `set_keep_open(true)`, for the
  lowest first-sound latency. `set_options()` reopens it at once with another
  latency class, voices and all.
- **`Player`** plays a file, decoded a little ahead on a thread of its own;
  **`Clip`** is SoundEffect's preloaded sound; **`Recorder`** writes the
  microphone to a WAV on a thread of its own; `open_decoder()` reads the formats
  the build has (`formats()` lists them).

### Platforms

| platform | output and input |
| --- | --- |
| Android | AAudio (dlopen'd: API 26+), OpenSL ES behind it with `opensl` |
| Windows, and the preview | WASAPI shared mode, event-driven; `Latency::Low` through `IAudioClient3` at the engine's smallest period |
| macOS | CoreAudio: the default output unit, a HAL unit for the microphone |
| iOS | CoreAudio's RemoteIO, with the `AVAudioSession` set to Playback (PlayAndRecord once something records) |
| Linux | PipeWire, else PulseAudio, else ALSA, each dlopen'd |

**Audio focus.** On Android, `play()` asks for audio focus (`audioFocus: false`
turns that off) and asks that the system not duck the app by itself. Every change
reaches `focusLost` / `focusGained` and nothing pauses by itself: the app
decides. On iOS the session's interruptions (a call, Siri) arrive the same way;
the desktops have no such thing.

**Measured.** On the test phone (Android 14, AAudio): 48 kHz, a 192-frame burst
and 8 ms output latency for `Latency::Low`, no underruns. On Windows WASAPI
gives a 480-frame period (10 ms) and 22 ms of buffer at the same setting, the
floor of that machine's driver. DIL's `tests/media-audio/audio-test.ps1` (the decoders
against libsndfile, the resampler, the mixer and Player offline, WASAPI for
real) and `audio-element-test.ps1` (the elements, headless) are the suites;
`samples/audio` is the sample and the device check.

**Not here (on purpose).** A media session (lock-screen and headset controls,
SMTC, MPRIS), video, effects graphs, spatial audio, MIDI, network sources, and
AAC (no vendored decoder; the platforms' own codecs may come later).

## Layouts from data

Most of a rdil app is compiled: rdilc knows every element, binding and handler
when the app is built. Some screens are not known then -- a dashboard a server
arranges, a promotion that changes weekly, a form an administrator designs.
`rdil_ui::dynamic` (`rdil-ui's dynamic, rdil-dyn`) builds those at run time from a JSON document,
out of the same runtime classes compiled screens use, and shows them in a
`Host { }` inside a compiled screen. **It is opt-in:** an app that does not say
`dynamic` links none of it, and `Host` is not known to rdilc without it.

```rust
// build.rs: the components a document may name (DIL's DYNAMIC StatTile Button)
rdilc::build::app(&["ui/main.dil", "ui/stat_tile.dil"], &rdilc::build::Options {
    dyn_components: vec!["StatTile".into(), "Button".into()],   // empty: the runtime primitives only
    ..Default::default()
});
// Cargo.toml: features dynamic = ["rdil/dynamic"]
```

A document names **the runtime primitives** -- `Item`, `Rectangle`, `Text`,
`Image`, `Row`, `Column`, `Flow`, `Grid`, `RowLayout`, `ColumnLayout`,
`GridLayout`, `StackLayout` -- and **the compiled components the app names after
`dynamic`**: its own (`StatTile`) or shipped controls (`Button`). Nothing else:
a component not named carries no table, costs nothing, and a document that
names it gets a placeholder.

**There is no logic in a document.** Values are literals, store keys and
string templates; handlers name actions the app wrote. Anything clever lives in
a compiled component the document places -- which is the design, not a gap: no
expression evaluator, no script engine, nothing a server can make the app run.

### The Host

```dil
Host {
    id: board
    width: fill
    source: "layouts/home.json"        // an asset (ASSETS), or an https address
    onLoaded: { console.log("shown") }
    onAction: (name, nodeId) => {       // "onClicked": "refresh" in the document
        if (name == "refresh") board.source = "layouts/home.json"
    }
}
Text {
    visible: board.status == 3          // Loader's numbers: Null 0, Ready 1, Loading 2, Error 3
    text: board.errorString
}
```

To the screen around it, a Host is one box, sized by what it shows on an axis it
is not given -- as a `Loader` is -- and what it shows can change at any time; the
compiled parts re-lay out around new content in the same frame. `source` loads
in the next frame; `""` empties the Host. A document that cannot be built at all
(not JSON, over the limits, a bad signature, a network error) leaves what was
shown, sets `status` to Error and says why in `errorString`; one that builds
with mistakes shows, with placeholders, and `errorString` lists the mistakes.
`onAction` hears every action the tree runs, after a Rust handler of the same
name (below), if there is one. A Host holds no children in the .dil, and a
document holds no Host.

### The document

```json
{
  "type": "Column", "id": "home", "spacing": 12,
  "children": [
    { "type": "Text", "text": "{@count} new", "color": "#808080", "font": { "pixelSize": 16 } },
    { "type": "Rectangle", "width": "100% - 16", "height": "8px", "radius": 4, "color": "@accent" },
    { "repeat": "@people", "template": { "type": "Text", "text": "@.name" } },
    { "type": "StatTile", "label": "Orders", "value": "@orders", "onTapped": "openOrders" },
    { "type": "Button", "id": "save", "text": "Save", "onClicked": "save" }
  ]
}
```

| key | what it is |
| --- | --- |
| `type` | the element: a primitive, or a component the app named after `dynamic` |
| `id` | the node's name: what an action is given, and `Tree::find()` |
| `children` | the nodes inside, for an element that holds any |
| `onX` | a handler: names an action (`"onClicked": "save"`); a component's callbacks without parameters |
| anything else | a property, as the .dil names it: `"font.pixelSize": 16`, or grouped, `"font": { "pixelSize": 16 }` |

Values are what the property takes: a number of dp, `"12px"`, `"12dp"`; for
`width` and `height` also `"fill"`, `"content"`, `"50%"`, `"100% - 16"`;
colours as a .dil writes them (`"#3366ff"`, `"#803366ff"`, `"steelblue"`); enum
values by name (`"WordWrap"` or `"Text.WordWrap"`); `true`/`false`; text.
**`"@key"`** is the store's value for `key`, converted as a literal would be;
**`"{@count} of {@total}"`** is a template, for text; **`"@.field"`** is the
row's, inside a repeat. `"@@text"` is the literal `@text`. A child
`{ "repeat": "@list", "template": { ... } }` is one copy of the template per row
of the store's `list`, in the list's order and following it as it changes.

Mistakes do not stop a document. An unknown type, an unknown property, a value
of the wrong type or an enum value that does not exist is reported with the path
to it -- `children[2].color: '#zz' is not a colour` -- and that node becomes a
red placeholder (or that property keeps its default) while the rest shows.
Every document is held to **limits**: 4 MB of text, 64 levels of nesting,
20,000 nodes counting every repeat's copies (`BuildLimits`). `rdilc --schema`
writes the format's JSON Schema from the same property tables (the build leaves
it at `gen/dil-layout.schema.json`), for validating documents elsewhere and an
editor's completion.

### The store

```rust
fn fill() {
    let s = rdil_ui::dynamic::store();
    let mut s = s.borrow_mut();
    s.set("count", 3.into());                 // every node reading "@count" or "{@count}" follows
    s.set("accent", "#2e9e5b".into());
    let people = s.list("people");            // a repeat's rows
    let mut row = rdil_json::object();
    row.set("name", "Ada".into());
    people.append(row);                       // one more copy, in place
}
```

A key is looked up, never computed. `set()` reaches only the nodes that read
that key -- a subscription table, not a re-evaluation of the tree -- and lays
out only when what changed can move something. A list is a `rdil_ui::model::VecModel` of
JSON rows, kept with `append`, `insert`, `remove`, `set` and `assign` like any
model (a `.req`'s `into model` fills one too); a changed row re-reads its copy
in place. The store must outlive the trees that read it; `rdil_ui::dynamic::store()`
is the one documents read when none is named.

### From Rust

```rust
use rdil_ui::dynamic::{self, BuildLimits, BuildReport};

fn show(cx: &mut Cx, host: ItemId, text: &str) {
    dynamic::set_action("save", Some(std::rc::Rc::new(|node_id: &str| {   // the id of the node that ran it
        rdil_core::log::info("app", &format!("save from {node_id}"));
    })));

    let mut report = BuildReport::default();
    let tree = dynamic::build(text.as_bytes(), &mut report, None, &BuildLimits::default());
    if !report.ok() {
        rdil_core::log::warning("app", &report.summary());
    }
    if tree.is_some() {
        cx.tree.set_host_content(host, tree);
    }
}
```

`build()` (text or a parsed `json::Value`), `load_asset()`, `build_signed()` and
`fetch()` make a `Tree`; a `Tree` can also be made by hand -- `add("Column")`,
`set(node, "spacing", Value::real(8))`, `bind(node, "text", "{@count} new")`,
`repeat(node, "people", tmpl)`, `on(node, "clicked", "save")`. A Host's
`set_content()` shows it; `content()` is what it shows.

### Documents from the network

`Host { source: "https://..." }` and `rdil_ui::dynamic::fetch(url, done)` GET a
document through `rdil_net` and build it on the frame thread. A Host links the
network only when its `source` may be an address -- anything but a literal
path -- so an app whose documents are all assets carries no HTTP for them.

With a **trusted key** set, a network document builds only when it carries an
**Ed25519** signature of its exact bytes by that key -- in the response's
`X-Dil-Signature` header (base64), or else in `<url>.sig` beside it (raw or
base64), which static hosting can serve. With no key set, any document builds;
the limits and placeholders hold either way.

```rust
fn trust() {
    // What `openssl pkey -in key.pem -pubout` prints; base64 or hex of the 32 bytes works too.
    rdil_dyn::sign::set_trusted_key(
        "-----BEGIN PUBLIC KEY-----\n\
         MCowBQYDK2VwAyEA11qYAYKxCrfVS/7TyWQHOg7hcvPapiMlrwIaaPcHURo=\n\
         -----END PUBLIC KEY-----\n",
    );
}
```

```sh
openssl genpkey -algorithm ed25519 -out key.pem                         # once; keep it off the app
openssl pkeyutl -sign -inkey key.pem -rawin -in home.json -out home.json.sig
```

DIL's `tools/dil-v12/sign-doc.py` does the same with Python's `cryptography`. The
verifier is RFC 8032's, in `crates/rdil-dyn/src/sign.rs` (SHA-512 and Ed25519, verify only,
the arithmetic TweetNaCl's) and checked against RFC 8032's vectors; a verify
takes 2.3 ms on a desktop.

### The preview

`rdil-preview --layout home.json` puts a document into the screen's first `Host`
and shows it again each time the file is saved; `--layout-data data.json` fills
the store from an object (each member a key, each array a list) and reloads on
save too. The report goes to the preview's console.

### Editing a layout

```
.\tools\preview.ps1 -App samples\dashboard --edit-layout layouts\home.json --layout-data home.data.json
```

`--edit-layout` turns the preview into an editor for one document (made, as an
empty Column, when the file does not exist yet). The device shows the document,
built by the same `rdil_ui::dynamic` builder the app uses, with the app's own DYNAMIC
components, so what the editor shows is what the app would. The panel edits it:

- **The outline**: every node, depth first; a click selects one. Below it:
  delete, up, down, *into prev* (into the sibling before it, when that holds
  children) and *out* (to its parent's parent, after the parent).
- **The inspector**: the selected node's id and every property its kind has,
  the ones it sets first, typed from the same tables `rdilc --schema` writes
  (a size takes `120`, `fill`, `content` or `50% - 8`; an enum lists its names;
  a handler names an action). An empty field removes the property.
- **The palette**: every kind the app can build. A click adds one to the
  selection (or after it, when the selection holds nothing); pressed and dragged
  onto the canvas, it drops into the container under the pointer.
- **Store data**: the keys `@key` and `{@key}` read, as JSON, written back to
  `--layout-data`'s file on save.
- **Actions**: what the document's handlers named, once *try it* lets taps
  through to it.
- **Problems**: what the builder reported, each with its path
  (`children[0].color: '#zz' is not a colour`), after every edit.
- **Undo, redo, save, sign.** Save writes the document with its keys in reading
  order (type, id, properties, handlers, children). *Sign* saves, signs the bytes
  with an Ed25519 private key file (the PEM `openssl genpkey -algorithm ed25519`
  writes), writes `<file>.sig`, and prints the public key for
  `rdil_ui::dynamic::set_trusted_key()`. The signature is the one openssl makes.

On the canvas, a click selects the node under the pointer, the square handle at
the selection's corner resizes it (width and height in dp), and a node dragged
onto another container moves into it. *Try it* gives the mouse back to the
document, to press its buttons and watch its actions.

`--edit-do "select 1; set text=Hi; add Rectangle; click 105,822; drag x0,y0,x1,y1;
drop Text@300,600; undo; save; sign key.pem"` runs the editor's commands one a
frame, with canvas coordinates in device pixels as `--tap` takes them: what
DIL's `tests/tooling-format-lint/editor-check.ps1` drives it with. The editor is only there
for an app that says DYNAMIC; any other preview says so.

### What it costs

Measured on the dashboard sample (`libmain.so`, arm64, `-Oz`, LTO):
`rdil_ui::dynamic` 39 KB (the tree, store and repeats 23 KB, the document builder 12 KB,
the signature check 4 KB), `Host` 2 KB, the primitives' property tables 21 KB,
2.3 KB for each component named after `dynamic`, and `rdil_json` (21 KB) when
nothing else brought it in. `rdil_net` comes only with a network `source` or
`fetch()`. A 1,000-node document builds in **3.6 ms on the test phone**
(3.6 µs a node) and 1.5 ms on a desktop; 1,000 rows of a repeat are shown and
laid out in under 1 ms there (DIL's measurements). `tests/runtime-dyn`
(`cargo test -p rdil-test-runtime-dyn`) is the suite (registry, documents, limits, the
store, repeats, Ed25519, fetch, Host; DIL's fuzzer over malformed documents is not ported);
`samples/dashboard` is the sample and the device check.

**Not in a document (on purpose).** Expressions or any logic, a nested Host,
`Request` and `Query` elements, anchors (a node cannot name another), and on a
component only the properties it declares itself (no `width` or `Layout.*` on
a `StatTile` -- give the component those as properties of its own).

## Data: SQL, ZIP and XML

Three more Rust modules for an app that keeps and reads data of its own. Like
`rdil_net` and `rdil_json` each is its own translation unit, and an app that
names none of them links none of them.

### rdil_sql

`rdil_sql` (`crates/rdil-sql/`) is SQLite in a small Rust wrapper: a connection,
prepared statements, transactions, and errors as values -- nothing throws.

```rust
fn save(path: &str, id: i64, title: &str) -> bool {
    let mut db = rdil_sql::Database::new();
    if !db.open(path, rdil_sql::Options::default()) {
        return false;                              // db.error() says why
    }
    db.exec("CREATE TABLE IF NOT EXISTS book(id INTEGER PRIMARY KEY, title TEXT NOT NULL)");

    let mut put = db.prepare(
        "INSERT INTO book(id, title) VALUES(?1, ?2) \
         ON CONFLICT(id) DO UPDATE SET title = excluded.title",
    );
    put.bind_int(1, id);
    put.bind_text(2, title);
    if !put.exec() {
        return false;
    }

    let mut all = db.prepare("SELECT id, title FROM book WHERE id > :min");
    all.bind_int_named(":min", 0);
    while all.step() {
        let _ = (all.int64(0), all.string(1));     // copies: they outlive the next step()
    }
    !all.failed()
}
```

A `Statement` that did not prepare is inert -- every call on it fails and reads
give zeros -- so a chain of calls can check once at the end. `Transaction` rolls
back unless `commit()` was reached; `begin()` inside a transaction is a
savepoint, so they nest; `user_version()` keeps a schema version in the file's
header, committed with the transaction that sets it.

`open()` turns on what an app wants and SQLite leaves off: **write-ahead
logging** with `synchronous=NORMAL` (a reader on one connection does not wait
for a writer on another, and a commit is not an `fsync` of the world), **foreign
keys**, and a five-second **busy timeout**; `Options` changes any of them. The
way to use threads is **a connection per thread**, opened on the thread that
uses it; a `Database` is not to be shared without the caller's own lock.

On the test phone 10 000 rows in one transaction take about 87 ms.

**What it costs.** SQLite is the size of a small application, so it is opt-in,
by a keyword rather than by including a header:

```toml
# Cargo.toml: the preview gets it too
[features]
default = ["sql"]
sql = ["rdil/sql"]

[dependencies]
rdil-sql = "1"
```

Without `sql`, none of SQLite is built or linked and its source is not even
downloaded; the demo, notes, fetch and icons samples have **0** SQLite or
`rdil_sql` symbols in them. With it, about **470 KB** of arm64 code is added: `samples/sql`
is 1,030,984 bytes stripped and a 577,753-byte APK, against 477,712 and 229,593
for `samples/blank`. It is compiled `-Oz` with what an app rarely uses left
out -- UTF-16, extension loading, shared cache, tracing, the authorizer,
incremental blobs, `EXPLAIN`, the deprecated API, and SQL's own **`json_*()`**
functions (`rdil_json` does that in Rust). DIL's `dil/sql/sqlite_defines.txt` is that
list, one `-D` a line with a comment on each group, and putting one back is
deleting its line: an app that queries into JSON columns deletes
`SQLITE_OMIT_JSON` and pays about 34 KB more.

**Where SQLite comes from.** The amalgamation (3.51.2) is vendored in
`third_party/sqlite` (and 3.22.0, Android 9's, in `third_party/sqlite-3.22.0`), and
`crates/rdil-sqlite`'s build script compiles it with the options in
`sqlite_defines.txt`. `samples/sql` is the worked example.

**Backup and restore.** `Database::backup_to(dest_path)` copies the whole
database to a fresh file through SQLite's own online backup API
(`sqlite3_backup_*`), not a raw file copy -- correct whatever the journal mode,
since it never reads a WAL file's pages out from under a checkpoint the way
copying the bytes directly could, and the file it writes is one ordinary
file with no `-wal`/`-shm` companions to lose. The free function
`is_sqlite_file(path)` checks the 16-byte `"SQLite format 3\0"` header with
nothing else opened, cheap enough to run on a picked file before trusting it:

```rust
if !rdil_sql::is_sqlite_file(&picked_path) {
    return fail("That file is not a database backup.");
}
db.close();                                    // let go of the live file first
// ... copy the current file aside for a rollback, copy picked_path over it ...
db.open(&path, rdil_sql::Options::default());  // reopen at the same path
```

An app's own restore still has to say whether the file is really *its*
database (SQLite's header alone matches any SQLite file, including some other
app's) -- a query for a table only this app's schema has, run against the
picked file opened read-only on the side.

### Android's own SQLite: `sqlite_system`

Every Android phone has SQLite already; the NDK just does not let native code
at it. An Android app can opt into the phone's engine instead of carrying its
own, through `android.database.sqlite` and JNI:

```toml
# Cargo.toml: instead of `sql`
[features]
default = ["sqlite_system"]
sqlite_system = ["rdil/sqlite_system"]
```

The `rdil_sql` API and every compiled `.qry` stay the same; `crates/rdil-sql/src/system.rs`
and its Java half, `crates/rdil-sql/java/dil/DilSql.java` (a dex of its own, carried in
`libmain.so` only by an app that asks), stand in for the amalgamation. Desktop
builds ignore the feature and keep the bundled engine.

**What it saves, what it costs.** On the same app (an app, built both ways)
the APK is **331,776 bytes smaller** (5,380,886 -> 5,049,110) and `libmain.so`
521,120 bytes smaller. It is slower: on the test phone (Android 14) 10 000
inserts in one transaction take about 90 ms against 12 ms bundled, a 10 000-row
scan 22 ms against 5, a point lookup about 31 us against 3 -- Android's own
per-statement machinery (a cursor, a window, its connection bookkeeping), not
SQLite. An app that keeps a settings table and a few hundred rows will not see
it; one that queries in tight loops should stay bundled.

**Android 9 is the floor**, and its SQLite is **3.22**. A minSdk below 28 is a
configure error. Everything that checks SQL holds such an app to 3.22: `rdilc`
checks its `.qry` files against a pinned official 3.22.0 built with Android 9's
own options (DIL's `dil/sql/sqlite322_defines.txt`; `rdilc --sqlite android`), and its
**preview runs on that 3.22.0** too, so a hand-written `rdil_sql` string the phone
would refuse fails on the desktop first. Not in 3.22: upsert (3.24), window
functions and `RENAME COLUMN` (3.25), `VACUUM INTO` (3.27), `iif()` (3.32),
`UPDATE ... FROM` (3.33), `RETURNING` and `DROP COLUMN` (3.35), JSON functions.
A `DROP COLUMN` migration is written as the classic table rebuild instead.

**Upserts are rewritten.** A generated upsert (`kind: upsert`) and a hand-written
one in a `.qry` (`INSERT INTO t (cols) VALUES (one row) ON CONFLICT (target)
DO NOTHING | DO UPDATE SET c = ..., ...`) become what 3.22 can run: an `UPDATE`
on the target first and the `INSERT` only when it changed no row, in one
savepoint, or for `DO NOTHING` an `INSERT ... SELECT ... WHERE NOT EXISTS`;
`excluded.c` is the value the `INSERT` gives `c`. rdilc checks the target is the
key or a unique index, as `ON CONFLICT` would. What has no faithful rewrite is a
build error that says why: several `VALUES` rows, `INSERT ... SELECT`, no
target, `DO UPDATE ... WHERE`, a `{bind}` after `ON CONFLICT`, a `{{ }}` hole.
An upsert written as a Rust string to `rdil_sql` is not seen by rdilc: it fails
on Android 9 and 10 (and in the preview) until it is rewritten by hand.

**What else differs.**
- `Database::native()` does not exist -- there is no `sqlite3*`.
- A `.qry` Database cannot declare a `function` or `collation`: Android takes no
  C callbacks into its engine (a build error).
- `interrupt()` (and so `qry` cancel) stops a statement that reads rows; one that
  writes runs to its end.
- Rows come a window at a time; a query of many windows run outside a
  transaction is re-run for each, so writes from another connection in between
  can show. Wrap a long read that must be consistent in a transaction.
- `busy_timeout_ms` is set with `PRAGMA busy_timeout` (Android's own is 2.5 s).
- `backup_to()` is `VACUUM INTO` where the phone has it (Android 11+); before
  that, the file is copied with the write lock held and the log checkpointed empty.
- Each `Database` is one SQLite connection, as on the bundled engine (Android
  would pool several for a WAL file from Android 13 on; rdil keeps it to one, so
  a `PRAGMA`, a temp table and the counters stay with the statements after them).

The suites are in `tests/qry-sqlite-system`: `sqlsys-conformance-dtest.ps1`
(`rdil_sql` on 3.51 and 3.22), `qry-322-dtest.ps1` (the `.qry` suites and the
upsert rewrite on 3.22, `-Bundled` for the reference), `sqlsys-dilc-errors.ps1`,
and `devtest-run.ps1`, which runs them on a phone over Android's engine.

### Declared queries: `.qry`

A `.qry` file declares an app's SQL the way a `.req` declares its requests: `rdilc` reads
it, builds the schema in its own copy of SQLite, prepares every statement against it, and
writes a Rust class per query. A misspelled column, a wrong table or a wrong parameter
count is a compile error with the file and line; the phone keeps no SQL parser beyond
SQLite itself. `tests/qry-core/qry_test.qry`, `qry_map.qry`, `qry_gen.qry` and
`qry_g2.qry` are the language's own tests. Every converted app keeps its SQL in one now:
`deck.qry`, an app's `an app's files` (about 75 statements, from three-way
joins to the sync scan), an app's `an app's files`, the skeleton's `src/skeleton.qry`
and an app' `src/store.qry`. The full language reference is in `docs/qry/` (thirteen
chapters, the grammar, and a one-page `docs/qry/QUICK_REFERENCE.md`).

```rust
// build.rs (with the `sql` feature)
rdilc::build::app(&["ui/main.dil"], &rdilc::build::Options { queries: vec!["deck.qry".into()], ..Default::default() });
```

An app that names no `.qry` links none of the runtime (`llvm-nm`: 0 `rdil_sql::qry`
symbols in `samples/sql`). Several files may be given; each sees the others'
`Database` blocks, and ids and enums must not collide.

```qry
native {                                   // Rust the generated module needs, copied out as it is
use crate::app::Asset;
}

Database {                                 // the schema: migrations, run in order
    id: deck
    Migration { version: 1; sql: "CREATE TABLE IF NOT EXISTS setting(name TEXT PRIMARY KEY, value TEXT)" }
}

Settings {                                 // a group: a Rust module, and defaults for its queries
    table: "setting"

    SaveSetting {                          // a struct; its id (saveSetting) is inferred from the name
        property string name               // required
        property string value: null        // optional: NULL when unset
        require name != "" "a setting needs a name"
        query: "REPLACE INTO {{table}}(name, value) VALUES ({name}, {value})"
    }

    AllSettings {
        query: "SELECT name, value FROM {{table}}"
        map value -> value on null ""      // rows are a struct rdilc writes; a NULL reads as ""
        returns: list
    }
}
```

```rust
use crate::qry;

let mut db = rdil_sql::Database::new();                  // the app opens the file ...
db.open(&path, rdil_sql::Options::default());
qry::deck::migrate(&mut db);                             // ... and runs the migrations it lacks

let saved = qry::Settings::SaveSetting::new().set_name("theme").set_value("dark").run(&mut db);
if !saved.success {
    log(&saved.summary());                               // Failure::Require, Constraint, Sql ...
}

for row in qry::Settings::AllSettings::new().run(&mut db).rows {
    show(&row.name, &row.value);
}
```

Every query answers with an `Outcome` (`success`, `failure`, `message`, `changes`,
`last_rowid`, `elapsed_us`, `summary()`) plus its payload — `rows`, `row`, `scalar` or
`exists`, as `returns:` says. Nothing throws.

**`{x}` binds; `{{ }}` writes text.** In a query's SQL, `{x}` is a parameter mark: the value
is bound, never spliced, so it cannot change the statement. `{{ }}` writes text into the
statement — `{{table}}`, an enum's names, a conditional clause
`{{ tag != null ? 'WHERE tag = {tag}' : '' }}` — and only expressions whose every value is
known at build time are checked (every combination is prepared, up to 64); a hole that
takes free text makes the query *unchecked*, with a warning. `property list<int> ids` in
`IN ({ids})` is one mark per element, and an empty list writes `IN ()`, which SQLite reads
as "no row" (`NOT IN ()` as "every row"). In a `.dil` the same braces mean something else — a string's `{x}` is an
interpolation, never SQL — which is why SQL is only ever written in the `.qry`.

**Schema.** `Migration { version: n; sql: "..." }` blocks run in order, each in its own
transaction with foreign keys off around it and the version bumped inside it; one that leaves
a foreign-key violation behind is rolled back. The version lives in `PRAGMA user_version`, or
in a table of the Database's own with `versions: table "dil_schema"` for a file it shares.
Migrations can say `IF NOT EXISTS`, so a file an older build of the app made still opens.
A `table` block describes one that already exists (`column int id key`, `column string bio
null`, `default`, `readonly`), with a `source: "x.db"` to compare against; `check_schema()`
compares descriptions with the real file at run time. `unchecked` and `force` silence what
rdilc cannot know.

**Rows.** `entity: native "app::Post"` reads rows into the app's class through `set_x()`,
else `setX()` (`user_id` → `setUserId`, so a camelCase camelCase-style class needs no `map` line),
else the public field; a write reads `x()`, the lowerCamel `userId()`, `isX()`/`getX()` or
the field (two setters or two getters for one member is a Rust error).
`entity: native "app::Post" boxed` gives `std::unique_ptr` rows (and `instances:`). Without
an entity rdilc writes a struct from the columns (`Option<T>` for a column that may be
NULL; an expression with no name takes `AS "n:int"`). `map natural` (the default) pairs a
column with the member of its name, `map natural camel` with its camelCase
(`user_id` → `userId`), and `map col -> member [on null <value>] [via "app::Codec"]` says the
rest; `on null` is symmetric on a write. Members are set natural pairings first, by column,
then the explicit lines as written. `returns:` is `list` (the default for a select), `one`,
`exists`, `changes`, `none`, `scalar int|real|string|bool`, or values for Rust only:
`list T[?]` (`Vec<T> values`, the first column) and `map K -> V[?]` (`BTreeMap`, the
first two). A `*` in the select list maps by column name.

**Statements rdilc writes.** `kind: select|insert|update|upsert|delete` with `where "…" [when
cond]`, `set "…"`, `order:`, `limit:`, `offset:`, `where all` and `conflict:` writes the SQL
around them. An insert, upsert, update or delete can take its members from an object:
`instance: post` gives `run(db, post)` (the key a database made is written back into it),
`instances: posts` runs a `Vec` in one transaction, all or nothing. Columns the
database fills (`default`, the rowid alias) are left out while the member holds its default.

**Threads.** With no `connection:` the app hands `run(db)` a connection and keeps it to one
thread. `connection: per_thread` makes the layer own them: `qry::deck::open(path)` once,
then every thread that runs a query has a connection of its own. `run_async(done)` runs on
one worker per file and calls `done` on the frame thread; `into model "app::rows()" key "id"`
merges rows into a `rdil_ui::model::VecModel`; and a `.dil` screen runs any of them with the `Query`
element:

```dil fragment
Query {
    id: save
    query: "saveSetting"
    name: "theme"
    onFinished: { status = "saved {save.changes} row(s)" }
    onFailed:   { status = "{save.failure}: {save.message}" }
}
Button { text: "Save"; onClicked: { save.run() } }
```

Properties polled each frame: `busy success failure` (a `QryFailure`) `code message changes
lastRowid rowCount elapsed`; `result.value` / `result.found` / `result.exists`, and a member
of a one-row struct rdilc wrote. `cancel()` interrupts a running statement.

**An instance with clauses of its own.** `instance:` sits beside `where`, `set`, `order:`
and `limit:`, and their SQL reads the object's members as `{row.member}`; an update or delete
with an instance and no `where` finds its row by the key. `instances: notes as note` names
the row the clauses read. A select can take an instance too (rows like it), into a model or
not, and `returning "id, created"` gives an insert, update or delete the rows it wrote, as a
`returns: one` or `list`:

```qry fragment
StarOwners { kind: update  instance: note  set "stars = stars + 1"  where "owner = {note.owner}" }
DropOldest { kind: delete  instances: notes as note  where "owner = {note.owner}"  order: "id"  limit: 1 }
AddReturning { kind: insert  instance: note  returning "id, created"  returns: one }
```

rdilc warns when a generated insert leaves out a `NOT NULL` column that has no default (the
member was not mapped): SQLite would refuse every row at run time.

**A connection handed in.** A Database with no `connection:` can be given the app's own
connection once, so that a `Query` element in a `.dil` (which has no `db` to pass) runs on
it: `qry::deck::use(db)` after opening it, `qry::deck::unuse()` before closing it. A `Query`
run while none is handed in fails `NotOpen`. The registry runs by id as well:
`rdil_sql::qry::run_async(db, "countOwner", params, done)` on the file's worker, and
`run_async("id", params, done)` for a `per_thread` database. A `Query` element's properties
can be an enum (written by its name) or a `list<int|real|string>`.

**A file an older app made**. The migrations can be the schema's real
history, every step of it checked: rdilc replays them in order, each against the schema as it
stood then, so a step may name a column the final schema no longer has. Three pieces make
that work for a file another program wrote:

- `versions: table "schema_version" column "version"` counts in the app's own table: the
  version is its `MAX`, 0 while the table is missing, and a step's bump leaves one row (a
  `DELETE` and an `INSERT`, the other columns taking their defaults), as an app that reads it
  with `LIMIT 1` and stamps it with `UPDATE` kept it. When no migration made the table, the
  bump makes a bare `t(version INTEGER PRIMARY KEY)`.
- `ensure column t.c "decl"` in a Migration adds the column only when `PRAGMA table_info`
  lacks it: for the columns an older app added with no version of their own. The ensures run
  before the migration's `sql:` (which may then be left out). rdilc tries each on a table with
  a row in it, since SQLite refuses some only then (`NOT NULL` with no default, a default like
  `CURRENT_TIMESTAMP`).
- `Baseline { version: n; sql: "..." }` is what an empty file runs instead of the migrations
  up to `n` (any later ones follow it); the file is stamped `n`. rdilc proves that a fresh file
  (the Baseline, then the later migrations) and an old one (the whole chain) end the same:
  tables, columns (type, default, `NOT NULL`, primary key), `AUTOINCREMENT`, foreign keys,
  `UNIQUE` constraints, indexes (columns, `DESC`, collation, partial `WHERE`), views and
  triggers. Column order is not compared, but a table whose two orders differ takes no `*`
  and no `INSERT` without a column list. What only old files have is listed —
  `allow extra column t.c`, `allow extra index n`, `allow extra table t` — and every other
  difference is an error. Every query is prepared on both schemas.

```qry fragment
Database {
    id: an app
    versions: table "schema_version" column "version"
    Migration { version: 1; sql: "CREATE TABLE IF NOT EXISTS profile(id INTEGER PRIMARY KEY);
                                  CREATE TABLE IF NOT EXISTS profile_version(id INTEGER PRIMARY KEY,
                                      profile_id INTEGER, type TEXT)" }
    Migration {
        version: 2
        ensure column profile.type "TEXT"
        sql: "UPDATE profile SET type = (SELECT type FROM profile_version
                                         WHERE profile_id = profile.id LIMIT 1);
              UPDATE profile_version SET type = NULL"
    }
    Baseline {
        version: 2
        sql: "CREATE TABLE profile(id INTEGER PRIMARY KEY, type TEXT);
              CREATE TABLE profile_version(id INTEGER PRIMARY KEY, profile_id INTEGER)"
        allow extra column profile_version.type    // SQLite 3.22 cannot drop it
    }
}
```

An app's and another app's `.qry` hold their original apps' whole histories this way; their Rust
calls `migrate()` and nothing else.

**Debugging.** `rdilc x.qry --dump-qry` prints the resolved file: each query's checked
variants, the bind types rdilc decided, and how each column is read.

### rdil_zip

`rdil_zip` (`crates/rdil-zip/`) is a read-only ZIP reader: an EPUB, a bundle, any
archive that arrives as a file or as bytes. Opening reads the central directory
and nothing else; a member is read, and inflated, only when asked for.

```rust
fn total_size(path: &str, container: &mut Vec<u8>) -> u64 {
    let mut zip = rdil_zip::Archive::new();
    if !zip.open(path) {
        return 0;                                  // zip.error(): "the file cannot be opened", ...
    }
    zip.read_named("META-INF/container.xml", container, 1 << 20); // inflated and checked against its CRC-32
    zip.entries().iter().filter(|e| !e.is_dir).map(|e| e.size).sum()
}
```

Members are stored or deflated -- with the same `inflate` that is under the PNG
decoder, so an app that has both has it once -- and their sizes and CRC-32 are
checked. ZIP64 and archives with something prepended are understood. Encrypted
members and the rarer methods (bzip2, LZMA, deflate64) are refused by name
rather than read wrongly. An archive is untrusted: the directory is
bounds-checked, a declared size is never believed past what its deflate stream
can hold, and `read()` takes a `max_size` so a hostile member cannot ask for the
address space. `open_memory()` reads bytes the caller holds, without a copy.
An `Archive` is not thread-safe -- it shares one file position -- so open one
per thread.

Checked on 98 real EPUBs: every member's name, size and CRC-32 against Python's
`zipfile`, 18,026 members, no difference.

### rdil_zip::Writer

`rdil_zip::Writer` (`crates/rdil-zip/src/writer.rs`) writes an archive. It covers
what a zip writer does: a backup, a bundle to share.

```rust
use rdil_zip::{Method, Writer};

fn backup(zip_path: &str, db_path: &str, notes: &[u8]) -> bool {
    let mut zip = Writer::new();
    if !zip.open(zip_path, false) {
        return false;                              // zip.error(): "the file cannot be created", ...
    }
    zip.add_file("an app's file", db_path, Method::Auto, 6);  // read whole, deflated if that makes it smaller
    zip.add("notes.txt", notes, Method::Store, 0);
    zip.add_dir("pictures");
    zip.close()                                    // the central directory; false if anything failed
}
```

- **Members are given whole**, as bytes or as a file read in full. The
  CRC-32 and both sizes are known before the member's local header, so no
  data descriptors follow the data.
- **`Method::Auto`** deflates with rdil's own
  deflater (`crates/rdil-ui/`), and store the member instead when
  deflating does not make it smaller.
- **Names** use `/` (a backslash becomes one). A name with non-ASCII
  characters is marked UTF-8.
- **ZIP64 records** are written only where a size, an offset or the member
  count does not fit the classic fields. `open(path, true)` forces them
  everywhere, for a test.
- **Errors:** nothing throws. A call that fails returns false, `error()`
  says why, and `close()` reports whether the whole archive was written.
- **Linking:** it is its own translation unit and uses the reader's
  `crc32()`.

DIL's `tests/media-zip/zipwrite-test.ps1` checks the writer with rdil's reader and with
Python's `zipfile`:

- plain archives;
- forced ZIP64;
- 70000 members, which needs the ZIP64 end record;
- every member's bytes, method and CRC;
- UTF-8 names, directories, and the error paths.

### rdil_xml

`rdil_xml` (`crates/rdil-xml/`) is a non-validating pull parser for the
documents an app reads rather than the ones it lays out -- a package file, a
table of contents, a feed. Its shape is a stream reader's, so code written
against that ports across line by line:

```rust
use rdil_xml::{Reader, Token};

fn root_file(container_xml: &[u8]) -> String {
    let mut xml = Reader::new(container_xml);
    while !xml.at_end() {
        if xml.read_next() != Token::StartElement {
            continue;
        }
        if xml.name() == "rootfile" {
            return xml.attribute("full-path").to_string();
        }
    }
    String::new()                                  // xml.has_error() -> xml.error()
}
```

It reads elements, attributes, text, CDATA, comments and processing
instructions; the predefined entities, numeric references and the general
entities a DOCTYPE's internal subset declares; namespaces (`name()` is the local
name, `prefix()` and `namespace_uri()` beside it, `xmlns` declarations are not
attributes); and UTF-8, UTF-16 with a BOM, and a declared ISO-8859-1 or
windows-1252, all delivered as UTF-8. It does not validate, obey a DTD or fetch
anything. Malformed input ends the parse this way -- the token is
`Invalid`, `error()` says what and at which line and column -- and everything
read before that stays valid, which lets a reader use a book whose last tag is
broken. The views it hands out point into the input, which is borrowed, and last
until the next `read_next()`. Nesting is capped at 1024, entity expansion at
8 MB a token: a document is untrusted too.

Checked against expat on the same 98 EPUBs: the token stream of 5,946 documents
hashes identically, 0 differences.

### rdil_doc and DocumentPage

`rdil_doc` (`crates/rdil-doc/`) is an HTML chapter, laid out and paginated. It
reads the markup as the HTML standard does (WHATWG tree construction; `<x/>`
closes `x` in XHTML), styles it as CSS does (inline `<style>` and `style=""`
only, `<link>` and `@import` are ignored) and lays out blocks, lists and tables
after CSS 2.1, breaking pages after CSS Fragmentation (`widows` and `orphans`
are 2). `DocumentPage` is the element built on it -- an EPUB reader's page:

```dil fragment
property string tappedLink: ""

DocumentPage {
    id: reader
    anchors.fill: parent
    text: chapterHtml           // the chapter's HTML, as bytes
    font.pixelSize: 16
    margin: 20
    lineHeight: 1.15
    paged: true                 // false: one flowing column instead
    currentPage: 0

    TapHandler {
        // linkAt/imageAt are methods, not signals: an app calls them from
        // wherever it already has a tap's position.
        onTapped: { tappedLink = reader.linkAt(0, 0) }
    }
}
```

Every length is in dp, like the rest of a screen; a page holds the same amount
of text at any density. Unpaged, `DocumentPage` reports the whole document's
height as its implicit height -- put it in a `Flickable` or a `ScrollView`'s
`contentItem` and it scrolls like any other tall content. Paged, it shows one
page at its own size and `currentPage` picks which; `pageCount`,
`documentHeight` and `title` read back what the layout came to.  `linkAt(x, y)`,
`imageAt(x, y)` and `anchorAt(name)` are item-local px, as a handler's own
coordinates are. Pictures come from the app: `set_pictures()` takes a
`rdil_doc::Pictures` (a `size` and a `draw` callback, typically backed by an
EPUB's `rdil_zip`); left unset, every picture draws as a light placeholder box
rather than nothing.

**Pictures by source.** A `Pictures` may say where rdil's own picture cache
finds a picture instead of drawing it: `source(href)` returns an `Image`
source -- `"image://bookart/<book>/<member>"` for a provider the app
registered with `add_image_bytes_provider` -- and rdil decodes it on a worker,
at the size it is drawn, under the same budget as every other picture found
while running. Each `DocumentPage` holds the pictures its last paint drew and
lets the rest go, so turning a page releases the page before it. A `PageSource`
that draws pictures of its own reaches the same painter through
`rdil_doc::source_painter()`, which answers what became of the picture -- 1 drawn,
2 still loading, 3 not to be had -- so a figure that cannot be found can be
drawn as a stand-in box, as an app's reflowed PDF pages do.

**A whole book, not one chapter.** A book is a spine of chapters, and which
page is which is a fact about all of them; that layout belongs to the app,
which has the book open. So `DocumentPage` can draw pages someone else laid
out: an app implements `rdil_doc::PageSource` (`set_page_size`, `page_count`,
`draw_page`, `link_at`, `image_at` -- all lengths in dp, all called on the
frame thread), registers it under a name, and a screen names that:

```dil fragment
property string bookHandle: ""      // what add_page_source registered it under
property int bookPage: 0

DocumentPage {
    anchors.fill: parent
    source: bookHandle
    currentPage: bookPage
}
```

```rust
struct BookDocument { /* ... */ }
impl rdil_doc::PageSource for BookDocument { /* set_page_size, page_count, draw_page, ... */ }

let book: rdil_doc::PageSourceRef = Rc::new(RefCell::new(BookDocument { /* ... */ }));
rdil_doc::add_page_source("book", book);       // remove_page_source("book") before it goes
```

With a `source`, the element lays nothing out itself: it tells the source how
big its frame is -- which is what the source paginates to, when it likes --
and draws the page asked for; `text` and the typography are then the source's
business. It is what an app's reader is: one `DocumentPage` over a book of
chapters, in place of `image://bookpage/<handle>/<page>` provider.

Where it differs from a browser: `padding` counts only on lists and table cells;
a word wider than the column breaks between characters; CSS `line-height` is not
read (the element's `lineHeight` is over every block); pictures are kept within
the page; tables nested more than 24 deep are plain blocks. There is no
right-to-left or complex-script shaping, no kerning, no floats, no `position`
and no background images.

Character positions (UTF-16 units, as `flow.rs` counts them) are what a
reader saves to come back to, so they are part of the engine's contract:
DIL's `tests/snapshots` records them, with every line, over samples and book chapters,
and C++ and Rust give the same records. `samples/docpage` is a real chapter
shown through the element itself.

### Writing images: grab_to_file, PNG, JPEG and deflate

DIL's `dil::grab_to_file` is `grabToImage()` followed by `saveToFile()`:
an element, drawn off screen into an image file. rdil has not got it yet.

```rust
// Not in rdil yet: DIL's dil::grab_to_file(item, path, w, h, done), an element drawn off
// screen into an image file (owed; see Known limits). A test grabs an element's pixels
// with rdil_test's Screen::grab_of("#id").
```

In DIL, when the frame it was asked in ends, the element is laid out at the size it
was given, or at its own size, and painted into a draw list of its own at the
screen's density. A 1200 x 800 dp element on a 2.75x phone becomes a
3300 x 2200 picture. It is rendered to a framebuffer object, read back, and
the element's frame is put back as it was. A hidden element is drawn all the
same, since an exporter nobody sees is the usual case. Encoding and writing
run on a worker thread, and `done(ok)` comes back on the frame thread. The
file's extension picks the format. A native element exposes it as a function,
so the `.dil` calls `drawer.saveToImage(path)` and gets `onImageSaved`.

The encoders are rdil's own and are the writing half of the PNG and JPEG
decoders, in `crates/rdil-image/src/encode.rs` (`encode_png`, `encode_jpeg`,
`write_image_file`):

- `encode_png(rgba, w, h, level)`: RGBA with alpha kept. Each row gets
  whichever filter gives the smallest sum of absolute differences, as libpng
  does by default.
- `encode_jpeg(rgba, w, h, quality)`: baseline, 4:2:0 JFIF, with the Annex K
  tables scaled as the IJG library scales them. A JPEG has no alpha, so alpha
  is flattened over white.
- `write_image_file(path, ...)`: encodes by the file's extension and writes
  the file.

QR codes have an encoder beside them, `crates/rdil-qr/` (the facade's `qr` feature):
`rdil::qr::encode_qr(text, level)` picks the smallest version (1 to 40) that holds the
text in byte mode at the error-correction level asked (raised while it still
fits; `None` when no version holds it), with Reed-Solomon and the mask the standard's
penalty rules prefer, and `QrCode::to_rgba(scale, QUIET_ZONE)` draws it black on white with
a quiet zone, ready for an image provider. Encoding only; its codes are DIL's, module for
module, which zxing-cpp's reader checked (`tests/media-encode`).

Under them is `crates/rdil-image/src/deflate.rs` (the counterpart of
the `inflate` that `rdil_zip` and the PNG decoder use):

- LZ77 over a 32 KB window, with lazy matching.
- A dynamic, length-limited Huffman code per block.
- A block that would not shrink is stored instead.
- `compress()` gives raw deflate, what a zip entry holds. `zlib_compress()`
  gives zlib framing, what a PNG's IDAT holds.

Each of these is its own translation unit, so an app that grabs nothing and
writes no image links none of them.

### Writing and reading WAV: rdil_wav

`crates/rdil-ui/`, beside the image encoders above: a
WAV writer and reader, PCM16/PCM24/PCM32F, interleaved, little-endian. No other
codec -- an app that has ADPCM or another compressed format to put in a WAV
decodes it to PCM itself (an app's own `LoopWav::decode`, next to the firmware's
IMA-ADPCM tables, is not a generic feature) and hands the samples to this.

```rust
fn save_take(stereo_frames: &[i16], path: &str) -> bool {
    let bytes: Vec<u8> = stereo_frames.iter().flat_map(|s| s.to_le_bytes()).collect();
    rdil_wav::write_wav_file(path, &bytes, stereo_frames.len() / 2, 2, 48000, rdil_wav::Format::Pcm16)
}
```

`WavWriter` is the streaming primitive underneath: `open()` writes a
placeholder header, `write()` appends interleaved sample bytes any number of
times (a chunked download can push each window straight to disk instead of
holding the whole take in memory), `close()` seeks back and patches the RIFF
and `data` chunk sizes now that the total is known. `encode_wav()` (into
memory) and `write_wav_file()` (straight to a file) are `open()` + one
`write()` + `close()`, for a caller already holding the whole buffer.

The reader walks the RIFF chunks (skipping anything that is not `fmt `/`data`,
as a real recorder's `LIST`/`JUNK`/`fact` chunks are), recognises PCM and IEEE
float, and answers `!ok` on anything else: `read_wav_info`/`read_wav_info_file`
for just the header, `read_wav_pcm`/`read_wav_pcm_file` for the `data` chunk's
bytes as stored, no format conversion.

Its own translation unit, so an app that never touches audio links none of it.

To play or record sound rather than write it, see [Audio](#audio): `rdil_audio`
reads WAV (and MP3, Ogg Vorbis and FLAC) itself.

DIL's `tests/media-encode/encode-test.ps1` checks them in two ways. First, 53
round trips through rdil's own decoders. Second, `second-opinion.py` checks
the output with Python's zlib and PIL, which share no code with rdil.

### Keeping data secret: rdil_crypto and rdil_secret

Two Rust modules for data an app must not leave readable, each its own
translation units in `dil_support`, so an app that names neither links none of
them. They answer different questions:

| | for | key held by |
| --- | --- | --- |
| `rdil_secret` (`crates/rdil-ui/`) | a token or password the app itself needs again, on this device | the platform: AndroidKeyStore, DPAPI, the Keychain, the Secret Service |
| `rdil_crypto` (`crates/rdil-crypto/`) | the person's data, sealed under a passphrase, readable on any device that has it; random ids; hashes | the app, from a passphrase |

**`rdil_secret`** seals a small string under a key the platform keeps and
never hands out:

```rust
fn keep_token(token: &str) -> Option<Vec<u8>> {
    if !rdil_secret::available() {
        return None;                                    // no keystore here: ask again next run
    }
    rdil_secret::seal("api-token", token.as_bytes())    // safe to write anywhere
}

fn read_token(stored: &[u8]) -> String {
    match rdil_secret::open("api-token", stored) {
        Some(t) => String::from_utf8_lossy(&t).into_owned(),
        None => String::new(),                          // the key is gone: sign in again
    }
}
```

| platform | how |
| --- | --- |
| Android | AES-256-GCM under a key made inside AndroidKeyStore, one per `key_name`, hardware-backed where the phone has it; API 23+, through `dil.DilSecret` in the dex every app's `libmain.so` carries (an app built with no JDK gets the stub, and `available()` is false). Works with no activity: a job or a foreground service |
| Windows | DPAPI (`CryptProtectData`), bound to the signed-in user, with `key_name` as extra entropy |
| macOS | a Keychain generic password under the bundle id; the sealed blob is only its name |
| Linux | the desktop's Secret Service, over D-Bus |
| elsewhere | `available()` is false |

What a blob survives is the platform's rule: on Android an uninstall, "clear
data" or a keystore reset destroys the key, and every blob sealed under it then
fails to open. An app treats a failed `open()` as "ask the person again",
never as corruption. Each call is a few JNI calls and a keystore round trip on
Android, so seal when the value changes, not on every use. Any thread.

**`rdil_crypto`** is the handful of primitives an app needs to keep data of its
own encrypted, in portable Rust -- no platform crypto library, so a blob sealed
on one platform opens byte for byte on any other:

| | |
| --- | --- |
| `random_bytes(n)`, `random_bytes(out, n)` | the OS generator: `BCryptGenRandom`, `getrandom`/`arc4random_buf`, `/dev/urandom`; empty / false only when the platform refused |
| `sha256(data)`, `hmac_sha256(key, data)` | FIPS 180-4, RFC 2104; 32 bytes |
| `blake2b(data, out_len, key)` | RFC 7693, 1..64 bytes out, keyed when `key` is not empty (up to 64 bytes) |
| `argon2id(password, salt, params, out_len, secret, ad)` | RFC 9106 (version 0x13); `Argon2Params` defaults to t=3, 64 MiB, one lane. Empty on invalid parameters (salt under 8 bytes, memory under 8 KiB per lane) or when the memory could not be had |
| `aes256gcm_seal(key, nonce, aad, plain, sealed)`, `aes256gcm_open(key, nonce, aad, sealed, plain)` | NIST SP 800-38D: a 32-byte key (`kAesKeySize`), a 12-byte nonce (`kGcmNonceSize`), the 16-byte tag (`kGcmTagSize`) appended to the ciphertext. `open` is false, and leaves `plain` alone, when the key, nonce, AAD or data is not what sealed it |
| `base64url_encode/decode`, `base64_encode/decode` | RFC 4648 section 5 without padding; standard base64 with padding, whose decoder skips the `\n`/`\r` GitHub's blob API inserts |
| `wipe(p, n)`, `wipe(s)`, `equal(a, b, n)` | zeroing the compiler may not remove; a comparison whose time depends only on the length |
| `aes_hardware()`, `aes_force_software(on)` | whether AES runs on the CPU's instructions here; tests only: force the software path |

A passphrase becomes a key with Argon2id over a random salt kept beside the
data; each seal takes a fresh random nonce, stored with what it sealed:

```rust
use rdil_crypto as c;

// salt: 16 random bytes made once and stored in the clear beside the data.
fn seal_with_passphrase(passphrase: &str, salt: &[u8], plain: &[u8]) -> Option<Vec<u8>> {
    let mut key = c::argon2id(passphrase.as_bytes(), salt, &c::Argon2Params::default(), c::KEY_SIZE, b"", b"");
    let nonce = c::random_bytes(c::GCM_NONCE_SIZE);
    let sealed = if key.is_empty() || nonce.is_empty() { None } else { c::aes256gcm_seal(&key, &nonce, b"notes-v1", plain) };
    c::wipe(&mut key);
    sealed.map(|s| [nonce, s].concat())                  // nonce, ciphertext, tag
}
```

AES runs on the CPU's AES instructions where it has them (AES-NI on x86, the
ARMv8 Cryptography Extensions on arm64), detected once and cached, and on a
constant-time software path otherwise; GHASH is constant-time everywhere.
Nothing branches on, or indexes memory by, a secret. Argon2id computes its
lanes one after another and is slow on purpose: at the default parameters it
took 125-172 ms on the test desktop (`crypto-vectors.ps1` prints it), and a
phone is slower -- run it off the frame thread and hand the key back with
`poster.post()`. Every function is safe from any thread; the only state is the
cached CPU probe (and `aes_force_software`, which is set before anything
seals). Each primitive is a module of its own (`aes.rs`, `md.rs`, `blake2b.rs`,
`argon2.rs`, `util.rs`), and the linker keeps what an app calls; Argon2id brings
BLAKE2b along.

`tests/runtime-crypto` (`crypto_vectors.rs`) checks every primitive against the RFC
and NIST vectors and generated ones, and `tests/android-device` runs the same on a
phone. DIL's an app vault and another app protocol are the apps it serves there. The
beginners' guide is [Encryption and secrets](beginners/13-crypto-and-secrets.md).

### What they cost

`rdil_zip` and `rdil_xml` are crates the `zip` and `xml` features turn on, so an app
that names neither has none of them. The tests are in `tests/media-zip`.

`rdil_doc` and `DocumentPage` are a crate of their own the same way (the `doc`
feature): an app that never names `DocumentPage` has none of it. `tests/doc-page` is
the suite.

## Versions and the generated API

rdil's version is in one file, `rdil_version.txt`, which every half reads: rdilc
(`rdilc::VERSION`, `rdilc --version`), the runtime, and the build scripts.

```text
1.0.0.7
```

A version has three parts (`1.0.0`) or four (`1.0.0.1`), with no leading zeros; a
three-part one has build 0 and compares equal to the same version with `.0`.
`RDIL_VERSIONS.md` has the rules for writing and comparing them. rdil's version is
DIL's, always (D8): `tools/check_version.py` fails when `rdil_version.txt`, the
workspace's Cargo version (`1.0.0+7`: build metadata only), rdilc's `VERSION` and DIL's
DIL's `dil_version.h` disagree. Each repository is tagged on its own.

The generated code and the runtime cannot come from two versions: the app's build
script calls `rdilc::build::app()`, a library of the same version as the `rdil` crates
it links, and Cargo builds both from the one tree. A generated file copied from another
tree is not a thing a build does.

### Installed versions

More than one rdil can be on a machine at once, each in a folder of its own, and an app
outside rdil's workspace says which one it builds against in its `Manifest.json`:

```json
"rdil": "1.0"
```

| `"rdil"` | picks |
|---|---|
| `"1"`, `"1."`, `"1.*"` | the newest `1.x.x.x` |
| `"1.2"`, `"1.2."`, `"1.2.*"` | the newest `1.2.x.x` |
| `"1.2.3"`, `"1.2.3."`, `"1.2.3.*"` | the newest `1.2.3.x` (`1.2.3` itself counts as `1.2.3.0`) |
| `"1.2.3.4"` | exactly `1.2.3.4` |
| `"local"`, or no `"rdil"`, or no Manifest.json | the working tree |

A selector is resolved against this repository's tags and the versions installed in
`RDIL_HOME` together; a version picked and not installed yet is installed by the same
build. A version is the git tag of the same name -- the bare version, `1.0.0`, never
`v1.0.0`. `RDIL_HOME` is the environment's, else `C:\RDIL` on Windows and `~/.rdil`
elsewhere, and must be a full path:

```
<RDIL_HOME>/<version>/rust/          rust/ as `git archive <tag>` has it (never the working tree)
<RDIL_HOME>/<version>/dil/           dil/ at the tag, when it has one (DIL's fetched libraries)
<RDIL_HOME>/<version>/bin/rdilc      that version's rdilc, built at install
<RDIL_HOME>/<version>/target/        the cargo target folder every app on the version shares
<RDIL_HOME>/<version>/installed.txt  written last (version, commit, when, from where)
```

Such an app's `Cargo.toml` is a workspace of its own and names rdil's crates by version
(`rdil = "1"`), not by path. The build scripts write a cargo config with a
`[patch.crates-io]` entry for each rdil crate, pointing at the chosen tree, that tree's
profiles, and `net.offline = true` (nothing comes from crates.io, D6), and set the
toolchain the tree pins. A plain `cargo build` in the app folder, without that config,
does not build: `tools\cargo-config.ps1 <app>` (`tools/cargo-config.sh`) writes it into the app's
`.cargo\config.toml`, for cargo and rust-analyzer.

Which rdil checkout does all this -- the one whose script runs, unless `-RdilRoot` /
`--rdil-root`, `RDIL_ROOT` or an `rdil-root.txt` at or above the app names another, whose own
scripts then take the build over -- is in RDIL_VERSIONS.md, "Which rdil checkout builds an
app".

Always the working tree, whatever the manifest says: an app that is a member of
this repository's workspace (`samples/*`, the suites), whose `Cargo.toml` names rdil's crates by
path; and `build.ps1 -LocalRdil`, `build.sh --local-rdil` or `RDIL_LOCAL=1`, for changing
rdil and an app together before the change has a version. The build says what it chose:

```
rdil        1.0.0.6 (C:/RDIL/1.0.0.6) for Manifest.json's "1.0"
rdil        this working tree (D:/work/rdil)
```

`rdil-install.ps1` / `rdil-install.sh` (`tools/rdil-install`) install ahead of time,
reinstall, or list:

```
.\rdil-install.ps1 1.0.0.7          ./rdil-install.sh 1.0.0.7
.\rdil-install.ps1 1.* -Force       ./rdil-install.sh '1.*' --force
.\rdil-install.ps1 -List            ./rdil-install.sh --list
```

**Making a version.** Set `rdil_version.txt` (and DIL's `dil_version.h`, the same
version) to it, commit, and tag that commit with the bare version (`git tag 1.1.0`).
A tag made on another machine needs `git fetch --tags` first. An app moves to it by
changing its `"rdil"`. An installed version is never rebuilt from a newer tree: to
change what 1.0.0 is, make 1.0.1.

**What app code can rely on.** Within a major version, a `.dil` that compiles keeps
compiling, and the Rust below keeps its names and meanings; a minor version may add to
it. For each component `Name` in a file `name.dil`:

| Rust | from |
|---|---|
| `struct name::Name`, implementing `rdil_ui::generated::Component` | the component |
| `fn p(&self) -> T` (a reference for strings, structs and lists) | each property `p` (`snake_case` of the `.dil`'s name) |
| `fn set_p(&mut self, cx, c, v)` | each property but a `readonly` one and one computed from others (a derived property a screen may give a value to has one) |
| `fn emit_p(&mut self, cx, c, up, args...)`, and `NameUp::p(...)` for what holds it | each `callback` or `signal` |
| `fn fn_<name>(&mut self, cx, c, ...)` | each function |
| `fn <id>_with(\|k, cx, c\| ..)`, `fn <id>_item()` | each instance and element with an `id` |
| `Name::create(cx, up) -> Handle<Name>` | components that others create into ([Creating while running](#creating-while-running)) |
| `enum E`, `struct S` with `PartialEq` and `S::F_<field>` | each enum and struct, in the file's module |
| `Name::p(cx)`, `Name::set_p(cx, v)`, `Name::fn_<f>(cx, ...)` | each property and function of a `global` |
| `NameNative` (`self` in a native body): `p()`, `set_p(v)`, `cx()`, `me()` | each component with native bodies |

Everything else in a generated file is how rdil works this version and may change in
any other: anything whose name starts with `dil_` or `n_`, the `name_g` module and its
slot and mask constants, the `RepN` types of repeated blocks (numbered in the order the
file writes them), and the hooks a test build carries (`Options::hooks`). The runtime's
own crates are the same: what this file shows a host calling is kept, and the rest is
rdil's.

## Diagnostics

rdilc reports an error at the line and column it is about, as
`file:line:column: error: ...`, and keeps going to report the rest; one is
enough to stop the build. Inside an interpolated string the column is the one
inside the string, so `"{root.tapz} taps"` points at `.tapz`, not at the quote.

A name rdil does not know is answered with the nearest one it does, when one is
near enough to be worth saying:

```
ui/main_screen.dil:42:9: error: 'Rectangle' has no property 'colr'; did you mean 'color'?
ui/main_screen.dil:58:5: error: unknown element 'Rectangel'; did you mean 'Rectangle'?
ui/main_screen.dil:61:9: error: unknown handler 'onClickd'; did you mean 'onClicked'?
ui/main_screen.dil:70:24: error: unknown name 'boxx'; did you mean 'box'?
```

That covers properties -- an element's, a component's, an instance's, a
global's, and the dotted ones such as `anchors.centerIn` and `Layout.fillWidth`
-- elements, controls, base elements, handlers, ids, names in expressions,
functions and callbacks, types, structs, enum values, and `Math`, `Dil` and
`Clipboard` builtins. A candidate one edit away (two for a long name) is
offered, or one that differs only in case; a name of three letters or fewer is
never guessed at. What is offered is only ever something that would have been
right in that place -- a property the element really has, an id the component
really declares.

A **warning** is something rdil will ignore rather than something it cannot
compile -- an animation that moves nothing, a value that has no effect -- and
the build goes on.

An element whose `id` is also the name of one of its component's properties or
functions is an error: the id is a Rust accessor of the generated class, and the
property's would be the same name (`id: title` beside `property string title`).

rdilc reads a file that starts with a UTF-8 byte order mark, which Windows
PowerShell 5.1 writes, as the file without it. A line ends in LF, CRLF, or a
lone CR (the old Mac ending); `rdilc --format` leaves a file with lone CRs or
mixed endings as it is.

## Formatting and linting

### rdilc --format

```
rdilc --format ui/main.dil                 # the file as it would be formatted, on stdout
rdilc --format --write ui/*.dil api.req    # rewritten in place (-i says the same)
rdilc --format --check ui/*.dil            # exit 1 when anything would change, for CI
rdilc --format --path ui/main.dil < buf    # standard input, as if it were that file
```

`.dil`, `.req`, `.qry` and `.nav` are all formatted, and the language server
formats a buffer on request (Zed formats on save). The formatter is canonical,
with one knob:

- **Spacing**: `name: value`, one space either side of a binary operator and
  after a comma, none inside brackets, `Card : Rectangle {` and `open : { ... }`
  in `states [ ... ]`. A sign, `!`, `list<string>` and `app::Tag` stay tight,
  and so does a word with hyphens (`easing: ease-in-out`).
- **Indentation** is by blocks, four spaces a level: a `{`, `[` or `(` that ends
  its line opens one, and its closer comes back to the line it opened on. A
  `case` sits a level inside its `switch`, and the body of a braceless `if (x)`,
  `else` or `for (...)` a level inside it.
- **The author's line breaks are kept**, inside expressions too: nothing is
  joined, split or reflowed. A line that carries a statement on (inside a
  bracket left open, or starting or ending with an operator) moves by as much
  as its statement's first line moved, so a ternary lined up under its condition
  stays lined up.
- **Column alignment is kept where it was written**: consecutive lines at one
  indentation that each have a token in the same column, at least one of them
  with more than one space before it, stay lined up (at the column they were
  written in, or further right if a line got longer). Trailing comments in one
  column stay in one column. A lone run of extra spaces becomes one.
- At most one blank line in a row; no trailing spaces; strings, comments,
  regular expressions and `native { }` blocks are copied exactly as written.

The one knob is the indent width: a `.dilformat` file in the directory or any
directory above it, holding `indent: 2`.

Formatting never changes what a file says: the result is lexed again and
compared with the source token for token, and a file the formatter cannot
handle (one that does not lex, or a bug in the formatter) is left exactly as
it was, with a message saying why.

### rdilc --lint

```
rdilc --lint ui/main.dil --controls controls                # findings as warnings
rdilc --check-app --all --lint samples/notes          # a whole app, with its own options
rdilc --lint-rules                                    # every rule and its default
```

The linter runs after the checks, over the names as sema resolved them, so a
finding is never a guess at what a name means. `rdilc --lsp` lints too, and an
editor shows the findings as warnings; `rdilc --lsp --no-lint` turns that off.
`lint: true` in `rdilc::build::Options` (or `lint = true` in `[package.metadata.rdil]`)
lints the app's own files as they are compiled: findings are cargo warnings, and a rule
made an error fails the build. Without it the build does not lint.

| group | rules |
|---|---|
| unused | `unused-local`, `unused-function`, `unused-property`, `unused-signal`, `unused-import`; and, off by default, `unused-id`, `unused-field`, `unused-enum-value` |
| suspicious | `self-assign`, `empty-handler`, `constant-condition`, `real-equality` (between two reals neither of which is a literal), `constant-binding` (arithmetic of literals), `shadowing` (a local or parameter named like a property or an id) |
| performance | `listview-no-reuse` (a view over a model without `reuseItems`), `repeat-over-model` (a repeated block over a model, or over a `list<T>` that is not written out when the block is the whole vertical content of a ScrollView or Flickable -- the only thing in the Column, ColumnLayout or VerticalLayout that is the view's own child; never one section of a page, a Flickable's own x/y-placed children, nor anything under a HorizontalLayout, Row, Flow, Grid or Menu -- which a ListView would virtualise), `layout-passes` (a component that needs more than two), `image-oversized` (a picture decoded more than four times the size it is shown) |
| a11y | `a11y-no-name` (a Button with no text and no `Accessible.name`, a MouseArea or TapHandler that taps in an element no screen reader can name), `font-size-dp` (a font size in dp, which stays put when the person asks for larger text; `14sp` follows it); and, off by default, `i18n-untranslated` (text not passed through `dTr`) |

A property, function or signal of a component that the file does not
instantiate is not reported as unused: it may be a screen's, read from Rust,
or a library component's, used from another file.

A `.dillint` file in the project (the nearest one above the file) sets each
rule's level:

```json
{ "rules": { "unused-id": "warn", "font-size-dp": "off", "unused-local": "error" } }
```

and a comment silences one place:

```dil fragment
let scratch = 0   // dil-lint: disable unused-local
// dil-lint: disable-next-line real-equality
if (a == b) { reset() }
// dil-lint: disable-file font-size-dp
Text { font.pixelSize: 11 }   // dil-lint: disable font-size-dp -- the design asks for it
```

A directive that names no rule silences every rule there. A reason may follow
the rules after `--`, `;` or `:`. `disable-next-line` covers the construct that
starts on the next line: a statement through its last line (an `if` whose
condition wraps), an element's own lines -- its header, assignments and
handlers -- but not the elements inside it. A `.dillint` that is not a JSON
object, a level other than `off`, `warn` or `error`, and an unknown rule name
are each reported.

## The renderer

rdil draws itself. `rdil-render` is these modules, and nothing else between a screen
and the GPU:

| file | what it is |
|---|---|
| `draw/` | the draw list: filled and stroked rectangles with per-corner radii, anti-aliased paths, textured quads, a clip stack. Out comes a vertex buffer, an index buffer and a list of commands. `damage.rs` finds what changed between two lists. |
| `font/`, `truetype/` | faces read from a `.ttf`, glyphs rasterised on first use (rdil's own TrueType rasteriser, after stb_truetype) and packed into 1024x1024 atlas pages (`rect_pack.rs`, after stb_rect_pack), measurement and word wrapping. |
| `gpu/` | one program, one vertex format, one texture unit per back end: Direct3D 11 (`d3d11.rs`, Windows), GLES 3 / GL 3.3 (`gl.rs`: Android, Linux, the Windows fallback), Vulkan (`vulkan.rs`, Linux) and Metal (`metal.rs`, macOS). Layers are render targets and effects are programs of their own, made the first time one is used. The only place rdil calls a graphics API. |
| `path/` | paths: flattening, the stroker, the tessellator, dashes, hit tests, SVG path data. See [Shapes](#shapes). |
| `path/stencil.rs` | fills by stencil and cover, in a layer with a stencil of its own (`Shape.CurveRenderer`). See [Shapes](#shapes). |
| `box_shadow.rs` | rounded-rectangle shadows worked out per pixel: RectangularShadow's, and a layer's Gaussian one without the layer. See [Layers and effects](#layers-and-effects). |
| `truetype/sdf.rs` | distance-field glyphs (`renderType: Text.DilRendering`). |

Canvas and CanvasContext, the Context2D subset on the same Painter/PainterPath a native
`PaintedItem` uses, are `rdil-ui`'s (`canvas.rs`). See [Canvas](#canvas).

Three things about it are worth knowing.

**Anti-aliasing is geometry, not multisampling.** A filled shape is a fan
over vertices half a pixel inside its outline, ringed by triangles that fade to
transparent half a pixel outside it; a stroke is the same idea with two opaque
rails and two transparent ones. Axis-aligned rectangles with no rounding are
deliberately left un-anti-aliased -- they are most of what a UI is made of, they
usually land on pixel boundaries, and a fringe would soften every edge on screen.

**Glyphs are rasterised at the size they are drawn at** -- but for a Text that
asks for distance-field glyphs (`renderType: Text.DilRendering`). Rather than baking one
size per face and scaling it, rdil rasterises each `(face, size, code point)` the
first time it is asked for, into a shared atlas. Text is therefore sharp at every
size, an animated `pixelSize` costs nothing special, and families and weights
need no build-time list. The metrics are fixed, deliberately: the ascent is
truncated away from zero, a line advances by the pixel size rather than by
ascent + descent + gap, and a line wraps where the Unicode Line Breaking
Algorithm (UAX #14, every rule -- tests/text-layout/linebreak-dtest.ps1 runs
Unicode's own LineBreakTest.txt) allows it: after the blanks between words,
after a hyphen, between ideographs but not before 。 or ）, never inside a
number such as `$(12.35)`; mid-word only when one word cannot fit at all. A
hard line break inside a paragraph (U+2028 LINE SEPARATOR) ends its line
whether the text wraps or not.

**One texture, usually one draw call.** Atlas pages are single-channel and
swizzled to read as white with the byte as the alpha, and solid geometry samples
a white block reserved in page 0 -- so a rectangle and a glyph can be in the same
command.

**Colour is premultiplied.** A vertex holds its colour premultiplied by its
alpha (and by the opacity in force) -- the draw list takes colours straight and
premultiplies them as it writes them -- so a gradient between two stops, and the
fade of an anti-aliased edge, are interpolated premultiplied: a
stop of `transparent` fades the colour beside it out rather than greying it.
Textures stay straight and are premultiplied in the fragment shader, except a
layer being drawn back, which already is. Blending is `ONE,
ONE_MINUS_SRC_ALPHA`. It matters for layers too: a layer drawn onto transparent
black is premultiplied whatever the blend says, so drawing it back, blurring it
and sampling between its texels are only right if everything treats it that
way.

The host drives it:

```rust
// What a host does with the renderer (rdil-host-windows, -android, ...):
rdil_render::font::set_default(face, 16.0 * scale);   // once
cx.begin_drawn_frame(scale, display, &mut dl);       // each frame: the display's size
screen.build(cx, &c, &mut dl);
cx.end_drawn_frame(now, &dl);
rdil_render::gpu::d3d11::render(&dl, w, h);          // after the frame is built (gl:: on the others)
```

`rdil_render::font::graphics_lost()` (with the GPU back end's own) is the one call an
Android host makes when the window goes away: the backend forgets its objects without
touching GL, and the
atlas forgets its textures while keeping the pixels, so nothing is rasterised or
decoded twice.

The renderer saves and restores the GL state it touches, so a host can draw
something of its own before or after it in the same frame -- unless the host
says the context is its alone (`rdil_render::draw::draw_shared().gl_keep_host_state = false`,
which every rdil app host does): then only the framebuffer is asked for, since a
`glGet` can make a threaded driver wait.

### Paint caches

A subtree whose drawing has not changed is not painted again: what it drew is
copied into the frame from a recording, moved to wherever the subtree is now.

*What "has not changed" means* is the item's **paint stamp**. Generated code
marks every property it writes that is drawn -- a binding's recompute, a
handler's write, an animation's step, an alias, a state -- with
`cx.tree.repaint(item)` on the element (or on the item that holds it, for a gradient
stop, a path element or a transform step); `relayout()` and `rearrange()` mark
too, and so does a move: an item whose size changes is marked, one that only
moves inside what holds it marks the holder, which is why a scrolled row or a
sliding page replays its own recording at the new place. Each mark walks to the
root, so a recording made at one stamp of its item holds while the stamp does,
together with what the frame draws it under: the display scale, the opacity,
the fonts and the atlas, its size and direction, and the fraction of a pixel it
lands on (views place their content at whole pixels of scroll, so a scroll keeps
that fraction).

Drawing state no property write can see -- an editor's caret and selection, a
picture landing or uploading, an animated picture's frame -- its item answers
through `Item::paint_sig()`, and a recording keeps the signature of each such
item it holds. What changes on any frame with nothing to say so (a ScrollBar's
fade, a DocumentPage, an app's PaintedItem) is never kept.

rdilc marks the subtrees it can prove static, which have a cache from the start;
any other container gets one once it has drawn the same twice running, and lets
go of it the first time it no longer holds -- painted the ordinary way, it earns
one back by drawing the same twice running again; after caches that went without
a single replay, twice as many frames each time, up to 64, so the containers
around a list scrolling for seconds stop making and throwing away a copy of it. A recording is not made in a
frame in which one under it was made: what was painted stays in the draw list
as it is, and the recording is made the next time it is drawn, replaying what
is under it -- one level a frame, instead of every level of nested full-screen
containers copying a whole grid again in the same frame (on a phone's small
cores those were 30-40 ms frames when a list started scrolling). A recording
holding a layer or a shader variant is refused, and one over 32768 vertices is
not kept (left as drawn, not copied and painted again); all of them together
stay under 64 MB. A recording wholly outside the clip is not copied at all.

Two switches, and a check:

- `cx.tree.set_paint_caching(false)` paints everything the ordinary way.
- `cx.tree.set_dynamic_paint_caching(false)`, the preview's
  `--no-dynamic-paint-cache`, or `adb shell setprop debug.dil.dyncache 0`, keeps
  only rdilc's static subtrees, keyed by their layout as before.
- `cx.tree.set_paint_check(true)`, the preview's `--check-paint`, paints every
  replayed subtree afresh as well and reports each one that differs -- a mark
  missing somewhere; `cx.tree.paint_mismatches()` lists them.
  DIL's `tests/regress/ui-perf-2026-10-15/check.ps1` runs it over the samples and
  apps with taps and swipes. The preview's `--shot` prints what the caches did.

Runtime code that changes how something draws without writing a property calls
`cx.tree.repaint(item)`; one that rebuilds a container's child list itself marks the
container the same way. The preview's inspector writes fields from outside the
component, so it calls `cx.tree.invalidate_paint_caches()`.

### Partial redraw

A frame that changed nothing on the screen is neither drawn nor shown, and one
that changed a part draws only that part when the target still holds the rest.
What changed is found from the draw lists themselves (`rdil_render::draw::damage::DamageTracker`):
every triangle of the screen's pass is hashed, with its clip, texture (and the
texture's version) and shader, into the 32-pixel tiles it covers, and the tiles
whose hash moved are the damage -- exact whatever made the change. When most of
the screen changes (60% or more: a list scrolled, a page sliding in), the next
three frames are taken as all changed without hashing, and the one after is
hashed again to see whether it calmed -- half a millisecond a frame saved while
scrolling, where the hashing found nearly everything anyway. The host then
asks how old its back buffer is and draws the damage of the frames since:

- Android: EGL's buffer age (`EGL_EXT_buffer_age` or `EGL_KHR_partial_update`),
  the region told to the driver first (`eglSetDamageRegionKHR`) and to the
  compositor at the swap (`eglSwapBuffersWithDamage`). `adb shell setprop
  debug.dil.partial 0` draws whole frames; `debug.dil.frames 1` logs how many
  frames were partial or skipped and how much of the screen they drew.
- Windows, Direct3D 11: a flip-sequential swap chain, whose buffers keep their
  pixels, and `Present1` with the dirty rectangle. OpenGL through WGL draws whole
  frames but skips the unchanged ones. `DIL_NO_PARTIAL=1` draws whole frames.

- Linux, OpenGL through EGL: the buffer age and `EGL_KHR_partial_update` as on
  Android, on Wayland and on X11, and `eglSwapBuffersWithDamageKHR` when there is one.
- Vulkan (Linux, and Android when it runs on it) and Metal (macOS, iOS): a
  swapchain image does not promise to keep its pixels, so the frame is drawn into
  a target of rdil's own that does, only the damage cleared and drawn, and then
  copied to the image; Vulkan hands the region to `VK_KHR_incremental_present`
  when the driver has it. The Apple hosts' OpenGL fallback draws whole frames.

`DIL_NO_PARTIAL=1` turns it off on every desktop. The Linux, Vulkan and Metal
paths are written and type-checked but have not run here.

### Tracing a frame

On Android a frame shows in a system trace (Perfetto, or Android Studio's
profiler) as slices on the frame thread, next to the scheduler, the CPU
frequencies and the graphics stack: `dil frame` around the whole of it, `build`
with the build's steps under it (`input`, `sync`, `tick`, `render`, ... --
`rdil_ui::phase`), `damage`, `gpu submit` and `swap`; `frame tasks`,
`upload picture`, and `decode picture` on the decode workers. A paint-cache
recording is a `record WxH` slice (the item's size), nested as they nest, with
a `recorded vertices` counter; a ListView or GridView shows `view tick` and each
`view place` (its rows laid out and copies handed over). Record with the app's atrace category on:

    adb shell perfetto -o /data/misc/perfetto-traces/t.pftrace -t 15s sched freq gfx view -a <package>

The markers cost one read of a flag when no trace is recording, so they stay in
release builds; `rdil_core::trace::scope("name")` adds one to the
end of a scope, and does nothing off Android.

On Android the frame's hottest files -- the draw list, painting, layout and the
views' placement (DIL's `crates/rdil-render/src/font/draw.rs`, `dil.cpp`, `crates/rdil-ui/src/item.rs`, DIL's `dil_view.cpp`) --
are built with `-O2` rather than `-Oz`: about 75 KB of a stripped library, and
on a phone's small cores the damage step alone went from 1.4 ms to 0.7 ms a
frame. rdil builds everything one way: its release profile is `opt-level = "z"`, with
no hot list (OPTIMIZATIONS.md).

The Android host also hands each built frame's work to the platform's
performance hint (ADPF, API 33), against the display's period, so the
scheduler can keep a busy frame thread on the fast cores. Where there is no
hint session -- before API 33, or a phone without the hint HAL (`adb shell
dumpsys performance_hint` says `HAL Support: false`) -- the host keeps the frame
thread on the cores above the smallest capacity itself (`sched_setaffinity`),
for a second after each frame whose work took a third of the display's period
or more, and lets it go after that: a scroll or an animation with work to do,
not a blinking cursor. A `dil big cores` trace counter shows when, and `dil
globals epoch` what moves `cx.globals_epoch()` (one move in 415 frames of a
An app scroll). Measured as cycles (Perfetto sampling each core's frequency,
2026-11-01, 12 flings): kept off the small cores, the app ran 5.4-5.9 G cycles
against 7.4 G (the small cores take more cycles for the same frames), 0.8 G of
them small and 4.6-5.0 G big against 3.5 G and 3.9 G -- the same CPU energy or
less unless a big core's cycle costs over ~3.2 times a small one's, which is
about what such cores are quoted at. Not a battery measurement (charging over
USB, and no per-app energy readable without root).
`adb shell setprop debug.dil.bigcores 0` turns it off, `1` does it even with a
hint session; `debug.dil.bigcores.div` and `.hold` change how heavy a frame is that
keeps it (default a third of the period) and for how long (1000 ms), to try on another
phone -- on the Xiaomi a quarter second or half a period were the same within
the noise. On the test Xiaomi (no hint HAL), 84% of the slow frames' work
had run on cpu0-3; kept off them, a flung grid's average build went from 4.6 to
2.5 ms and its 99th percentile from 20 to 10 ms, none over 16 ms.

What spares a scrolling view placement and recompute work (2026-10-31, same grid:
1.5 full placements a frame down to 0.8, plus 0.6 cheap touch-ups):

- A binding written into a field writes, and marks for layout and painting,
  only when its value changed (`set_changed()`, as a property says
  nothing when given the value it has): a reused delegate copy runs all its
  bindings for its new row, and most come out as they were. One written
  through a setter (an Image's `source`) is always written -- the setter may
  act on the same value -- and marked only when it moved (`same_value`);
  an implicit size marks only when it moved, as it already compared.
- A ListView, GridView, MasonryView, TableView or PathView reached by a layout
  pass with its viewport, position, rows and own fields as they were (a scroll
  bar moved, a copy's content changed, a row's data changed) touches up only
  the copies that were marked, at the places they had (`view touch-up` in a
  trace), instead of placing every row again. A copy, header, footer or
  section label whose size changed, a transition under way, or a field of the
  view written (even from Rust with no `relayout()`: the placement keeps a key
  of them) still gets a full placement. The highlight is placed in a touch-up
  too, as it moves on its own.
- A component holding one that uses `Dil.callLater()` recomputes after the
  queue only when some queued function ran (`dil_run_later_` says whether);
  it used to recompute every frame, which with a ComboBox anywhere in the app
  was a whole extra recompute and layout each scrolling frame.
- `Accessible.name` and `.description` are worked out only while a screen
  reader runs (Android; `rdil_ui::a11y::names_wanted()`), all of them again when
  one starts.

DIL's `dil::counters()` (a build with hooks) counts a frame's `view_places`,
`view_touch_ups` and `later_recomputes`, and its `placement_dtest.cpp` checks that a
frame takes the short way where it should; rdil has no such counters yet.

What every component did every frame, measured on the same phone (simpleperf,
2026-10-31): generated per-component work -- sync, recompute, scroll polls,
geometry checks -- was 17% of the frame thread while the grid scrolled, most of
it for the controls of pages not on screen, 2.7% of it `Theme` asking each
global down its chain for a version. Three changes, each giving the same
results as before:

- `cx.globals_epoch()` moves whenever a global can have changed: any global's
  setter, the screen, the app's state, the language. A computed global asked
  for its value, and a component polling the globals it reads, answer at once
  while it has not moved (`Theme` left the profile).
- A component's `Created` list (`rdil_ui::created`) (what was created into it while running)
  is nearly always empty; its per-frame calls are inline tests now.
- Every instance has a `Wake`: its dirty bits (`DirtyBits`) and its "lay
  out again" (`LayoutFlag`) mark it, and its holder's, when set; so do a
  model's notice (`ModelQueue::wake`) and anything created into it
  (`Created::add`), and a copy of a block is linked to what holds it. A
  component -- or a copy -- whose recompute found nothing left (no bit at any
  level, every copy and instance at rest, no model notice or block event
  waiting) is at rest: its holder asks `dil_awake_()` inline and leaves its
  recompute and `dil_pending_()` out until something marks it. The root rests
  too, so a layout pass with nothing marked below it runs no recompute.
  (DIL's `dil::flush_skips()` counts the recomputes spared; rdil does not count them.)
- A component whose sync can only find what the globals' epoch and the scale
  say moved, and geometry (`CompSig::quiet_sync`: no bound native value, model,
  keyed call, created count or app-state handler, in it or in what it holds)
  leaves its sync out while it is hidden -- its own root, or what holds it: a
  holder hands `hidden` down, so the controls of a page not shown skip theirs
  even when the page, which polls a model, does not -- and the epoch and the
  scale stand still (`dil_sync_if_()`). Hidden, its
  `dil_geo_moved_()` answers at once. An app's grid: generated code 12.3% ->
  8.8% of the frame thread with this.
- What an instance works out from where the layout put it (a size read from
  its own box) reaches its holder's bindings in the same frame: the geometry
  step polls the instances again after it recomputes. It took a frame more
  before (2026-11-01).
- What only polling finds -- a scroll position, a pressed, hovered or focused
  state, an effective `enabled`, a bound native value -- is still polled every
  frame, and marks the component when it finds a change, so nothing is seen
  later than before. About 2% of the frame thread is left in those polls; making
  them pushed would need every runtime path that changes them without an input
  event (a press let go as its item hides) to say so, and one missed would leave
  a button drawn pressed.
- Rust that writes a generated class's members directly instead of through its
  setters marks nothing (`docs/CPP_FOR_DIL.md`, section 8).

Generated code went from 17.3% to 13.8% of the frame thread with the first two;
see an app's notes for the rest.

### Frame pacing

A frame's `dt` runs from vsync to vsync where the host knows the vsync
(AChoreographer on Android, DWM's composition clock on Windows), and otherwise
is the wall clock snapped to the display's period when it is within a fifth of
one (`crates/rdil-ui/`) -- a loop's own wobble is not an animation's.

## Safe area

An Android window is edge-to-edge: `ANativeWindow` is the whole display, and the
surface rdil is given is just the window, so a layout given the raw surface runs
underneath the navigation bar and the camera cutout.

There is no NDK entry point for insets, so `crates/rdil-ui/` gets
them over JNI — `decorView.getRootWindowInsets().getInsets(systemBars() |
displayCutout())`, with the pre-API-30 `getSystemWindowInset*` path as a
fallback. Still no Java source and still no `classes.dex`.

`displayCutout()` is in that mask on purpose. With the status bar hidden,
`systemBars()` alone reports a top inset of **0** and a punch-hole camera sits
straight on top of your content.

`begin_fullscreen(scale, safe)` insets only the *layout*; the window still spans
the viewport, so the draw list and its clip rect are unchanged. Pass an empty
rect to use the whole viewport. `rdil_host_android::set_insets()` overrides the
platform if you want to draw under the bars deliberately.

On the desktop there are no system bars to ask, so `crates/rdil-ui/src/desktop.rs`
simulates the device being previewed: insets in its pixels, a density standing
in for `AConfiguration_getDensity()`, and a zoom that fits a tall phone on a
monitor. `scale()` and `safe_area()` fold the zoom in, so the layout in dp is the
same at any zoom:

```rust
let mut d = rdil_ui::desktop::Desktop::default();
d.set_density(450);                           // moto g86: scale 2.8125
d.insets = rdil_ui::desktop::Insets { left: 0, top: 125, right: 0, bottom: 135 }; // cutout, navigation bar
d.set_zoom(0.5);
let (scale, safe) = (d.scale(), d.safe_area(cx, display));
```

A screen reads the same insets in dp as `Screen.safeLeft` and the rest,
for what should reach under the bars -- a background -- while its content stays
inside them.

## The desktop preview

`rdil-preview.exe` runs a screen on the desktop, laid out for a simulated phone: the
same runtime, the same generated Rust and the same font the device uses, so what
it draws is what the phone draws, scaled by a zoom that never touches the layout
in dp.

```powershell
.\tools\preview.ps1                       # build it and run it
.\tools\preview.ps1 --device 1 --zoom 0.4
.\tools\preview.ps1 -NoBuild --list
```

With nothing named, it shows the **first component of the first `.dil` the app's
`build.rs` lists**, so put the screen first and the components it uses after.
`--list` prints them all, and a name or a filename picks one:

```powershell
.\tools\preview.ps1 StatCard
.\tools\preview.ps1 -NoBuild --list
```

Anything `preview.ps1` does not recognise goes to the preview, so its options are
written exactly as `rdil-preview` takes them. Do not put `--` in front of them:
PowerShell reads a bare `--` itself and never passes it on.

It is **not** part of the app's build — it is two binaries of its own (D68): the
shell, `rdil-preview.exe` (the window, the file watcher, the rebuild), and the world,
`rdil_preview_world.dll` (the runtime, the app's screens, the panel), built again
whenever one of the app's `.dil` files is saved. `tools\preview.ps1` (`preview.sh`
elsewhere) builds both for an app:

```powershell
# the preview of one app: the files, requests, queries, routes and style its build.rs names
.\tools\preview.ps1 -App samples\dashboard
.\tools\preview.ps1 -Files ui\main_screen.dil, ui\stat_card.dil -Style fluent
```

The app's own Rust modules (the `mod` lines of its `main.rs`) are built into the world
too, so a native body that calls them runs in the preview as on the phone.

### What the window shows

The simulated device is drawn on the left, at `zoom` window pixels per device
pixel, with the bands the system covers shaded. The panel on the right picks the
component and the device preset, turns it landscape, changes the zoom and edits
the insets. Only the moto g86 preset's numbers are measured; the rest are round
figures for checking a layout survives another size.

Two scales are in play and they do different things. **Density** is the device's
own, `dpi / 160`, and it is what a `dp` means. **Zoom** maps device pixels onto
window pixels so a 2712 px phone fits a monitor. `rdil_ui::desktop::scale()` folds
them together, so a layout at zoom 0.4 and at zoom 1 is the same layout in dp.

A click is a touch, a drag flicks a `ScrollView`, and the mouse wheel scrolls the
one under the pointer. The wheel is the only piece of this that reaches the
device runtime, and on Android no backend produces one.

The screen's `Screen.*` is the simulated device, not the monitor. What a phone
has and a desktop does not comes from the command line: `--font-scale <f>` is
the font-size setting `sp` follows, `--dark` turns `Screen.darkMode` on, and
`--settings <file>` keeps `persist property` values between runs (without it
they last the run, and survive a hot reload). The window focused is
`Application.state` "active", another window in front "inactive", minimised
"suspended"; the clipboard is the system's, and `Dil.openUrlExternally()` opens
the link in the desktop's browser.

### App code, properties and callbacks

A screen's `bind` expressions and `native` blocks name app code, which on the
device comes from the app. The preview does not build the app — so it does two
different things with the two cases.

A **`bind` is compiled out** of a preview build. `sync()` reads app state every
frame on the device; here there is no app, and something has to own the value, so
the panel does:

```rust
// In an app build a bound property is read each frame, from the Rust the bind names:
if self.dirty.test(main_screen_g::S_poll_fps) {
    let v = FPS.with(|f| f.get());
    if self.fps != v {
        self.set_fps(cx, c, v);
    }
}
// The preview's panel edits a bound property directly, through the reflection tables.
```

A **`native` block** still needs what it calls, so the preview builds the app's own
Rust modules into its world (the `mod` lines of `main.rs`), and a body that calls them
runs as it does on the phone. (DIL's preview compiles a `<stem>.preview.cpp` harness
instead; rdil has no harness.)

The panel edits properties without knowing one Rust type from the screen, because
rdilc emits tables for it when the build asks for hooks (the preview's and the tests',
`Options::hooks`; `crates/rdil-ui/src/reflect.rs`):

```rust
pub struct PropInfo {
    pub name: &'static str,
    pub ty: ValueType,        // int, real, bool, string, color, enum, struct, list
    pub readonly: bool,       // derived: it has a binding of its own
    pub settable: bool,       // the panel may write it
    // ... the component's dil_prop() / dil_set_prop() read and write it by name
}
```

Reached through the component's reflection, which exists only in a build with hooks.
Writes go through the generated `set_<name>()`, never at the member, so
editing `fps` dirties exactly the slots that depend on it and the label and its
underline update in the same frame — the same path the app takes on the device.
Derived properties (`warm`, `accent`) have no setter and are shown greyed, since
watching them recompute is half the point.

Enums, structs and lists are edited in place: an enum from a drop-down of its
values, a struct as a tree of its fields, a list as rows with a button to remove
each and one to add a row, all the way down. rdilc emits a description of each
such type and a conversion between it and `rdil_ui::Value`, with the hooks like
the rest, and a change anywhere inside a property writes the whole property back
through its setter. Out-of-range list indexes, which read a default instead of
crashing, are listed under the callbacks with the `.dil` line of each.

Callbacks are listed the same way, with a trampoline per callback that packs its
arguments into `rdil_ui::Value`s, so the panel logs `tapped(3)` without knowing what
`tapped` is. One listener at a time per callback, which is what a preview showing
one instance needs.

None of this reaches the device: an app's build asks for no hooks, so the tables and
the thunks are not written at all.

### Fonts

Text is measured by the face it is drawn with, so the face decides every
`implicitWidth`, and the preview will not measure like the phone unless it draws
with the phone's face.

So it fetches it. Each device preset names the face it wants, and when that file
is not in `build/preview/` the preview runs `from-dil/tools/dil-v3/pull-font.ps1` over adb
— at startup, and again when a preset that wants a different face is picked. It
tries a given file once, so an unplugged phone does not make every preset change
wait on adb; the panel's **pull it from the device** button asks again.
`preview.ps1` does the same check before launching, so a first run with a phone
attached needs nothing typed.

`--font <file.ttf>` overrides all of it, `--serial <serial>` picks which device to
pull from, and `--no-font-pull` never runs adb. Without a face the preview falls
back to a Windows one and says so in its title bar.

The atlas is built at the device's own pixel size — 16dp at the simulated
density — never the zoomed one. `CalcTextSizeA` scales linearly from there, so a
string measures the same dp at any zoom, and the same as on the phone.

### The inspector

A screen shows you its result. The inspector shows you how it got there: hover
the device and the element under the cursor is outlined, with its detail in the
panel.

- **The element:** hovering follows the cursor; **right-clicking the device pins**
  what is under it, so the cursor can go to the panel without the selection
  sliding away, and **unpin** in the panel starts it following again. A left
  click is a tap on the screen, so it is not the one that selects. Pinned or
  hovered, you get its id and kind, its resolved frame in dp with `x`/`y`
  relative to its parent exactly as a binding reads them, and every field the
  runtime holds for it — a `Rectangle`'s colour, radius and border, a `ScrollView`'s
  offset and content size, the sizing mode, stretch, alignment and visibility
  every element has. Lengths are shown in dp. Read-only: most of them are written
  by a binding whenever something it depends on changes, so a value typed in
  would be gone at the next recompute — edit the property that feeds it instead.
- **What writes it:** every slot that assigns that element, with its level, and
  whether it was evaluated in the frame just drawn.
- **The whole graph:** the slot table — one row per reactive slot, its level, and
  whether it ran this frame. A level is how many layout passes must run before
  that binding can be evaluated; slots marked `*` invalidate the layout when
  written.
- **What the frame cost:** layout passes, flushes, `measure` and `arrange` calls,
  and milliseconds per frame: the device's own frame on the CPU (its `build()` --
  recompute, layout, paint -- and the render that hands it to the GPU; the panel's
  frame is not in it), the last one, the average and the max of the last 240, and
  the worst of the run. The panel shows them under **frames**; `--dump-inspect`
  writes them as a `frametime` line.
- **Blocks:** each repeated block and view delegate, with its copies live,
  set aside by a view for reuse, kept in the pool, made and dropped so far, what
  one copy weighs, what a view's copy holds on the heap besides -- the median of
  what the process heap grew by while its last copies were made and first
  computed, strings and all -- and what all of that comes to. A list whose copies
  are reused shows those numbers holding still however far it is flung.
- **Frames:** whether the frame just drawn asked for the next one, or in how many
  ms something changes by itself; of the last 60 frames, how many a host that
  listened would have drawn and how many asked for the next; and the totals. The
  preview draws every frame regardless — a screen left alone should show nothing
  asked for, and only its timers needing frames.

That last group is the one worth watching, and it is where a screen's real cost
shows up. Scrolling the demo's list costs exactly one extra layout pass — the
progress bar's width is computed from a scroll position that only exists after
layout, so it sits a level above it:

```
frame 3.001s  layout 1  flush 2  measure 524  arrange 146  [list.offset, Rectangle.width]
```

Tapping the square costs two, and the table says why: `label.text` is marked
geometry, because a `Text`'s string changes the width it measures to — and that
width is read, by the underline bound to `label.implicitWidth`. Colour slots are
not geometry, so a change that only fed colours would repaint without laying out.

A layout pass is not the whole tree any more (see
[Incremental layout](#incremental-layout)), so the dump says how much of one was
worked out. This is the demo's clock ticking:

```
frame 1.005s  layout 2  flush 2  measure 21  arrange 19  kept 213  left 91  marks 4  all 0  [seconds, ...]
```

`measure` and `arrange` are the ones worked out; `kept` measures were answered
with a size kept from before and `left` items were not arranged again; `marks`
counts `relayout()` calls and `all` whole-tree ones.

`--dump-inspect <file>` writes all of this out — the slot table, every frame
that did work with the slots it evaluated, and the frame counts with a character
per frame (`.` not needed, `d` needed by a deadline or input, `n` asking for the
next) — so it can be diffed after a change to the layout model rather than read off
a panel.

The tables come from rdilc with the hooks, alongside the panel's reflection;
the per-element fields are the runtime's own and are written once in
`crates/rdil-ui/src/reflect.rs` rather than generated per screen. The counters are
two increments in `Item::measure` and `arrange`, compiled out of a device build
with everything else here.

### Hot reload

Save a `.dil` and the running preview shows it. The pipeline is one command's
worth of build and a swap:

```
save -> cmake --build --target ui_reload -> snapshot -> load the DLL
     -> create the component -> put the state back
```

`ui_reload.dll` is a target of the preview's own project, so a reload regenerates
through rdilc, compiles and links with the toolchain already set up, and reports
errors exactly as a normal build does. The result is copied aside before loading,
because a loaded DLL cannot be overwritten.

**What survives.** Every settable property, by name and type, and the scroll
offset of every `ScrollView` that has an `id`. An enum's value is carried by its
name and a struct field by field, also by name, so reordering an enum or adding a
field to a struct keeps what can be kept. So the tap count stays, the accent
stays purple, and a list you had scrolled halfway stays there. A property that
was renamed or retyped starts fresh; the panel says how many were kept and how
many dropped. Derived properties are not carried — they recompute from the ones
that were.

**When it fails.** rdilc's diagnostics and the compiler's errors appear in an
overlay over the device, and the last screen that compiled keeps running
underneath, so a typo does not cost you what you were looking at. Fix it, save,
and the overlay goes.

The panel has the switch for watching, a **reload now** button (F5), and the time
the last one took. The rebuild is synchronous: the window pauses for a second or
two rather than showing a half-swapped screen.

A component the exe was built with comes from the exe until the first successful
reload replaces it, so the preview runs, and draws its first frame immediately,
with no toolchain present at all.

### Screenshots

`F12`, or `--shot <file.bmp>`, writes just the device's screen: the same picture
`adb exec-out screencap` gives, scaled by the zoom. DIL's `tools/probe-screenshot.ps1`
reads it directly, so dp measured in the preview compares with dp measured on the
device:

```powershell
.\tools\preview.ps1 --zoom 0.5 --shot shot.bmp
..\tools\probe-screenshot.ps1 -Png shot.bmp -Hex 7a5af0 -Scale 1.40625 -Tolerance 1   # DIL's, reads any shot
```

A shot of a screen in a particular state, without anyone clicking anything:

```powershell
.\tools\preview.ps1 --set taps=5 --set fps=123 --shot shot.bmp
.\tools\preview.ps1 --set taps=5 --shot-delay 25 --shot shot.bmp   # edit it meanwhile
```

`--set <prop>=<value>` goes through the same reflection the panel uses, and
`--shot-delay <seconds>` waits instead of counting frames — long enough for a
save and its reload to have landed, which is how the reload is checked.

`-Scale` is `dpi / 160 * zoom` — 2.8125 × 0.5 for the moto g86 at half size.

`--tap <x>,<y>` taps there, in device px, as a touch pushed straight into rdil's
input -- a press two frames in and a release four after that -- once `--tap-delay`
seconds (0.25 by default) have passed and any `--set-delay` has been applied.
`--swipe <x0>,<y0>,<x1>,<y1>[,<ms>]` drags in a straight line over `ms` (300 by
default), a move every frame, which is what `adb shell input swipe` does on the
phone. Repeat either; they play one after another, in the order written, a
few frames apart. `--wait <ms>` between two of them rests that long first, so
a tap meant for a menu lands after the menu has opened
(`--tap '1065,194' --wait 600 --tap '850,540'`). Quote them in PowerShell,
which otherwise reads `124,879` as two arguments:

```powershell
.\tools\preview.ps1 --frame-time 16ms --tap '372,429' --frames 60 --shot page2.bmp
.\tools\preview.ps1 --set page=3 --swipe '586,1698,586,1347,400' --frames 140 --shot inner.bmp
```

`--hover <x>,<y>` puts a mouse there and leaves it, and `--wheel <x>,<y>,<n>` turns
the wheel n notches there, positive away from the user: the two things a phone's
touch screen never produces, for checking HoverHandler, WheelHandler and a
MouseArea's hover from a script.

`--key <key>` presses and releases a key, as a keyboard would, and prints whether
the component accepted it: a character, or a name from `Key_` list without
the prefix, with `Ctrl+`, `Shift+`, `Alt+` or `Meta+` in front for what is held --
`Tab`, `Shift+Tab`, `Right`, `Space`, `Back`, `Ctrl+S`. It plays in order with the
gestures above:

```powershell
.\tools\preview.ps1 --set page=3 --key Tab --key Right --key Space --frames 80 --shot keys.bmp
```

The mouse is a finger too: its left button presses, drags and lifts, and its wheel
scrolls whatever is under it. The right button stays the inspector's.

`--frame-time <t>` makes every frame claim to take exactly `t` (`16ms`, `0.016s`,
or a bare number of milliseconds). Animations, Timers, scroll inertia,
`--tap-delay`, `--set-delay`, `--shot-delay` and `--wait` all run on that clock, so a
tap lands on the same frame and a shot taken after N frames catches an animation at
the same moment every time (a swipe's own `ms` is still real time, as its events'
timestamps are):

```powershell
.\tools\preview.ps1 --frame-time 16ms --set-delay 0.5 --set alarm=true --frames 44 --shot mid.bmp
```

### How it is put together

```
rdil-preview.exe            the shell: the window, the file watcher, the rebuild
rdil_preview_world.dll      the world: the runtime, its renderer, the app's screens and the panel,
                            built again (under a new name) whenever a .dil is saved
```

The whole world is in the reload DLL (D68): the runtime's state -- the draw list, the
font atlas, the input -- lives in the world, so there is exactly one copy and nothing
Rust-typed crosses the boundary. The shell calls a few `extern "C"` functions (start,
message, frame, stop); on a reload the old world stops, a small state (component, zoom,
device, inspector, the screen's properties as text) is handed over, and the new world
starts with it.

The components are compiled in, and the argument picks one out of the registry
`rdilc::build` wrote for the preview, by component name or by `.dil` filename; a hot
reload swaps in the same table from the newly built world.

## Testing

`rdil-test` is rdil's own test framework (in the spirit of the usual test frameworks
Test), a crate an app never links: its suites are test programs with `harness = false`.
A plain Rust test:

```rust
rdil_test!(Json, parses_int64, {
    let v = rdil_json::parse("42");
    verify!(v.is_ok());
    let v = v.unwrap();
    verify!(v.is_int());
    compare!(v.to_int(0), 42);   // fails the test and stops it
});
```

`verify!`/`compare!` stop the test on failure; `expect!`/`expect_compare!` report
and carry on (`compare_near!`, `compare_lt!`... and their `expect_` forms too). A
failing value is printed through `rdil_test::show::Show`, which already knows the
scalars, strings, containers, `rdil_ui::Color` and `rdil_ui::Rect`; implement it for a
type of your own. Fixtures are `rdil_test_f!` with a type implementing
`rdil_test::Fixture`, data-driven rows `rdil_test_rows!`, benchmarks `rdil_bench!`;
`rdil_test_main!()` ends a suite.

A `Screen<T>` drives one of your own `.dil` screens headless, on a virtual
clock, with the same actions a person on the phone would use:

```rust
rdil_test!(Counter, tap_increments, {
    let mut s: Screen<Counter> = Screen::with(ScreenOptions { width: 400.0, height: 800.0, ..Default::default() }); // dp
    s.settle(1000);                 // frames until nothing moves
    s.tap("#incButton");            // rdilc's id table, needs no other setup
    s.advance(300);
    let mut n = 0;
    s.call_with(|k, _, _| n = k.count());    // the generated struct, typed: a getter
    compare!(n, 1);
});
```

`#id`, `role:`, `name:` and `text:` selectors find things; `tap`, `swipe`,
`key`, `type` and `back` act on them, exactly as the input path delivers a real
touch. `grab()` renders the screen (or one item's rect) offscreen and
compares it with a stored PNG:

```rust
verify!(s.grab().matches("golden/counter_1.png", Default::default()));
```

A mismatch writes `<name>.actual.png` and `<name>.diff.png` beside the
golden and names their paths; `-update-goldens` (the runner's own flag)
rewrites the golden instead of comparing, for a change that is meant to
change the picture -- review the new file like any other diff.

A test can also be written in rdil itself, as a `TestCase`, when what it
checks is more naturally expressed as a screen than driven from outside one:

```dil
CounterTest : TestCase {
    property int count: 0

    function test_increment() {
        count = count + 1
        compare(count, 1)
    }

    rows test_add {
        row "zero" { a: 0;  want: 1 }
        row "neg"  { a: -2; want: -1 }
    }
    function test_add(a: int, want: int) {
        count = count + a
        compare(count, want)
    }
}
```

`verify`, `compare`, `tryCompare`, `wait`, `skip`, `fail` and the actions
(`tap`, `swipe`, `keyClick`, `type`, `back`, by selector string) are built
into a `TestCase` component the same way `dTr()` is built into any other --
ordinary names, not new syntax. `init()`/`cleanup()` run around each
`test_*`; `initTestCase()`/`cleanupTestCase()` run once around the whole
file, on the one instance a `TestCase` keeps for its life (
own rule, not a fresh fixture per test).

`tryCompare(actual, expected[, ms])` takes **two values** and an optional
timeout (5000 ms by default) -- not the `tryCompare(obj, "prop",
value)`: write `tryCompare(c.count, 3)`. `tryVerify(cond[, ms])` is its `bool`
form. While they wait they run the TestCase's frames, as `tryCompare`
processes events: an animation, a `Timer` or a binding moves on the TestCase's
virtual clock, and an answer from a thread is pumped in real time; they give
up once both clocks have passed the timeout. `wait(ms)` advances the
TestCase's own virtual clock.

Every `Screen<T>` and `TestCase` draws its text with the repository's Roboto
Flex (Regular, Medium, Bold, embedded in rdil-test) unless the suite set
`rdil_render::font::set_default()` itself first, or called
`rdil_test::use_default_font(false)`. Each starts from an empty glyph atlas,
and the offscreen graphics context is made before its first frame, so a golden
does not depend on which tests ran before it. `settle()` always runs one frame
first, so a property written from Rust between frames is recomputed before it
looks for idle.

**Selectors.** A selector string is `#id`, `role:`, `name:` or `text:` as above, or a
type: `Button` matches a Button and anything derived from one (a `TallButton :
Button` too), a component of the app's own by its name. A part can be narrowed by
its properties, `Button{text='Inc'}` (several as `{a='x', b=2}`), and picked by
place, `:nth(0)`; `A > B` is a direct child and `A B` a descendant at any depth. In a
`.dil` a selector with braces is written as a template literal, since `{ }` in a
string is interpolation:

```dil fragment
tap("Counter > Column > Button:nth(0)")
tap(`#c Button{text='Tall'}:nth(0)`)
```

An action takes an element itself as well as a string -- `tap(c.inc)`, where `c` is
an id in the TestCase -- and rdilc turns it into the selector of its id path. A test
function also reads through that path: `compare(c.inc.text, "Inc")`,
`verify(c.inc.enabled)` -- what the inner element's component declares, plus
`enabled`, `visible` and `opacity` (the element's own flags). A binding cannot, and
an element inside a repeated block is reached by selector instead.

**Signals.** `SignalSpy { id: spy; target: c; signalName: "bumped" }` counts a
signal and keeps its arguments, while the handlers the screen wrote still run:
`spy.count`, `spy.valid`, `spy.signalArguments[i][j]`, `spy.clear()`, and
`spy.wait(ms)`, which waits in virtual time and is false when the signal did not
come. From Rust, `auto spy = s.spy("#c", "bumped")` (an id path; `s.spy("bumped")` for
the screen's own signal) and `s.wait(*spy)`.

**Test action names.** `mouseClick`, `mousePress`, `mouseRelease`,
`mouseMove`, `mouseDoubleClickSequence`, `mouseWheel`, `keyClick`, `keyPress`,
`keyRelease`, `keySequence("Ctrl+A")` and `touchEvent(item).press(...).move(...)
.release(...).commit()` work, an optional `x, y` inside the target
included. `fuzzyCompare(a, b, delta)` compares numbers within a delta;
`ignoreWarning("text")` expects a warning the code under test logs (and fails the
test when it does not come). A `benchmark_*` function, or a `benchmark { }` block
in a test, is run until it has taken long enough to time and reports the time per
run.

**Building and running:**

```toml
# tests/Cargo.toml: a crate of its own beside the app
[package]
name = "counter-tests"
version = "1.0.0"
edition = "2024"

[dependencies]
rdil-ui = "1"
rdil-test = "1"

[build-dependencies]
rdilc = "1"

[[test]]
name = "counter_test"
path = "counter_test.rs"
harness = false                     # rdil-test's runner, not cargo's
```

```rust
// tests/build.rs: the screens under test, with the hooks tests drive them by
rdilc::build::app(&["../counter.dil", "counter.test.dil"], &rdilc::build::Options { hooks: true, ..Default::default() });
```

`cargo test -p counter-tests` (or `--manifest-path tests/Cargo.toml` for an app outside
the workspace) builds and runs it. `tests\rdil-test.ps1` goes further: it finds every
test program on rdil-test in the workspace (a `[[test]]` with `harness = false`),
builds them all once, runs each as its own process, side by side, and prints one
summary table; `-Filter` picks suites by name and `-Test` tests inside them.

**On the phone,** `tests\rdil-test-device.ps1` runs suites two ways. A suite with no
JNI and no pictures (the core, `json`, `sql`, the UI harness without picture checks) is
a plain program: `-Package <crate> -Tests a,b` cross-builds it for arm64, pushes it to
`/data/local/tmp` and runs it with `adb shell` -- no install, so it sidesteps the
install troubles some devices have. A suite that needs JNI (`rdil_bt`, the Android net
backend, the IME bridge, `FileProvider`) or a GPU surface (`grab()`) runs inside an APK
whose screen is the runner: `-Apk <folder>` (`tests/android-device` is rdil's).

Running a suite visibly, inside the preview's own window rather than a console, is
planned but not yet built -- see Known limits, below. `tests/proof` is the worked example
of the selectors, `SignalSpy` and the test action names.

## Debugging

A rdil app is debugged at the level of its `.dil`: breakpoints on handler, function and
binding lines, stepping rdil statement by statement, the call stack as handlers and
bindings, `self` with its rdil properties. Rust has no `#line`, so the `.dil` lines reach
a debugger through a map and a proxy (DECISIONS D75): `rdil-dap`, a Debug Adapter Protocol
adapter any DAP client can use (Zed, VS Code), and `rdbg`, rdil's own debugger.

### Debug builds

```
cargo build -p calculator --profile rdbg                  # target\rdbg\calculator.exe: what the debugger runs
.\build.ps1 samples\calculator -Debug -Platform windows   # out\calculator-win64-debug\
.\build.ps1 samples\calculator -Debug -Install            # out\calculator-debug.apk
./build.sh --debug --platform linux samples/calculator             # out/calculator-linux-debug/
```

- `profile.rdbg` (in `Cargo.toml`): no optimisation, full debug info, so every
  statement is a line the program stops on and every local is there to read.
- **Windows**: a PDB beside the exe, with rdil's natvis embedded in it
  (`#![debugger_visualizer]` in rdil-ui and rdil-core).
- **Android**: `android:debuggable="true"`. The APK carries stripped libraries; the
  unstripped ones are in `out\<app>-debug-symbols\<abi>\`, which LLDB pairs with the
  APK's by build id, with the `.dilmap` files beside them.
- **Linux and macOS**: the program as built, with its `.dilmap` files.
- rdilc writes the `.dilmap` files by itself in a build with debug info, below.

### rdilc --debug-lines

Beside each generated `<module>.rs`, a `<module>.rs.dilmap`: the `.rs` lines each `.dil`
statement, binding and native body became, and rdil's names for what rdilc made up
(`Kinds::h3` is `MouseArea.onClicked`, `l0_s` is `s`). It is on by itself in a build with
debug info (cargo's `DEBUG`), or with `RDIL_DEBUG_LINES=1` or
`Options { debug_lines: true }`. The generated code is the same with or without it
(`rdilc/src/emit/debug_lines.rs`). A breakpoint on a binding's line stops each time the
binding is worked out again. A debugger uses the map for names only: with none, or a stale
one, the Rust names show and nothing breaks.

### Formatters

LLDB: Rust's own (the toolchain's `lldb_lookup.py`) and `debugger/lldb/rdil_lldb.py`:
`Color` as `#rrggbbaa`, `Rect`, `Size` and `Point` plainly, `Bits` and `DirtyBits` as the
slots that are dirty, an `ItemId` and the arena ids, and a component's rdil properties and
elements by name from the maps. Visual Studio and WinDbg read the natvis embedded in the
PDB. rdil's strings, lists and maps are `String`, `Vec` and `BTreeMap`, which LLDB's and
Visual Studio's own formatters show.

### Waiting for a debugger

A debug build holds at the top of its entry point when asked, so a breakpoint in a
constructor, the first recompute or `Component.onCompleted` is reached: after
`adb shell setprop debug.dil.wait <package>` on Android (rdil apps may have no Java for
`am start -D` to stop). It goes on once a debugger is attached, or after a minute.

### rdil-dap and rdbg

```
cargo build -p rdbg -p rdil-dap
.\debugger\rdbg.ps1 -Project tests\debugger-lines -Break kinds\kinds.dil:51 -Run
```

`rdil-dap` runs LLDB's `lldb-dap` and translates: `.dil` breakpoints to `.rs` lines and
back, frames named and placed in rdil's terms (`CalcKey › area.onPressed`,
`CalcKey › caption.text (binding)`), locals by their rdil names, expressions in rdil's
names, and a step one rdil statement long. Zed's `rdil` adapter (`zed`) and VS Code
use it as any adapter. The LLDB is DIL's pinned one (`dil/third_party/lldb`,
`tools/dil-debugger/fetch_llvm.sh`); `RDIL_LLDB_DAP` names another.

`rdbg` is DILdbg's counterpart: `debugger/rdbg.dil` (DIL's `dildbg.dil`, forked) compiled by
rdilc, its engine in Rust. It builds with cargo (or `build.ps1 -Debug` for Android), runs
rdil-dap, and has breakpoints (also *Break when a property changes*, on its setter), the
call stack, threads, variables, watches, a console and the app's output, run and attach;
Android by DIL's recipe (`lldb-server` under `run-as`, `debug.dil.wait`).

Tests: `tests\debugger-lines` (the `.dilmap` golden, and every marked line resolving in the
built probe's PDB) and `debugger\dap\tests\dap_session.py` (a scripted session through
rdil-dap), both in `tests\tooling.ps1`. `RDIL_DAP_TRACE` / `RDBG_TRACE` write every DAP
message to a file.

### The live inspector and hot reload

Every debug build (`build.ps1 -Debug`, `build.sh --debug`, rdbg's own builds) answers a
small JSON protocol on `127.0.0.1:47321` (`DIL_INSPECT_PORT` moves it; the next free port is
taken when it is busy), or on Android on the abstract socket `dil-inspect-<package>`, which
rdbg reaches with `adb forward` -- DIL's protocol, so DILdbg and DIL's
`tools/gaps2/inspect_probe.py` speak to an rdil app too. A release build has none of it:
rdilc's glue starts the server (`rdil_ui::inspect::install`) only when the build sets
`RDIL_INSPECT=1`, which the scripts do for a debug build, and every component then carries
its reflection. rdbg's **Inspector** tab is its client, connected while the app runs:

- the element tree, every element by its type, id and text, hidden ones greyed;
- a selected element's properties, with their types and where each comes from, and an
  editable one written by typing a value and Enter;
- **Pick**: tap an element in the app and it is selected (the app draws a frame round
  whatever is selected, and the tap does not reach the app);
- **Counts**: what the last frame's paint cache did, and every component on the screen.

**Reload** (Ctrl+R) keeps the app's state across a rebuild: every property's value is read
over the same channel, the app is stopped, built again and started under the debugger, and
the values are put back, a property renamed or retyped since starting fresh. **Reload on
save** does it whenever a `.dil` of the project is saved. It is a restart, not a swap: the
state the app keeps in Rust starts again. `tools/inspect/inspect_probe.py <pid>` speaks the
protocol from a script; `tools/inspect/rdbg_check.ps1` drives all of it (the protocol,
rdbg's Inspector, a reload) with no hands on the desktop.

Where it differs from DIL's: the counts are rdil's (its paint cache's replays, recordings
and culls, and the components), as rdil has no measure/arrange counters outside the
preview; and a list property is not offered (rdil's reflection has no lists yet, D83).

## Build integration

An app's `build.rs` calls `rdilc::build::app()`, a library of the same version as the
runtime crates the app links, so Cargo rebuilds what changed:

```
edit rdilc's sources  ->  rdilc rebuilds  ->  every .dil regenerates  ->  app relinks
edit an app's *.dil   ->  its build script runs again (rerun-if-changed) -> app relinks
```

Most apps call `app()` and the four `*_app()` platform calls, as `templates/app` does; see
[An app project](#an-app-project). `rdilc::build::queries()` and the like are for a crate
that compiles a `.qry` or a `.req` without any screen (a test suite, a library).

A picture named by a literal `source` needs no help — rdilc reads it and embeds it —
but one a run-time source names is a string nobody can see at compile time, so the file it
points at is packed because the build was told to: `assets` in
`[package.metadata.rdil]` lists folders packed whole. Each folder has to sit under the
folder of one of the `.dil` files, and its files are packed at their path relative to
that, which is exactly what a `source` spells:

```toml
[package.metadata.rdil]
assets = ["ui/images"]
#  ui/images/dot_on.png  ->  assets/images/dot_on.png  ->  source: "images/dot_on.png"
```

`icons` lists folders of SVGs: each is compiled at build time (`rdilc --compile-icons`)
into a table of paths keyed by their path relative to the `.dil`, linked in only when the
key is there. See [Vector icons](#vector-icons-svg).

The `file_provider` feature (rdil's FileProvider) and `result_activity` (the
activity-result bridge behind [picking files](#picking-files-filedialog-and-the-camera))
go into the APK's own classes.dex. The FileProvider's `<provider>` entry is merged into
the manifest by the build, so the app declares nothing for it. `result_activity` is not
merged: the app declares its `<activity>` itself (see `DilResultActivity.java`'s own
comment).

The `sql` feature builds the SQLite amalgamation and `rdil_sql` and links them in -- and
only then; see [rdil_sql](#rdil_sql) for the size. `zip` and `xml` are features of their
own too, costing nothing until named.

The `regex` feature links the regular-expression parser and interpreter, so `RegExp()`
may take a pattern made while running (`regex_unicode` adds `\p{...}`). A pattern written
out is compiled to Rust and needs no feature; see
[Regular expressions](#regular-expressions).

To read what rdilc wrote for one file, without a build:

```
rdilc --emit-rust scratch/main_screen.rs ui/main_screen.dil
```

### Versioning an app

The version lives in the app's `Manifest.json` (`"version": "1.4.2"`, and optionally
`"version_code"`; see the Manifest.json table under Windows), and every platform reads it
from there. `version_name` and `version_code` in `[package.metadata.rdil]` win over it.
Left out, the code is the manifest's `version_code`, else `major*10000 + minor*100 +
patch` (`0.2.0` is `200`, `1.0` is `10000`), so an app whose Manifest.json says
`"version": "1.4.2"` gets versionName `1.4.2` / versionCode `10402`. The crate's own
Cargo `version` is not the app's.

`build.ps1` passes the pair to `aapt2 link --version-name/--version-code`, which
**overrides** the manifest, so the manifest need not carry them and cannot disagree. An
app that shows its version in the UI takes it from the build: `env!("RDIL_APP_VERSION")`
and `env!("RDIL_APP_VERSION_CODE")`, which `rdilc::build` sets for the app's own Rust,
rather than typing it twice.

### The target SDK, translations and the build id

`target_sdk = <n>` in `[package.metadata.rdil]` pins the APK's `targetSdkVersion`;
`build.ps1 -TargetSdk <n>` does the same from the command line and wins over it. Without
either, the target is the newest numbered platform installed under the SDK's
`platforms\`, so two machines with different SDKs build different APKs -- pin it for a
release. `build.ps1` links against that platform's `android.jar` when it is installed
(else the newest, which knows every older attribute) and refuses a level above the newest
installed or below `minSdk`. Ignored off Android.

`translations = ["i18n/pt_BR.po", ...]` (with the `translations` feature) compiles each
`.po` into a catalog registered at start, on every platform; the stem is the language
(`pt_BR.po` is `pt-BR`). See [Translations](#translations) for writing the `.po`.

Android builds link with `-Wl,--build-id=sha1`: the note is a hash of the output (the
same sources give the same id) and costs 36 bytes, and it is what Play, `ndk-stack` and
Crashlytics pair a crash with the symbols zip by. A Rust panic in a release build aborts
(`panic = "abort"`); its message, with the location, is in logcat.

### The app's name, and folders shipped beside it

A build is named after the crate's `[package] name` -- `out\<app>-win64`, `out\<app>.apk`
-- and the exe's own name is the manifest's `id`.

What an app needs beside its executable at run time -- programs it starts, read-only
data it finds where it is installed -- is shipped by DIL's `dil_ship()`:

```rust
// Not in rdil yet: DIL's dil_ship(), a folder copied beside the Windows exe (owed). The
// modules that ship files of their own (pdfium.dll, FFmpeg's DLLs, OCR models) are
// copied by build.ps1.
```

### Shipping to Play: the App Bundle

Play takes new apps as Android App Bundles. `build.ps1 -Aab` (`build.sh --aab`)
writes one beside the APK, from the same build:

```
.\build.ps1 samples\links -Aab            # out\links.apk, out\links.aab, out\links-native-debug-symbols.zip
.\build.ps1 samples\links -Aab -Armv7     # ...with an armeabi-v7a lane beside arm64-v8a
```

The APK's content is linked again with `aapt2 link --proto-format`, laid out as
bundletool's base module, built with `bundletool build-bundle`
(`tools/android/BundleConfig.json`: native libraries compressed as in the APK,
fonts stored, split by ABI only) and jar-signed. It needs **`BUNDLETOOL_JAR`** (the
`bundletool-all-<version>.jar` from github.com/google/bundletool/releases, about
32 MB, not kept in the repository) and a JDK. Ordinary builds stay APK-only.

The bundle carries arm64-v8a, which Play accepts on its own; `-Armv7` (`--armv7`)
builds the project a second time for armeabi-v7a and
puts that `libmain.so` in both the APK and the bundle, for old 32-bit phones. An
app that always ships both says so in its `AndroidManifest.json`
(`"abis": ["arm64-v8a", "armeabi-v7a"]`), and every build of it has both lanes.

`<app>-native-debug-symbols.zip` holds each lane's unstripped `libmain.so` as
`<abi>/libmain.so`, which is what Play Console's "native debug symbols" upload
takes, so crash reports show function names.

Everything is signed with `keys\debug.keystore` unless **`RDIL_KEYSTORE`** names your
release (or upload) keystore, with `RDIL_KEY_ALIAS`, `RDIL_STORE_PASS` and
`RDIL_KEY_PASS`: the APK and the bundle alike. To try a bundle on a phone the way
Play would serve it:

```
java -jar %BUNDLETOOL_JAR% build-apks --bundle=out\links.aab --output=out\links.apks --mode=universal --ks=keys\debug.keystore --ks-pass=pass:android --ks-key-alias=androiddebugkey
```

Play Feature Delivery (dynamic modules) and in-app updates are not built.

## What this costs on the device

rdil's release build is cargo's release profile (`Cargo.toml`): `opt-level = "z"`,
fat LTO, one codegen unit, `panic = "abort"`, stripped. On every platform the standard library
is built again for it (`-Zbuild-std` with `panic_abort` and `optimize_for_size`), so
nothing of unwinding or of C++'s exception machinery is carried: a panic aborts, and its
message, with the file and line, is in logcat. An unused part stays out because nothing
reaches it: a module is a crate a feature turns on, and the linker drops what no code
calls (`tools/size/README.md` has how to measure it, and how a part is kept out).

Against DIL, built from the same working tree (`SIZES.md`, 2026-12-11; release, stripped):

| app | DIL | rdil | rdil / DIL |
|---|---|---|---|
| blank, Android `libmain.so` (arm64-v8a) | 634,424 | 665,680 | 1.05 |
| blank, Android APK | 385,241 | 450,777 | 1.17 |
| multiwin, Android `libmain.so` | 1,015,256 | 1,155,024 | 1.14 |
| blank, Windows exe (x64) | 866,304 | 924,160 | 1.07 |
| blank, macOS x86_64 | 757,504 | 887,872 | 1.17 |
| blank, Linux x86_64 | 890,512 | 1,340,512 | 1.51 (not yet profiled) |

What is left: generated code is about 2.2 times DIL's (a property handed to a child is a
lease, a compare and a store where DIL stores through a pointer), and the APK compresses a
little worse. `tools/size-report.ps1` breaks an app's binary into its parts.

An app that wants readable stacks from a release build says so:

```toml
# Cargo.toml: panics with readable names in a release build -- symbols are kept in
# out\<app>-debug-symbols\ by a -Debug build, and the release-sym profile keeps line tables
[profile.release]
debug = "line-tables-only"
```

## Known limits

- **How deep and how long.** rdilc refuses, in words, what it and the Rust
  compilers after it cannot take: nesting past 200 levels of the parser (about
  100 pairs of parentheses or nested calls, 200 elements one inside another)
  and statements more than 60 deep; one expression of more than 5000 operators
  in a row, or of more than 5000 members, calls and indexes one after another
  (`a.b.c...`, `s.trim().trim()...`), an `if` with more than 5000 `else if`s or
  a `switch` with more than 5000 cases; a chain of more than 400 `?:`. A
  ShaderEffect's own code has limits of its own: 1000 levels of its parser
  (about 500 pairs of brackets, 1000 blocks one inside another or `else if`s)
  and 5000 operators in a row. The chains are written to Rust in a
  row rather than nested, so their length is not its nesting, and a long `else if`
  is written as ifs one after another for that reason. (These are DIL's limits, kept so
  a file builds the same for both; rdilc itself runs on a 256 MB stack:
  `rdilc/src/stack.rs`.)
- **Grids are modelled coarsely.** A read of a GridLayout child's geometry
  depends on every child of that grid, so a chain through a grid can be charged
  more layout passes than it strictly needs.
- A length a handler assigns is converted to pixels when it is assigned, so it
  does not follow a later change of display density. A ScrollView's `offset` has
  always behaved this way.
- One component a frame hears input: the first frame helper to run takes the
  frame's events, so a second rdil region drawn in the same frame hears none.
- `Accessible.role`'s literal `Accessible.Word` form must be the assignment's
  whole value; inside a ternary or any other expression it is an unknown name,
  and a plain string ("CheckBox") has to carry it instead -- see "Accessible".
- `Screen.width` and `height` are the room the window lays out in, not the
  monitor's size (that is the window's `screen.width`). A screen's manufacturer
  is the three-letter PNP id from its EDID, not the company's name. A Wayland
  window cannot be moved to another screen -- assigning `screen` does nothing
  there, and an Android activity is not moved off its display.
  `Screen.pixelDensity` comes from Android's density bucket (440, 480 dpi), not
  the panel's measured dots per inch.
- A `persist` property animated every frame writes the settings file every
  frame.
- A StackView on a page that is not shown still pops.
- A route's default is a literal, an enum's value or `{}` for a struct, so a list
  parameter cannot be optional; `Nav.current` notices a stack hidden by something
  else only at the next stack change.
- `Clipboard.data()` and `setData()` carry text; a binary type round-trips
  only where its bytes are valid UTF-8.
- Popups shown in windows of their own take no drops, and phones take none
  from other apps (a share sheet is how they hand things over). A drag going
  out carries no picture -- the cursor says where it is -- and no
  `Drag.supportedActions`: it is always a copy.
- Windows has no share target (that needs a packaged MSIX app): "Open with" and
  the command line are how a file reaches a Windows app.
- A recording is made again whenever its subtree's drawing changes, so a
  static subtree (rdilc's) that changes every frame is recorded every frame -- a
  little slower than painting it would have been; a cache made on the fly is let
  go after four. A subtree drawn under a rotation or a scale is never recorded.
- Partial redraw has run on Android and Windows; the Linux, Vulkan and Metal paths are
  written and not yet run, and the Apple hosts' OpenGL fallback draws whole frames
  (see [Partial redraw](#partial-redraw)).
- `visible` is inherited when it is *read*: a binding reading
  `x.visible` sees false while anything holding `x` is hidden, or while `x` is
  a page its StackLayout is not showing. Writing it still writes that item's
  own flag, so a page keeps the `visible` it was given while it waits its
  turn, and `laid_out()` -- what layout asks -- is the item's own flag too.
  Reading an *instance's* `visible` (`card.visible`, where `card` is another
  component) is the exception: it reads that component's root item's own flag,
  and is not polled.
- A Shortcut's `context` is `Dil.WindowShortcut` or `Dil.ApplicationShortcut`; rdil has
  no widget or item context. A sequence of several presses (`"Ctrl+K, Ctrl+C"`) has
  at most four, and 1.5 s between them.
- On Android a hardware key's `text` is what a US keyboard types; an editor with
  focus types through the input method instead.
- A TextInput or a TextEdit whose size follows its content is not laid out again
  as it is typed into. Give it a size, or bind one to `contentWidth` or
  `contentHeight`, as `height: contentHeight` does.
- A TextEdit does not scroll itself, and Tab moves focus
  rather than typing a tab.
- `on<Property>Changed` on a built-in element inside a repeated block, a
  delegate or an inline Component is refused unless the runtime reports that
  property by itself (a handler's `active`, a Flickable's `contentY`, a
  TextInput's `text`): bind a property of the block's own element to it and
  watch that. A watch runs once a frame, with the value the frame ended on, so
  a value that moves and comes back within one frame is no change.
- The selection bar's words are English; they are not translated.
- Identifiers are camelCase. `-` is subtraction, so kebab-case names do not work.
- A nested ListModel role is changed by setting the role, not through the row
  `get(i)` gives, which is a copy.
- A Repeater's `onItemRemoved` and `onObjectRemoved` see only the index: the copy
  is gone by then.
- A view's content size is an estimate until every row has been measured, and
  rows are measured along the view only: a delegate's size across it is its
  own. `highlightResizeVelocity`, `highlightRangeMode` with a GridView's lines
  of different rows, and `keyNavigation` beyond the arrow keys are not there.
- A section is a field of struct rows; a view over an int or a list of plain
  values has none.
- A view's `add` transition starts its row where it goes unless an animation says
  `from`; `move` and the displaced ones start from where the row was shown.
- A size change lays out the element, what holds it up to the root, and
  whatever those move -- a sibling that only moved is shifted, not laid out
  again -- but not the pages a StackLayout is not showing. Anything that reads
  geometry recomputes when it moves. A hidden page's geometry is where it was
  last laid out.
- The inspector measures what a copy holds on the heap for a view's copies only,
  and only in the preview; other blocks show their copies' own size.
- A PathView has no `onMovementStarted`, `onFlickEnded` or the other signals of
  its motion -- `moving`, `flicking` and `dragging` are read by bindings -- and
  its path has no `PathCurve`, `PathAngleArc`, `PathPolyline` or
  `PathMultiline`. Its highlight has no attributes of its own.
- A TableView's selection is the view's own, not an ItemSelectionModel an app makes
  and hands over; `alternatingRows` only sets what a delegate reads as `alternate`
  (the view paints nothing); `resizableColumns` and `resizableRows` do something on
  a header view only; `AnyKeyPressed` opens the editor but the key is not typed into
  it; and Return and Escape in an editor are the table's (commit, give up), so the
  editor's own `onAccepted` does not run. A header over a `table<T>` numbers its
  columns rather than asking the model for titles.
- A TreeView keeps what is selected by row, so rows collapsed over a selection lose
  it. A node moved in a `list<Node>` the view follows by reset shows collapsed unless
  the view has `expandKey`; a `tree<T>` keeps it when the app says `moved()`.
  `expandToPath` and `rootPath` take a path of child indexes, not a model index.
- A DelegateModel's `parts` give each view a delegate of its own, not one shared
  among them: state a part keeps is that view's. Its `rootIndex` is
  a path of child indexes into a `tree<T>`, which `modelIndex(i)` and
  `parentModelIndex()` give; a table is not a DelegateModel's model. A row's
  groups changing are reported by `onChanged`, not a move of its own between them,
  and the source moving its rows puts them back in its order. A delegate's `index`
  is its row among those the view shows.
- An ObjectModel's items cannot read `parent`, which is the model rather than
  the view, nor `ListView.isCurrentItem`; the model cannot be changed while
  running, and one ObjectModel is shown by one view.
- A handle to a copy of an inline Component names the class `create` makes; a
  Loader's or a Repeater's copy of the same Component is another class, so
  `as note` on one names nothing.
- A container whose child list is rebuilt because it holds a block puts what
  was created into it back at the end, in order, whatever index it was
  created at.
- Created instances are counted in the preview's inspector when they are in
  the screen's containers or in those of what it created; ones created into a
  container inside a block's copy are not listed yet.
- A binding reading another instance's derived property through a handle is not
  possible, and a statement reading one gets its last recomputed value: a
  function that changes what it depends on is not followed by a recompute
  until the frame's.
- A string inside an interpolation hole is written in the other quote, or in
  the same one escaped (`"{ok ? 'yes' : \"no\"}"`): an unescaped quote of the
  same kind ends the string around it.
- String indexes count code points, not JavaScript's UTF-16 units, so an emoji
  is one index rather than two; `characterCount` counts grapheme clusters.
  `normalize` has NFC and NFD, not NFKC or NFKD.
- A regular expression gives up after four million backtracking steps. One built
  while running needs the `regex` feature, and `regex_unicode` for `\p{…}`; a group
  name may not repeat, even in different alternatives (ES2025 allows that); there
  is no `d` flag (`indices`); a group that took no part reads `""`, not
  JavaScript's `undefined`.
- A layout has no background of its own; put a `Rectangle` behind it or
  rely on the GL clear colour.
- A binding reading a property a control works out from input -- a Button's
  `pressed` or `down` -- sees it in the frame after the finger moved: what an
  instance changes by itself reaches whoever holds it through a poll.
- The enums a value can be worked out for are the ones that are one name for
  one value: alignments, `echoMode`, a TextEdit's and a Text's `wrapMode`,
  `elide` and `fillMode`. A mask (`inputMethodHints`, `acceptedButtons`), a
  value rdilc compiles into something else (`textFormat`, a Shortcut's
  `sequence`) and anything naming an element stay written out.
- An enum is bound into an element, not aliased out of one: `property alias
  echoMode: field.echoMode` is an error, since reading it back would have to
  name the value again. A component declares a string and binds it in.
- A Switch is toggled by a tap, not by dragging its thumb, and a Dial has no
  `Dial.Horizontal` -- a finger anywhere on it sets the angle.
- A SpinBox's `editable` field is read when it loses focus or on Return; its
  `validator`, `textFromValue` and `valueFromText` are the ones described with it.
- A component cannot take a built-in element's name, `Item`, `Row`, `Column`,
  `Flow`, `Grid` and `StackLayout` included, and its base is a built-in element:
  a component built on a control holds one instead (`Notes : Item {
  ApplicationWindow { ... } }`).
- An anchor to a sibling that is not visible uses where that sibling was last
  placed.
- In a box layout, `Layout.alignment`'s flag along the layout has no effect.
- An anchor line read back says only whether the edge follows a line; it cannot
  be handed to another anchor (`anchors.left: other.anchors.left`).
- A Timer on a hidden StackLayout page keeps ticking while everything else on it
  waits.
- Without `text_bidi` (see [Complex text](#complex-text)) a line is laid out left to right
  whatever its script. With it, Thai, Lao, Khmer and Myanmar break only at spaces, and a
  field's wrapping counts each character's own advance.
- 12-bit JPEG and arithmetic coding are refused by name, and so are interlaced
  PNG and APNG (an APNG shows its first frame, as a PNG). WebP, AVIF and HEIC
  need their features (`image_webp`, `image_avif`, `image_heic`).
- HEIC is the platform's: on Windows it needs the Store's HEIF and HEVC
  extensions and draws without its alpha plane, its 4:2:0 colour upsampled
  WIC's way and a 10-bit picture converted WIC's way; on Android it needs
  Android 9; on Linux there is none.
- A tiled Image stops tiling and stretches once the tiles would exceed 4096
  quads: a one-pixel tile over a screen is not what anyone meant.
- `sourceSize` is a bound the decoder rounds to what it can reach cheaply — a
  JPEG scales its IDCT by halves and a picture is then box-filtered by powers of
  two — so what comes out is at least the size asked for, not exactly it.
- A texture is shared by every Image naming the same source at the same
  `sourceSize`. What shipped with the app is never freed; what was found while
  running (a path, a `file://` URL, a provider) is dropped least recently shown
  first once the decoded pixels of those pass the budget (64 MB), and never
  while an Image shows it. A file replaced under the same path is not noticed
  while its old picture is held.
- A picture landing from a worker marks every binding that reads geometry dirty
  at once, rather than only those the picture could have moved.
- A contour whose points are collinear, or nearly, can still defeat the ear
  clipper; it fans what is left rather than looping, so the result is drawn but
  wrong. At the default `miterLimit` a hairpin's miter is also cut back, which
  keeps it from reaching off the screen; a limit written out is exact.
- A Shape's `asynchronous` and `vendorExtensionsEnabled` mean nothing here, and
  `preferredRendererType` only says whether its fills are drawn by stencil and
  cover (`Shape.CurveRenderer`, see [Shapes](#shapes)), and a `PathPercent` inside a ShapePath is ignored (it is a
  PathView's). `PathText` draws one glyph per code point, kerned but not shaped.
- One `layer.effect` kind per layer: chain effects with MultiEffect. One
  ShaderEffect per element. MultiEffect's `shadowScale` is taken and the shadow is
  the element's own size.
- A blur reaches at most 384 pixels (24 steps on a copy a sixteenth the size); a
  wider `layer.radius` is drawn at that width.
- An element in perspective is drawn back as a 16 x 16 grid, so its picture is
  exact at the grid's corners and interpolated between them; a `layer.blendMode`
  that reads the backdrop does not follow the projection.
- A Canvas's `getImageData`, `toDataURL` and `save` called while a Vulkan or Metal
  frame is being recorded -- inside `onPaint` there -- give empty pixels; call them
  from a handler. Text drawn with a gradient or a pattern style is drawn in the
  gradient's first colour; `strokeText` ignores `maxWidth`. A gradient's or a
  line width's response to a skewed or unevenly scaled transform is approximate,
  and the Porter-Duff composite modes act on what is drawn,,
  not on the whole Canvas.
- A layer's cache key includes texture ids but not what is in them. A texture's
  contents never change under the same id today -- glyphs are never moved within
  the atlas and pictures are never replaced in place -- and anything that starts
  doing so has to change the id.
- Layout only measures what changed (see [Incremental layout](#incremental-layout)),
  but a picture landing still recomputes every binding that reads geometry, so
  that frame lays out more of the screen than the picture moves. A moved subtree
  that holds a Flickable, a view, a PathView or a MultiEffect is arranged again
  rather than shifted.
- A page pushed by name is named by a literal: a name worked out while running
  (`push(pages[i])`) is not one -- the Navigator's routes are how a page is
  picked by data. `Dil.createComponent()` and creating from source text are not there:
  what is created is a component rdilc compiled.
- A SwipeView's pages are sized in pixels, again whenever the view's size or
  the phone's density changes; the preview's zoom is neither, so after a zoom
  the pages keep their old width until the window is resized.
- In the preview, the panel is a second rdil screen in the same process: a
  picture it loads makes the previewed screen read its geometry again, and the
  inspector's measure and arrange counts include the panel's. `--no-panel`
  shows the screen's own.
- A `SplitView`'s panes are not a layout's children, so `Layout.preferredWidth`
  on one does nothing; use `implicitWidth` or `implicitHeight`.
- A `<=>` link is two values kept in step once a frame, not one shared value:
  a change made inside an instance reaches the other side in the frame it was
  made (the recompute after the watches carries it), but a chain of links
  through components nested inside each other may take a frame per level. Rust
  reading both sides between frames can see them differ. A row of a `model<T>`
  cannot be linked, and neither can the geometry the layout decides.
- Of `rdil_net`, only a `.req`'s `Request { }` and `WebSocket { }` are
  elements; the rest is reached through `native { }` and `bind`.
- The HTTP cache is private and keeps one variant per URL; only GET is served
  from it, and a request with a `Range` or a validator of the app's own
  bypasses it. A WebSocket offers no `permessage-deflate`, and on Windows no
  ping of the app's own.
- The connection pool, keep-alive and whether HTTP/2 is used are the
  platform's: `HttpURLConnection` on the phone, WinHTTP in the preview. rdil
  neither asks for them nor reports which was used.
- On Android a request that carries proxy credentials goes over rdil's own
  HTTP/1.1 client (one exchange per connection, no HTTP/2), and NTLM is rdil's
  own: there is no Kerberos. A proxy that wants a body sent again cannot have
  one from a drained `BodySource`.
- A response body is a `String` unless it is streamed, so a body bigger
  than memory needs `on_chunk` or `download_to`. `Response::json()` parses that
  string, so a JSON document is held twice while it is being parsed;
  `json::stream_elements()` does not.
- On Windows a certificate pin is checked right after the handshake (before any
  byte of the request) rather than inside it, since WinHTTP has no hook there;
  on Android it is inside. A custom CA replaces the system store for that
  request rather than adding to it.
- The public suffix list is the one compiled in; `tests/net-http/gen-psl.py
  --fetch` updates it. A request with no `cookie_jar` uses the process's jar.
- On Android `rdil_net::status()` is a two-second poll while the app is on
  screen -- the platform offers nothing an app without a dex class may hear --
  so a change can be up to two seconds old, and none at all is noticed while
  the app is in the background: it is re-read on the frame it comes back.
- `rdil_json::parse()` builds a whole document in memory (the streamed forms
  do not); there is no schema, and JSON Pointer is only `ElementStream`'s.
  `parse()` is recursive, so `Options::max_depth` (128) is what a deeply nested
  document meets. A number is an `int64` or a `double`; there is no arbitrary
  precision, and a `to_int()` of a double truncates.
- A Window's `flags` are read when it is shown, not while it is up.
- A popup in a window of its own is a rectangle: what its content draws outside
  its frame -- a shadow -- is cut off, and its corners are the window's (small
  rounded ones on Windows 11) rather than its background's radius. It is
  placed and measured at the scale of the window it came from.
- A property watch (`onHoveredChanged`, `onPressedChanged`) sees the value a
  frame ended on, in a Window or a popup's window as anywhere: a pointer that
  enters and leaves within one frame is no change to it, though `onEntered`
  and `onExited` both run.
- `rdil-preview --test` (running a `TestCase` suite inside the preview's own window,
  visibly and steppable) is not built, as in DIL. A suite runs headless today, on the
  desktop through `cargo test` / `tests\rdil-test.ps1` or on the phone through
  `tests\rdil-test-device.ps1`.
- An inner id read in a `TestCase` (`sp.saveButton.enabled`) sees the
  element's declared properties plus its own `enabled`, `visible` and
  `opacity` flags, not the inherited "effective" enabled. (`SignalSpy`,
  `fuzzyCompare`/`ignoreWarning`, typed action targets and type/property/
  combinator selectors are all built -- see Testing above and `tests/proof`.)

### What rdil does not have yet

DIL has these and rdil does not, yet:

- an iOS and iPadOS host ([Building for iOS and iPadOS](#building-for-ios-and-ipados));
- the data-layout fuzzer of DIL's dyn suite.

## Licence

rdil is released under the MIT License ([`LICENSE`](../LICENSE)): use it in any app, open or closed, and
change it as you like; keep its copyright and licence notice with what you ship (an app's
licences screen, about box or documentation).

The third-party code and data it carries or fetches keep their own licences, listed in
`third_party/NOTICE`, with what an app that uses each one ships. Most need only their notice;
shine (`mp3enc`, LGPL 2.0), FFmpeg (`VIDEO`, LGPL 2.1, shared), the Public Suffix List
(MPL 2.0) and the Hungarian and Latvian hyphenation patterns (MPL, LGPL or GPL) ask more, as
the notice says. The Zed extension and the tree-sitter grammars in
`zed/` are MIT too, under their own manifests.
