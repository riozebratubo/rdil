# 3. The language

## Two dialects, one compiler

rdil's native syntax has some Slint-flavoured forms (`animate`, `for i in 0..n`,
`width: fill`, `-> type`, `"{x}"` interpolation). But since the *QML parity*
work, rdil also accepts QML's and JavaScript's own forms. **When porting, write
the QML form** — it's what you have, and it works. Both can be mixed in a file.

| you write in QML | rdil native equivalent | notes |
| --- | --- | --- |
| `signal picked(int which)` | `callback picked(int)` | same thing, both accepted; Qt 6 typed params too |
| `` text: `${a} of ${b}` `` | `text: "{a} of {b}"` | both accepted |
| `Repeater { model: n; ... }` | `for i in 0..n { ... }` | both accepted |
| `states: [ State {...} ]` | `states [ open : {...} ]` | chapter 7 |
| `Behavior on width { NumberAnimation {} }` | `animate width { duration: 250ms }` | chapter 7 |
| `function f(a, b) { return a + b }` | `function f(a: int, b: int) -> int` | types may be left out (inferred from first call) |
| `var x = 1` / `const y = 2` | `let x = 1` | `var`/`const` are `let` |
| `RowLayout` / `ColumnLayout` | `HorizontalLayout` / `VerticalLayout` | both accepted; note different default spacing |

The examples in this guide use the QML forms unless a rdil-only feature is the
point.

## Components

```qml
// QML: file Badge.qml
import QtQuick
Rectangle {
    property string label: ""
    radius: 8
    Text { text: label }
}
```

```dil
// DIL: a named component in any file
Badge : Rectangle {
    property string label: ""
    radius: 8
    Text { text: label }
}
```

- No `import QtQuick`, `import QtQuick.Controls`, ... — the controls and
  elements are available without imports. (If your QML has them, `rdilc` accepts
  and ignores the Qt module imports.)
- `Name { ... }` alone means `Name : Item { ... }`.
- A component can be **based on another component or a control**:
  `LibraryDialog : Dialog { ... }`, to any depth, done at compile time
  (no second object, no virtual call). What you write inside goes where the base
  puts what is written inside an instance (its `default property`). A handler on
  the root of a signal the base declares runs *after* the base's.
- A component can't take a built-in element's name (`Item`, `Row`, ...), and
  its base can't be a built-in element other than by the `Name : Item` form.

## Properties and types

```dil fragment
property int    taps: 0
property real   ratio: 0.5
property bool   on
property string title: "Hello"
property color  accent: "#7a5af0"           // also "steelblue", "transparent"
property Mood   mood: Mood.Calm             // an enum
property Stats  stats                       // a struct
property list<int> history: [3, 1, 4]
property map<string, int> counts            // typed replacement for `var` objects
property date when: Date.ymd(2026, 8, 21)   // month is 0-based, as JS
```

| QML | rdil |
| --- | --- |
| `int`, `real`, `double`, `bool`, `string`, `color` | same (`double` accepted) |
| `var`, `variant`, `QVariant` | **none** — pick a real type; `struct`, `list<T>`, `map<K,V>` |
| `url` | `string` |
| `point`, `size`, `rect`, `font` | same |
| `date` | `date` (one 12-byte value type with its time zone; JS names) |
| `list<Item>` / `var` list of objects | `list<Struct>` / `list<Card>` (handles) |
| Q_ENUM from C++ | `enum` in a `.dil`, or in a `native` declaration |
| `alias` | `property alias caption: heading.text` |
| `Q_GADGET` value type | `struct` (or `native struct` for one you own) |

Details worth knowing:

- **`real` never narrows to `int` on its own.** Assigning a `real` to an `int` is
  an error in native rdil; the QML conversions that Qt makes silently (number →
  string, real → int by truncation, anything → bool by truth, string → number,
  string → colour) are applied *where a value is given* — bindings, arguments,
  returns — when you write the QML form. Use `Math.floor/round/ceil/trunc` to be
  explicit; they return `int`.
- `/` always produces a real. `%` has the sign of its left side.
- Structs and lists are **single values** to the dependency graph. Changing a
  field or an element dirties everything that reads *any* part.
- An index out of range reads the default value and writes nothing (no crash);
  the preview records it with the `.dil` line.
- Inside an `if`, `while` or `for` *header*, a struct literal needs parentheses.
- Identifiers are camelCase; `-` is subtraction.
- `persist property int page: 0` saves the value across process death
  (chapter 9). Not in QML — this replaces `Settings { property alias ... }`
  for the common case, though the `Settings` element also exists.

Property names become generated getters/setters, so they can't be Rust keywords
or one of `root, build, create, destroy, type_name, type_info, resolve, dirty, up, self`.
`rdilc` says so.

### Two-way binding: `<=>`

Not in QML, and the one place a Qt developer reaches for `Binding {}` + a
`Connections` pair:

```dil
Pager : Column {
    id: root
    property int page: 0
    property string title: ""
    TabBar   { id: tabs;  currentIndex <=> root.page
               TabButton { text: "One" }  TabButton { text: "Two" } }
    SwipeView { currentIndex <=> tabs.currentIndex; Item { } Item { } }
    TextField { text <=> root.title }
}
```

It's compiled onto ordinary bindings + watches, so it's "two values kept in step
once a frame". It can't link `x/y/width/height` of a built-in element, a
computed property, or a row of a `model<T>`.

## Bindings

Same as QML: `width: parent.width / 2`, `color: on ? "red" : "blue"`. The
differences:

1. **Static analysis** decides the dependencies. A binding can read anything it
   names by id or scope — but everything it reads has to be nameable at compile
   time.
2. **Blocks as bindings** are accepted (`x: { let v = a; return v * 2 }`).
3. **A handler assigning a derived property replaces its binding** (QML's rule).
4. Scope lookup goes **outwards** through enclosing elements, as in QML.
   `parent.fn()` and `parent.parent.fn()` work.
5. **Functions used in bindings must be pure.** A function that writes (assigns
   a property, emits a signal — itself or through calls) can be called only from
   a handler. Recursion is an error.
6. Bindings **cannot change layout mid-evaluation** in surprising ways: `rdilc`
   counts the layout passes a screen needs and rejects cycles at build time.

## Functions and statements

```qml
Counter : Text {
    property int taps: 0

    function plural(n: int) -> string {
        if (n == 1) return "1 tap"
        return "{n} taps"
    }
    function bump() { taps = (taps + 1) % 10 }

    text: plural(taps)
    onClicked: bump()
}
```

The JavaScript you can use is a real subset, compiled to Rust:

- **Statements:** `let/var/const`, `if/else` (braces optional), `while`, `for (;;)`,
  `for i in 0..10`, `switch` (no fall-through between non-empty cases),
  `break/continue/return`, `x++`, `x += 1`, arrows `v => ...` and
  `(a, b) => {...}`, template literals, single-quoted strings.
- **Functions:** `String(x)`, `Number(x)`, `parseInt/parseFloat`,
  `Math.*` (min/max variadic), `console.log/warn/error/info/debug`
  (stderr / logcat), list `push`/`concat`/`append`/`removeAt`/`clear`/
  `indexOf`/`includes`, JS-style string methods (e.g. `padStart`,
  `localeCompare`; code-point indexed — the reference's *Strings* section lists
  the full set) and compiled `RegExp` (chapter 9).
- **No closures**, no objects/dictionaries as values, no `this` (a `this` in a
  popup context is accepted), no `Qt.binding()` at run time, no `try/catch`,
  no `async`, no prototype tricks.
- A local is typed and block-scoped and becomes a Rust local.
- A statement after `return`/`break`/`continue` in the same block is an error;
  so is a typed function whose end can be reached without returning.

### Native Rust in a function or handler

The escape hatch that replaces "call the QObject":

```dil
TitleHash : Column {
    id: page
    property string title: "rdil"
    property int taps: 0

    function titleHash() -> int reads(title) native {
        let mut h: u32 = 2166136261;
        for b in self.title().bytes() {
            h ^= b as u32;
            h = h.wrapping_mul(16777619);
        }
        (h & 0x7fff_ffff) as i32
    }
    ScrollView { id: list; height: 100 }
    Text { text: "{titleHash()}"; onClicked: native { self.set_taps(0); let id = self.list_item(); self.cx().tree.set_scroll_offset(id, 0.0); } }
}
```

`self` is the component's native view (properties by `x()` / `set_x()`, `self.cx()` the
context), and each element with an `id` is reached by `<id>_item()` (its item) or `<id>()`
(its runtime part); a held component's own properties go through `<id>_with(..)`. Details — and the crucial `reads(...)` clause —
in chapter 8.

## Signals, handlers and lifecycle

| QML | rdil |
| --- | --- |
| `signal bumped(int count)` / `onBumped: ...` | same |
| `onXChanged: ...` on the component's root | same; runs in the frame the value *really* changed |
| `Component.onCompleted` / `onDestruction` | same, on any element; `onDestruction` may read/emit/call native but **not assign** |
| `Connections { target: t; function onPicked() {} }` | same, incl. Qt 6 form; also on globals |
| `Timer { interval; repeat; running; onTriggered }` | same (no room in layouts, driven by the frame clock) |
| `Binding { target; property; value; when }` | `Binding { on: band.color; value: ...; when: ... }` — restores exactly when `when` is false |
| `Loader { sourceComponent }` | same; `source:` (URL) is **not** available — everything is compiled in |
| `Instantiator` | same (delegate is a Timer/Connections/etc.) |
| `Component { id: c ... }` | same; used by id in `delegate:` / `sourceComponent:` |
| `createObject()` | typed `Card.create(container, { serial: 1 })` returning a handle |

A watcher runs in the frame the value changed, after the recompute; what it
writes is recomputed in that same frame. A watcher that sets another off goes
round again, up to eight rounds.

`Component.onCompleted` runs in the first frame after the first recompute — for
a held component too.

## Units

- A **bare number is dp** (density-independent). Qt's logical pixels on Android
  are close to this. `px` after a number is a *device* pixel (`1px` hairlines).
- **`sp`** is dp × the system font-size setting: `font.pixelSize: 16sp` follows
  the user's font-size preference; `16` does not. (`property real fontSize: 14sp`
  is how the shipped Theme sets type.) `sp` is a real, not a duration or an int.
- **`%`** glued to a number is a fraction of the available extent, in `width:`
  and `height:` only: `width: 100% - 32`, `(100% - 32) / 2`. It must be linear.
  (`width: fill` and `height: fill` are the native spelling of "take the rest".)
- `duration` takes `ms`/`s` in native syntax (`250ms`), or a bare ms number in
  QML-style animation elements.
- `font.pointSize` is `font.pixelSize` (Qt 6 on Android draws a point as a dp of
  em — measured).

## Strings and interpolation

Text a person reads goes through `qsTr()`. Interpolation is `"{x}"`:

```dil fragment
Text { text: "{root.taps} taps, {root.frames} frames drawn" }
```

- Literal brace: `\{`.
- **A string literal cannot appear inside an interpolation hole** — the quote
  ends the string. Compute it into a `let` first.
- `+` joins strings and writes non-strings as interpolation would.

## Enums, structs, lists, maps

```dil fragment
enum Mood { Calm, Busy = 4 }              // enum class Mood : int

struct Stats {
    best: int
    moods: list<Mood>
    spot: point
}

Main : Item {
    property Stats stats: Stats { spot: point { x: 12, y: 34 } }
    function bump() {
        stats.best = stats.best + 1        // writes all of `stats` back
        history.append(taps)
        if (history.length > 5) history.removeAt(0)
    }
}
```

- Written `Mood.Calm`; interpolation prints the name. QML-style enums declared
  inside a component (`enum ClosePolicy { NoAutoClose = 0 ... }`) are read as
  `Popup.CloseOnEscape`.
- `map<K,V>`: `K` is int/string/bool. A missing key reads as the default. **No
  map literal**; make a scratch copy from an existing map and reassign it whole
  so bindings notice (`var a: map<int,bool> = active; a[n] = true; active = a`).
- Bit flags: `|` and `&` work on ints (Qt's flag constants) and alignments.
- A `native struct` is a Rust struct the app already owns (a `Q_GADGET`'s plain
  replacement); its listed field names must match the struct's fields.

## Globals (singletons)

QML singletons and context properties become `global`:

```dil
global Theme {
    property color accent: "#7a5af0"
    property real  radius: 10
}
global UI {
    signal settingsRequested()
    signal toast(string text, int severity)
}
```

- Readable from every component in the file; settable from Rust
  (`crate::theme::Theme::set_accent(cx, ...)`) and from handlers (`Theme.dark = true`).
- Properties can be bound to other globals; a cycle is a compile error.
- `readonly` global properties are a QML singleton's: handlers can't assign, Rust
  does — "what a Rust service publishes for the screens".
- **Global signals** are heard through `Connections { target: UI }`. A signal
  emitted between frames (from Rust, a network callback) is held and delivered as
  the next frame starts. A binding cannot emit one.
- A global's **function** may be `native` with `reads(...)`; and
  `reads(key id) notify paramChanged` gives **keyed reactive reads** (below).

The name `Theme` is reserved for the controls' Theme while you use the shipped
controls; use another name for your own palette global (or extend Theme's
properties through the style).

### Keyed reactive reads (no Qt equivalent)

For a global wrapping something with many independent values by key — synth
parameters, sensors:

```dil
native {
pub struct Controller { values: Vec<f64> }
impl Controller {
    pub fn param_value(&self, id: i32) -> f64 { self.values.get(id as usize).copied().unwrap_or(0.0) }
}
thread_local! {
    pub static CTRL: std::cell::RefCell<Controller> = std::cell::RefCell::new(Controller { values: vec![0.0; 128] });
}
}

global Synth {
    signal paramChanged(id: int)
    function paramValue(id: int) -> real reads(key id) notify paramChanged native {
        return CTRL.with_borrow(|c| c.param_value(id));
    }
}

Knobs : Column {
    property int paramId: 3
    Slider { value: Synth.paramValue(paramId) }
}
```

A hundred knobs cost a hundred key comparisons per frame, not a hundred
re-evaluations on every parameter write.
