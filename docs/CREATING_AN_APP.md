# Creating an app with rdil

This guide builds one app from an empty folder to something you could ship: a
habit tracker called **Habits**. Each step adds one idea to the step before it,
so by the end you will have seen how a rdil app is laid out, how data gets from
Rust to the screen and back, and the habits that keep a rdil codebase easy to
change.

<p align="center"><img src="images/creating-an-app/final-home.png" width="300" alt="The finished Habits app: a quote card, three habits with check boxes and streaks, and a New habit button"></p>

| | |
| --- | --- |
| **The finished app** | [`samples/habits`](../samples/habits) — build it, run it, read it |
| **Every step as it was** | DIL's `tools/docs-guides/creating-an-app/step1` … `step9`, each a complete copy of the app at the end of that step |
| **The reference** | [`REFERENCE.md`](REFERENCE.md) — every element and option this guide mentions is specified there |

What you need: the repository's toolchain set up as
[`docs/BUILD_ENVIRONMENT.md`](BUILD_ENVIRONMENT.md) describes (the Android SDK
and NDK, and Visual Studio for the desktop preview). No phone is needed until
you want to see the app on one.

## Contents

1. [What a rdil app is](#1-what-a-rdil-app-is)
2. [Step 1 — A project from nothing](#2-step-1--a-project-from-nothing)
3. [Step 2 — Components, callbacks and state that survives](#3-step-2--components-callbacks-and-state-that-survives)
4. [Step 3 — Moving the data into Rust](#4-step-3--moving-the-data-into-rust)
5. [Step 4 — Keeping it: SQLite through a `.qry`](#5-step-4--keeping-it-sqlite-through-a-qry)
6. [Step 5 — Pages and routes](#6-step-5--pages-and-routes)
7. [Step 6 — Time, threads and the platform](#7-step-6--time-threads-and-the-platform)
8. [Step 7 — The network: a `.req`](#8-step-7--the-network-a-req)
9. [Step 8 — Tests](#9-step-8--tests)
10. [Step 9 — Other languages](#10-step-9--other-languages)
11. [Architecture: the rules of thumb](#11-architecture-the-rules-of-thumb)
12. [Common mistakes](#12-common-mistakes)
13. [Where to go next](#13-where-to-go-next)

---

## 1. What a rdil app is

Five facts shape everything else in this guide. Keep them in mind and most of
rdil's rules stop looking arbitrary.

**1. `.dil` files are compiled, not interpreted.** `rdilc`, the rdil compiler,
turns every `.dil` file into a Rust module at build time. Each component becomes a
Rust type, each property a field with a getter and a setter, each function a method. There is no interpreter, no JavaScript engine
and no reflection on the device. A mistake that a scripting UI would show you
at run time — a misspelt property, a string where a number belongs, a call to
a function that does not exist — is a build error here, with a file and a line.

**2. The language is statically typed.** A property is an `int`, a `real`, a
`bool`, a `string`, a `color`, an enum, a struct, a `list<T>`, a `model<T>`
and so on, and it stays that type. Functions have typed parameters and return
types (rdilc can infer them, but writing them is the house style). This is why
the Rust side can trust the shapes it receives: a `struct HabitInfo` in a
`.dil` *is* a `HabitInfo` in Rust (in the module of its file), field for field.

**3. Bindings are worked out at build time.** When you write
`text: "{app.doneCount} done"`, rdilc records that this text depends on
`doneCount`. At run time, setting `doneCount` sets one bit, and only the
bindings that read it are recomputed — in the same frame. Nothing is
re-evaluated "just in case". The flip side: rdilc must be able to *see* what a
binding reads, which is why Rust called from a binding must declare what it
reads (`reads(...)`), and why a binding may not change anything (only handlers
write).

**4. There is one thread for everything the UI does.** Bindings, handlers,
timers, network callbacks and model notices all run on the frame thread. Work
of your own on another thread hands its result back through a poster. There
are no locks to take around UI state because no other thread is allowed to
touch it -- the compiler enforces it.

**5. An idle app draws nothing.** rdil renders on demand: a frame is drawn when
input arrives, when something animates, when a timer falls due, or when Rust
says something changed. A screen that sits still costs no CPU. Rust that changes
what is shown from *outside* a frame has to say so — the mechanisms in this
guide (posting, model notices, global setters) do that for you.

And the shape of the files, which the rest of the guide fills in:

```
samples/habits/
├── Cargo.toml             the crate, and the rdil features it opts into
├── build.rs               which .dil files make the app, compiled by rdilc
├── AndroidManifest.xml    the Android package, label and permissions
├── WindowsManifest.json   … and the same for Windows, Linux, macOS
├── main.rs                the Rust entry point: main() and dil_start()
├── android.rs             the same app as Android's libmain.so
├── app.rs                 the app's own modules (src/*.rs)
├── ui/                    the screens: .dil files, and routes.nav
├── src/                   the app's own Rust, and the declared .qry / .req files
├── i18n/                  translations (.po)
└── tests/                 the app's tests, on rdil Test
```

The guide follows a layering that every larger app has arrived at:

```
┌──────────────────────────────────────────────┐
│  screens (.dil)                              │  what is shown, and what was asked
│    read globals and models; call functions   │
├──────────────────────────────────────────────┤
│  globals.dil + bridge (.rs)                  │  the contract between the two sides
│    global properties, native functions,      │
│    row models, global signals                │
├──────────────────────────────────────────────┤
│  the app's Rust (store, engine, rules)       │  what is true; no rdil UI types at all
│    .qry / .req declared beside it            │
└──────────────────────────────────────────────┘
```

You do not need all three layers on day one. Step 1 and step 2 are screens
alone; step 3 is where the Rust arrives, and you will see why.

---

## 2. Step 1 — A project from nothing

`samples/blank` is the template every rdil app starts from. Copying it and
renaming four things is genuinely all a new app takes; this section writes the
files out in full so you know what each line is for.

### The files

**`Cargo.toml`** and **`build.rs`** say what the app is made of:

```toml
# Cargo.toml
[package]
name = "habits"
version = "1.0.0"
edition = "2024"
publish = false

[workspace]

[[bin]]
name = "habits"
path = "main.rs"

[[example]]                    # the same app as Android's libmain.so
name = "main"
path = "android.rs"
crate-type = ["cdylib"]
required-features = ["android"]

[features]
android = []

[dependencies]
rdil = "1"
rdil-ui = "1"
rdil-core = "1"

[build-dependencies]
rdilc = "1"
```

```rust
// build.rs
fn main() {
    rdilc::build::app(&["ui/habits.dil"], &rdilc::build::Options::default());
    rdilc::build::windows_app();
    rdilc::build::android_app();
    rdilc::build::linux_app();
    rdilc::build::macos_app();
}
```

- The crate is a workspace of its own; rdil's crates are reached by version (`rdil = "1"`),
  from the rdil installed under rdil-install's home, so the app folder can live anywhere
  (`build.ps1 -Project <dir>`).
- `rdilc::build::app()` compiles the screens (and every control they reach) into modules in
  the build's output; the `*_app()` calls write what each platform's package needs. The
  Android build makes `libmain.so` for a `NativeActivity` (the `main` example); on Windows
  an `.exe`; on Linux and macOS their programs. The desktop **preview** builds the same files.
- `app(&[...])` lists the screens. `main.rs` names the one it runs.
- Everything else rdil can do (SQL, Bluetooth, audio, accessibility,
  notifications, routes…) is a feature or an `Options` field you add later. An app
  that does not ask for a module links none of it.

**`main.rs`** is the Rust entry point on every platform:

```rust
// main.rs
include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));
include!(concat!(env!("OUT_DIR"), "/dil_host_app.rs"));

fn main() -> std::process::ExitCode {
    dil_start(|app| app.run::<habits::Habits>())
}
```

`dil_app.rs` is what rdilc generated: a module per `.dil` file; `habits::Habits` is the
component inside `habits.dil`'s. `run::<..>()` builds the screen and does not return
until the app closes. The screen is a *type argument* rather than an object you create
because building it is when its saved settings are read back, and that can only happen
once the platform is up — which `dil_start` arranges before calling you.

**`AndroidManifest.xml`** is copied from `samples/blank` with the package and
label changed (`com.example.dil.habits`, `Habits`). `android.app.lib_name` must
stay `main`. `build.ps1` reads the package, the label and the permissions from
it; rdil itself never does. **`WindowsManifest.json`** is its desktop
counterpart:

```json
{
  "name": "Habits",
  "id": "habits",
  "publisher": "",
  "description": "Habits",
  "min_size": [320, 400],
  "default_size": [420, 720]
}
```

`id` names the executable and the data folder (`%LOCALAPPDATA%\habits`).
`LinuxManifest.json`, `MacManifest.json` and `IosManifest.json` follow the same
idea; copy them from `samples/blank` and change the names. [`TARGETS.md`](TARGETS.md)
covers what each platform's manifest can say.

### The first screen

`ui/habits.dil`:

```dil
// Habits, step 1: one screen, its state in properties, the list drawn from it.

struct Habit {
    name: string
    doneToday: bool
    streak: int
}

Habits : Item {
    id: app

    property list<Habit> habits: [
        { name: "Drink water", doneToday: true,  streak: 4 },
        { name: "Read 20 pages", doneToday: false, streak: 0 },
        { name: "Walk", doneToday: false, streak: 12 }
    ]

    // Derived: recomputed whenever `habits` changes, and only then.
    readonly property int doneCount: app.countDone()

    function countDone() -> int {
        let n = 0
        for h in app.habits {
            if h.doneToday {
                n += 1
            }
        }
        return n
    }

    Component.onCompleted: { Theme.dark = Screen.darkMode }

    ApplicationWindow {
        anchors.fill: parent

        header: ToolBar {
            Label {
                stretch: 1
                leftPadding: 16
                text: dTr("Habits")
                fontSize: Theme.titleFontSize
            }
            Label {
                rightPadding: 16
                text: dTr("%1 / %2 today").arg(app.doneCount).arg(app.habits.length)
                color: Theme.onSurfaceVariant
            }
        }

        ListView {
            width: fill
            height: fill
            model: app.habits
            delegate: CheckDelegate {
                width: ListView.view.width
                text: modelData.streak > 0 ? dTr("%1  ·  %2 days").arg(modelData.name).arg(modelData.streak)
                                           : modelData.name
                checked: modelData.doneToday
                onToggled: { app.habits[index].doneToday = checked }
            }
        }
    }
}
```

Reading it top to bottom:

- **`struct Habit { … }`** declares a value type at file scope. Every component
  in the file can use it, and Rust sees it as `Habit` (in the file's module) with the
  same three fields and `PartialEq`.
- **`Habits : Item { … }`** declares a component called `Habits` whose root
  element is an `Item`. *The component is its root element*: `Habits` has
  everything an Item has, plus what it declares. By convention the component's
  name is the file's name with a capital letter.
- **`id: app`** names the root so the rest of the file can say `app.habits`.
  Prefixing reads with the id (`app.countDone()` rather than `countDone()`) is
  the house style: it makes it obvious, at the point of use, whose property is
  being read.
- **`property list<Habit> habits: [ … ]`** is state with an initial value. The
  literal rows are `Habit`s — rdilc knows, because the list's element type says
  so, which is why `{ name: … }` needs no type name.
- **`readonly property int doneCount: app.countDone()`** is *derived*. rdilc
  follows `countDone()` into its body, sees that it reads `app.habits`, and so
  recomputes `doneCount` whenever `habits` changes. `readonly` means no one
  outside may assign it, and it keeps its binding for good.
- **`function countDone() -> int`** has typed parameters and a typed result.
  Its body uses rdil's statements: `let`, `for x in list`, `if` without
  parentheses, `+=`. (JavaScript spellings — `var`, `for (…;…;…)`,
  `if (…)` — are accepted too; this guide sticks to rdil's.) A function that only
  reads may be called from a binding; one that writes may only be called from a
  handler.
- **`Component.onCompleted`** runs once, in the first frame. `Theme` is the
  controls' global (colours, sizes, fonts) and `Screen.darkMode` is the
  system's dark-mode setting.
- **`ApplicationWindow`** is the whole window: a `header`, a `footer`, and what
  is written inside fills the rest. **`ToolBar`** lays its children in a row;
  **`stretch: 1`** makes the title take the spare width.
- **`width: fill`, `height: fill`** are rdil's lengths: *fill what the parent
  gives me*. `content` (as tall as what is inside) and plain numbers (dp) are
  the others.
- **`ListView`** with a `list<T>` model makes one **delegate** per row. Inside
  the delegate, `modelData` is the row and `index` its position.
  `onToggled: { app.habits[index].doneToday = checked }` writes one field of one
  row: the list changes in place, `doneCount` recomputes, and the header updates
  in the same frame.
- **`dTr("%1 / %2 today").arg(…).arg(…)`** marks text for translation. Note
  the `%1` placeholders: writing `dTr("{a} / {b} today")` with `{ }`
  interpolation compiles, but rdilc warns, because a translator would be handed
  the already-formatted text. Placeholders keep the sentence translatable;
  step 9 comes back to this.

### Building and running

```powershell
.\build.ps1 samples\habits                          # the APK: out\habits.apk
.\tools\preview.ps1 -App samples\habits             # the same app in the desktop preview
.\build.ps1 samples\habits -Install                 # build, install and start it on a phone
.\build.ps1 samples\habits -Platform windows -Run   # a native Windows program
```

The app is named by its folder, `samples\habits` (the first argument is `-Project`). The first build
configures `build\arm64-v8a-habits\` and compiles rdil's controls; after that a
change to a `.dil` recompiles only what it touched. The preview hangs off the
same build directory (`preview` target), so run `build.ps1` once before
`preview.ps1`.

<p align="center"><img src="images/creating-an-app/step1.png" width="300" alt="Step 1: a tool bar reading Habits and 1 / 3 today, and three rows with check boxes"></p>

**The preview** runs the very same generated Rust on your desktop, inside a
phone-shaped frame, with an inspector and a property panel. Its most useful
switches:

| | |
| --- | --- |
| `--zoom 0.5` | draw at half size |
| `--dark` | turn the system's dark mode on |
| `--set hideDone=true` | set a property of the screen before the first frame |
| `--shot step1.bmp` | draw, write a screenshot, and exit (how the pictures in this guide were made) |
| `F5`, or saving a `.dil` while it runs | hot reload: the screen is rebuilt, its property values kept |

Try changing a colour or a string while the preview runs, and save. The change
appears in a second or two and the list keeps its state. A typo shows rdilc's
message over the screen instead, with the last good build still running
underneath.

> **Exercise.** Add a fourth habit to the literal list, and a `Label` in the
> header that says "All done!" when `doneCount == habits.length`. You will only
> need a `visible:` binding.

---

## 3. Step 2 — Components, callbacks and state that survives

One file holding everything does not last long. This step splits the row out
into a **component** of its own, adds and removes habits, filters the list,
and keeps one setting across restarts.

### A row component: data down, events up

`ui/habit_row.dil`:

```dil
// One habit in the list: a check box, then its name and streak, which slide
// aside to show Delete.
//
// The row decides nothing. It is given what to show (required properties) and
// says what was asked of it (callbacks); the screen that owns the habits does
// the changing.
//
// The check box sits beside the SwipeDelegate rather than inside it, so it
// stays put while the rest of the row slides. (Inside its contentItem works
// too since 2026-10-19; before, the delegate took the tap -- see step 8.)

HabitRow : HorizontalLayout {
    id: row

    required property string name
    required property bool   doneToday
    required property int    streak

    callback check()
    callback open()
    callback remove()

    spacing: 0
    height: content

    CheckBox {
        leftPadding: Theme.padding
        checked: row.doneToday
        onClicked: { row.check() }
        Accessible.name: dTr("Done today")
    }

    SwipeDelegate {
        stretch: 1
        onClicked: { row.open() }

        Accessible.role: "ListItem"
        Accessible.name: row.name

        swipe.right: Rectangle {
            width: 96
            height: fill
            color: Theme.error
            onClicked: { row.remove() }

            Label {
                anchors.centerIn: parent
                text: dTr("Delete")
                color: Theme.onError
            }
        }

        contentItem: VerticalLayout {
            padding: Theme.padding
            spacing: 2

            Label {
                text: row.name
                fontSize: Theme.largeFontSize
                elide: "ElideRight"
            }
            Label {
                text: row.streak == 0 ? dTr("No streak yet")
                                      : dTr("%n day(s) in a row", "", row.streak)
                color: Theme.onSurfaceVariant
            }
        }
    }
}
```

This is the most important pattern in rdil UI code, so it is worth spelling out:

- **`required property`** — whoever uses a `HabitRow` *must* give it these, or
  the build fails. Inside a `ListView` delegate, required properties are filled
  from the row's fields of the same name automatically : the
  delegate below never writes `name: …`.
- **`callback check()`** (also spelt `signal`) — the row *says* something
  happened and leaves the decision to its user, who writes `onCheck: { … }`.
- The row **never changes the data it shows.** The CheckBox's `onClicked` does
  not flip `doneToday`; it reports. The owner updates the data, and the new
  value flows back down through `checked: row.doneToday`. One source of truth,
  no feedback loops.

`SwipeDelegate` is a list row that slides aside; `swipe.right:` is the element
uncovered on the right when it slides left. `contentItem:` is a **slot**: the
control draws what you hand it in place of its default content.

The check box sits *beside* the SwipeDelegate, in a `HorizontalLayout`, rather
than inside its `contentItem`. The first version had it inside, and looked
right — but the row's test (step 8) showed that a tap on it opened the row
instead of ticking it: a control inside a SwipeDelegate's `contentItem` did not
get its own taps (fixed in rdil on 2026-10-19; it does now, as an
`ItemDelegate`'s does). Beside the delegate, the check box also stays still
while the rest of the row slides, which is the better design anyway. `Accessible.*`
describes the row to screen readers — and is only compiled in when the app asks
for accessibility, so `Cargo.toml` gains a feature and `build.rs` the new file:

```toml
# Cargo.toml
[features]
default = ["accessibility"]
accessibility = ["rdil/accessibility"]
```

```rust
// build.rs
rdilc::build::app(&["ui/habits.dil", "ui/habit_row.dil"], &rdilc::build::Options::default());
```

Without `ACCESSIBILITY`, rdilc warns that the `Accessible.*` lines are left out
— a reminder, not an error.

### Using it, with a filter

In `ui/habits.dil`, `import "habit_row.dil"` makes `HabitRow` known, and the
list becomes:

```dil fragment
    persist property bool hideDone: false

    // What the list shows. A filter is a function of the component that takes
    // a row; what it reads (hideDone) is followed, so flipping the setting
    // filters again.
    function shown(h: Habit) -> bool {
        return !app.hideDone || !h.doneToday
    }

    SortFilterModel {
        id: visibleHabits
        model: app.habits
        filter: shown
    }
```

```dil fragment
            ListView {
                width: fill
                height: fill
                model: visibleHabits
                delegate: HabitRow {
                    width: ListView.view.width
                    onCheck: { app.toggle(visibleHabits.mapToSource(index)) }
                    onOpen: { Toast.show(name) }
                    onRemove: { app.remove(visibleHabits.mapToSource(index)) }
                }
            }
```

`SortFilterModel` is a *view* of another model: its rows, minus the ones the
filter rejects, optionally sorted. It never copies or changes the source. The
delegate's `index` is a row of the filtered model, so changes go through
`mapToSource(index)` to reach the right habit.

### Functions that write

```dil fragment
    function toggle(i: int) {
        let h = app.habits[i]
        h.doneToday = !h.doneToday
        h.streak = h.doneToday ? h.streak + 1 : Math.max(0, h.streak - 1)
        app.habits[i] = h
    }

    function add(name: string) {
        let n = name.trim()
        if n == "" {
            return
        }
        app.habits.append({ name: n, doneToday: false, streak: 0 })
        Toast.show(dTr("Added"))
    }

    function remove(i: int) {
        app.habits.removeAt(i)
    }
```

- These functions **write** (they assign properties), so rdilc only lets
  handlers call them — a binding calling `toggle()` is a compile error. This is
  how rdil guarantees that working out the screen never changes the screen.
- `let h = app.habits[i]` takes a **copy** of the row (structs are values).
  Change the copy, then assign it back: one write, one notification, and only
  that row's delegate recomputes. Writing a field directly
  (`app.habits[i].streak = 3`) works too; the copy-then-assign form is better
  when several fields change together.
- `append`, `insert(i, v)`, `removeAt`, `clear` and `xs[i] = v` change exactly one row of a
  list, so the delegates of the other rows are kept (with their scroll position,
  half-open swipe, running animation).
- `Toast.show(…)` is a built-in: a short message at the bottom of the screen.

### A dialog, and a setting that survives

```dil fragment
    Dialog {
        id: editor
        modal: true
        title: dTr("New habit")
        acceptText: dTr("Add")
        rejectText: dTr("Cancel")
        onAccepted: { app.add(nameField.text) }

        TextField {
            id: nameField
            width: fill
            placeholderText: dTr("What do you want to do every day?")
            onAccepted: { editor.accept() }
        }
    }
```

A `Dialog` is written where it belongs (here, at the end of the component) and
drawn over everything when `editor.open()` is called. Its `onAccepted` reads the
field by id. The footer's button opens it:

```dil fragment
        footer: ToolBar {
            position: ToolBar.Footer
            Label {
                stretch: 1
                leftPadding: 16
                text: dTr("%1 of %2 done today").arg(app.doneCount).arg(app.habits.length)
            }
            Button {
                text: dTr("New habit")
                highlighted: true
                onClicked: { nameField.text = ""; editor.open() }
            }
        }
```

`persist property bool hideDone: false` is the one-word way to keep a small
setting. It is read back when the component is built — so a first run gets
`false` — and written to the app's settings file every time it changes. It
works for `bool`, `int`, `real`, `string` and `color`, on a component's own
properties. It is *not* a database: the habits themselves are still lost on
restart, which is one of the reasons for the next step.

<p align="center"><img src="images/creating-an-app/step2.png" width="300" alt="Step 2: rows with a check box, the name and a streak line; a footer with 1 of 3 done today and a New habit button"></p>

> **Exercise.** Give `HabitRow` a `best` property and show "best: N" beside the
> streak. Notice that the delegate in `habits.dil` does not change at all —
> but the `Habit` struct needs the field, because required properties are
> filled from the row.

---

## 4. Step 3 — Moving the data into Rust

Step 2's app keeps everything in the screen, which is the right place for a
calculator or a settings panel. It stops being right as soon as any of these
appear:

- the data has to **outlive** the screen (a database, a file, a server);
- it has **rules** worth testing on their own (a streak is not "+1 when ticked"
  — it depends on which days were ticked);
- something has to happen **off the frame thread** (disk, network, a device);
- **another screen** needs the same data;
- the logic is big enough that you want a debugger, a profiler and the whole of
  Rust for it.

Habits has the first two, so the habits move into Rust. The screen keeps what is
genuinely the screen's: whether done habits are hidden, which dialog is open.

### The three files

The split is the one sketched in section 1:

| file | knows | does not know |
| --- | --- | --- |
| `src/habit_store.rs` | habits, days, streaks | anything about rdil's screens |
| `ui/globals.dil` + `src/bridge.rs` | both sides: it is the contract | how habits are stored |
| `ui/habits.dil`, `ui/habit_row.dil` | what to show, what to ask for | where the data comes from |

**The store** is plain Rust — no screen, no generated type (it takes the context, `Cx`,
only to say it changed):

```rust
// src/habit_store.rs (this step: in memory; step 4 puts it in SQLite)
use super::days::{Day, today};
use rdil_ui::Cx;
use std::cell::RefCell;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Habit {
    pub id: i64,
    pub name: String,
    /// the days it was done, ascending, no repeats
    pub done: Vec<Day>,
}

pub fn done_on(h: &Habit, day: Day) -> bool {
    h.done.binary_search(&day).is_ok()
}

#[derive(Default)]
struct State {
    habits: Vec<Habit>,
    next_id: i64,
    changed: Option<fn(&mut Cx)>,
}

thread_local! {
    static STORE: RefCell<State> = RefCell::new(State::default());
}

/// The store: one, the frame thread's; its functions are its methods.
pub struct Store;

impl Store {
    pub fn all() -> Vec<Habit> { STORE.with_borrow(|s| s.habits.clone()) }
    pub fn find(id: i64) -> Option<Habit> { STORE.with_borrow(|s| s.habits.iter().find(|h| h.id == id).cloned()) }

    pub fn add(cx: &mut Cx, name: &str) -> i64 { /* 0 for an empty name */ 0 }
    pub fn rename(cx: &mut Cx, id: i64, name: &str) {}
    pub fn remove(cx: &mut Cx, id: i64) {}
    pub fn set_done(cx: &mut Cx, id: i64, day: Day, done: bool) {}
    pub fn toggle_today(cx: &mut Cx, id: i64) {}

    /// Called after every change, on the thread that made it.
    pub fn on_changed(f: fn(&mut Cx)) { STORE.with_borrow_mut(|s| s.changed = Some(f)) }
}
```

Notice what the model changed: a habit no longer *has* a `doneToday` flag and a
`streak` counter. It has the **days it was done**, and both of those are
*computed* from them. That is what makes the streak right (tick yesterday after
the fact and the streak grows by two, not one) — and it is exactly the kind of
rule that belongs in Rust, where it can be tested without a screen (step 8).
`today()` uses `rdil_text::date::now()` and the civil-date arithmetic in
`src/days.rs`; read it there.

**The contract**, `ui/globals.dil`:

```dil fragment
// What the screens see of the app's Rust: the state the store publishes, as
// the properties of one global, and everything the screens may ask of it, as
// the global's native functions. src/bridge.rs writes the properties; the
// screens only read them.

// One row of the home screen's list.
struct HabitInfo {
    id: int
    name: string
    doneToday: bool
    streak: int
    best: int
}

global Tracker {
    // ---- read by the screens, written by Rust ---------------------------------
    readonly property int total: 0
    readonly property int doneToday: 0

    // ---- asked by the screens, answered by Rust -------------------------------
    function start() native { crate::app::bridge::ensure(cx); }
    function add(name: string) -> int native { return crate::app::habit_store::Store::add(cx, &name) as i32; }
    function rename(id: int, name: string) native { crate::app::habit_store::Store::rename(cx, id as i64, &name); }
    function remove(id: int) native { crate::app::habit_store::Store::remove(cx, id as i64); }
    function toggleToday(id: int) native { crate::app::habit_store::Store::toggle_today(cx, id as i64); }
}
```

Three new constructs:

- **`global Tracker { … }`** is a singleton every `.dil` file that imports
  `globals.dil` can read as `Tracker.total`. In Rust it is `crate::globals::Tracker`, with
  getters and setters that take the context: `Tracker::set_total(cx, 3)`. A `readonly`
  property of a global **cannot be assigned by any `.dil` handler — only Rust
  sets it.** That is the point: the screen cannot get out of step with the
  store by writing its own idea of the total.
- **`function add(name: string) -> int native { … }`** is a function whose body
  is Rust. It is called from `.dil` like any other (`Tracker.add(text)`), and
  inside it the parameters are Rust values (`name` is a `String`), and `cx` is the
  context.
  A native function with no `reads(...)` list may do anything, so only handlers
  can call it — the same rule as a rdil function that writes.

The row type is `HabitInfo`, not `HabitRow`. In rdil, components, structs,
enums and globals share one namespace, and `HabitRow` is already the row
*component*; rdilc says `'HabitRow' is the name of both a component and a type`.

**The bridge** turns the store into what the screens read, and runs again every
time the store changes:

```rust
// app.rs: the app's own code, one module a file in src/ (main.rs says `mod app;`)
#[path = "src/days.rs"]
pub mod days;
#[path = "src/habit_store.rs"]
pub mod habit_store;
#[path = "src/bridge.rs"]
pub mod bridge;
```

```rust
// src/bridge.rs (the heart of it)
use super::days::{Day, best_streak, civil, iso_date, streak, today, weekday};
use super::habit_store::{Habit, Store, done_on};
use crate::globals::{DayCell, HabitInfo, Tracker};
use rdil_ui::Cx;
use rdil_ui::model::{AppModelSlot, AppRows, ModelId, app_model};
use std::cell::{Cell, RefCell};

thread_local! {
    static ROWS: AppModelSlot<HabitInfo> = const { Cell::new(None) };
    static DAYS: AppModelSlot<DayCell> = const { Cell::new(None) };
    static SELECTED: Cell<i64> = const { Cell::new(0) };
    static ENSURED: Cell<bool> = const { Cell::new(false) };
    /// the day the screens were last worked out for
    static TODAY: Cell<Day> = const { Cell::new(0) };
    /// The thread files are written on: one, so two exports never interleave. Started on
    /// the first post(), stopped (dropping what is queued) at exit.
    static IO: RefCell<rdil_core::worker::SerialWorker> = RefCell::new(rdil_core::worker::SerialWorker::new());
}

fn row_of(h: &Habit, day: Day) -> HabitInfo {
    HabitInfo { id: h.id as i32, name: h.name.clone(), done_today: done_on(h, day), streak: streak(&h.done, day), best: best_streak(&h.done) }
}

fn refresh(cx: &mut Cx) {
    let day = today();
    TODAY.with(|t| t.set(day));
    let rows: Vec<HabitInfo> = Store::all().iter().map(|h| row_of(h, day)).collect();
    let done = rows.iter().filter(|r| r.done_today).count() as i32;
    sync_rows(&mut app_model(cx, &ROWS), &rows, |r| r.id);
    Tracker::set_total(cx, rows.len() as i32);
    Tracker::set_done_today(cx, done);
    refresh_selected(cx, day);
}

/// Opens the store and fills the screen's state, once. main.rs calls it before the first
/// frame; the preview reaches it through rows().
pub fn ensure(cx: &mut Cx) {
    if ENSURED.with(|e| e.replace(true)) {
        return;
    }
    Store::on_changed(refresh);
    let path = format!("{}/habits.db", rdil_ui::screen::platform::files_dir(cx));
    let problem = Store::open(cx, &path);
    Tracker::set_problem(cx, problem.clone());
    if problem.is_empty() && Store::empty() {
        seed(cx);
    }
    refresh(cx);
    // "Done today" and the streaks are about today: when the date moves on under a
    // running app, work them out again. A minute is soon enough, and an idle app still
    // sleeps between the checks.
    rdil_core::timer::every(cx, 60.0 * 1000.0, activated);
}

/// The list the home screen shows, a row per habit.
pub fn rows(cx: &mut Cx) -> Option<ModelId<HabitInfo>> {
    ensure(cx);
    app_model(cx, &ROWS).id()
}
```

A row model in the context (`rdil_ui::model::app_model`) is a list of rows that
**announces its changes**: `append`, `insert`, `remove`, `move_rows`, `set`, `clear`,
`assign`. A screen
following it updates exactly the rows that changed. `sync_rows()` walks the new
rows against the old ones by `id` and turns the difference into those calls, so
ticking one habit is one `set()` — one delegate recomputed, every other row's
state (a half-open swipe, a check box's animation) untouched:

```rust
/// Brings a model in step with `next` row by row, matched by a key, so a row that is still
/// there keeps its delegate -- a half-open swipe, a check box's animation -- and only what
/// changed is redrawn.
fn sync_rows<Row: Clone + PartialEq + 'static, K: PartialEq>(m: &mut AppRows<'_, Row>, next: &[Row], key: impl Fn(&Row) -> K) {
    for (i, n) in next.iter().enumerate() {
        let i32_ = i as i32;
        let cur = m.rows();
        if i < cur.len() && key(&cur[i]) == key(n) {
            if cur[i] != *n {
                m.set(i32_, n.clone());
            }
            continue;
        }
        let found = (i + 1..cur.len()).find(|&j| key(&cur[j]) == key(n));
        match found {
            Some(j) => {
                m.remove(i32_, (j - i) as i32);
                if m.row(i32_).is_some_and(|r| r != n) {
                    m.set(i32_, n.clone());
                }
            }
            None => m.insert(i32_, n.clone()),
        }
    }
    let count = m.count();
    if count as usize > next.len() {
        m.remove(next.len() as i32, count - next.len() as i32);
    }
}
```

(`assign(rows)` would also be correct — and would rebuild every
delegate on every tick. For a ten-row list you would not notice; for a long one,
or rows with state, you would. The same function, generic over the row and keyed by a
closure, serves every model in the app from step 5 on; DIL's an app has it too.)

### The screen, following Rust

```dil fragment
// Habits, step 3: the habits live in Rust. This screen shows them and asks for
// changes; it no longer owns them.

import "globals.dil"
import "habit_row.dil"

HabitsApp : Item {
    id: app

    persist property bool hideDone: false

    // Rust owns the rows: the bridge hands over a row model and announces every
    // change to it, row by row.
    property model<HabitInfo> rows bind "(crate::app::bridge::rows(cx))"

    function shown(h: HabitInfo) -> bool {
        return !app.hideDone || !h.doneToday
    }

    SortFilterModel {
        id: visibleHabits
        model: app.rows
        filter: shown
    }

    function add(name: string) {
        if Tracker.add(name) != 0 {
            Toast.show(dTr("Added"))
        }
    }

    Component.onCompleted: {
        Theme.dark = Screen.darkMode
        Tracker.start()
    }
    ...
                delegate: HabitRow {
                    width: ListView.view.width
                    onCheck: { Tracker.toggleToday(model.id) }
                    onOpen: { Toast.show(dTr("Best streak: %1").arg(model.best)) }
                    onRemove: { Tracker.remove(model.id) }
                }
    ...
                text: dTr("%1 of %2 done today").arg(Tracker.doneToday).arg(Tracker.total)
```

- **`property model<HabitInfo> rows bind "(crate::app::bridge::rows(cx))"`** — a
  `model<T>` is a row model Rust owns. `bind "…"` gives a Rust expression (with the
  context as `cx`) the property is read from.
- The delegate reads the row's `id` as `model.id` — it is a role, not one of
  `HabitRow`'s properties — and hands it to `Tracker`. Ids, not indexes, cross
  the boundary: an index means nothing once the list is filtered or reordered.
- `HabitRow` itself did not change at all. It never knew where its data came
  from.
- The component is now `HabitsApp` (the global took the short name), so
  `main.rs` runs `habits::HabitsApp`.

**`main.rs`** opens the store before the first frame, so that frame already
shows the habits:

```rust
// main.rs
include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));
include!(concat!(env!("OUT_DIR"), "/dil_host_app.rs"));

mod app;

fn main() -> std::process::ExitCode {
    dil_start(|app| {
        app.with_cx(|cx| crate::app::bridge::ensure(cx));
        app.run::<habits::HabitsApp>()
    })
}
```

**`build.rs`** lists the screens:

```rust
// build.rs: the screens; the Rust comes in through main.rs's `mod app;`, and the preview
// takes the same modules (it reads main.rs)
rdilc::build::app(&["ui/habits.dil", "ui/globals.dil", "ui/habit_row.dil"], &rdilc::build::Options::default());
```

The preview does not run `main.rs` (it has its own host), but it compiles the modules
`main.rs` declares (`mod app;`), so the native functions call the real store — the same
habits, the same streak arithmetic — which is why `rows()` calls `ensure()` itself: in the
preview, nothing else would.

### The channels between Rust and the screens

Every app uses some mix of these. Habits uses the first column's top three and
the second column's first, and adds a global signal in step 6.

| Rust → screen | screen → Rust |
| --- | --- |
| **global property** — `Tracker::set_total(cx, n)`; screens read `Tracker.total`. Best for app-wide state. Each read compares a version counter once a frame, so it is nearly free. | **native function on a global** — `Tracker.toggleToday(id)`. Best for commands. |
| **`model<T>`** — a row model (`rdil_ui::model::app_model`); notices per row. Best for lists. | **native object** — `native object Editor class "crate::app::Editor" header "…"`: a Rust object a component owns, with properties read through getters, functions, and signals. Best for per-screen helpers (a view-model). |
| **`bind "expr"`** on a property — read once per frame drawn, setter called only when it changed. Best for a Rust value that has no notification of its own (a counter, a status). | **signals to Rust** — a handler on the instance or the global (`onExported: native { ... }`), or `rdil_core::signal::Signal` in your own types. Rarely needed in apps; useful for embedding. |
| **global signal** — `Tracker::exported(cx, path)`; screens listen with `Connections`. Best for events ("export finished"). | **component setters** — `self.me().with(cx, \|s\| s.set_hide_done(true))`, a test's `Screen` setters. Mostly for tests and hosts. |
| **`reads(...)` native function** — a Rust function called *from a binding*, re-run when what it lists changes. Best for a cheap derived value (formatting, hashing). | |

And the rules that keep them working:

1. **Set through setters.** `Tracker::set_total(cx, n)`, a model's `set()`,
   a component's `set_x()`. A setter compares, and only a real change dirties
   what reads it. Writing an element's field from Rust (through the tree) goes
   around all of that: nothing recomputes, and the next binding overwrites it.
2. **Only from the frame thread.** Native functions and handlers already are.
   Another thread posts (step 6).
3. **Ids across the boundary, not indexes or pointers.** A row index is the
   view's business; a pointer outlives nothing.
4. **The screen asks; Rust decides.** `Tracker.add()` returns `0` for a blank
   name; the screen does not duplicate the check, it reacts to the answer.

> **Exercise.** Add `readonly property int bestEver: 0` to `Tracker`, set it in
> `refresh()` to the highest `best` of any habit, and show it in the footer.
> You will touch `globals.dil` (declare), `bridge.rs` (set) and `habits.dil`
> (read) — and nothing else, which is the point of the contract.

---

## 5. Step 4 — Keeping it: SQLite through a `.qry`

The habits still vanish when the app closes. rdil's answer for structured data
is SQLite, and its preferred way to talk to SQLite is a **`.qry` file**: the
schema and every statement the app runs, declared in one place and **checked
when the app is built**. rdilc creates the schema in a SQLite of its own,
prepares every statement against it, and writes a Rust class per statement. A
misspelt column is a build error, not a crash on someone's phone.

### Choosing where data lives

Before writing it, the decision this step is about:

| what | where | why |
| --- | --- | --- |
| a few settings of one screen (a toggle, a tab, a sort order) | `persist property` | one word; read back when the component is built |
| settings several screens or Rust need | `rdil_ui::settings` (Rust) or the `Settings { }` | one key-value store, the same file `persist` uses |
| records: many of them, queried, related | SQLite through a `.qry` | transactions, indexes, migrations, checked SQL |
| a document the user owns (an export, a backup) | a file under `rdil_ui::screen::platform::files_dir(cx)` | the app's private storage; no permission needed |
| secrets (tokens, keys) | `rdil_secret::seal()` / `open()` (the Android Keystore, DPAPI, the Keychain, the Secret Service) | never in a settings file |

Habits' records are habits and check-ins, so: SQLite.

### `src/habits.qry`

```qry
// habits.qry -- the app's database, and every statement it runs.

Database {
    id: habitsdb
    connection: per_thread        // each thread that runs a query gets its own connection

    Migration {
        version: 1
        sql: "CREATE TABLE habit(
                  id       INTEGER PRIMARY KEY,
                  name     TEXT NOT NULL,
                  position INTEGER NOT NULL DEFAULT 0);
              CREATE TABLE checkin(
                  habit_id INTEGER NOT NULL REFERENCES habit(id) ON DELETE CASCADE,
                  day      INTEGER NOT NULL,
                  PRIMARY KEY (habit_id, day))"
    }
}

Habits {
    database: habitsdb
    table:    "habit"

    // Every habit, in the order they were added. `returns: list` with no
    // entity: rdilc writes the Row struct from the columns (id, name).
    AllHabits {
        query: "SELECT id, name FROM {{table}} ORDER BY position, id"
        returns: list
    }

    AddHabit {
        kind: insert
        property string name
        require name != "" "a habit needs a name"
    }

    RenameHabit {
        property int    id
        property string name
        require name != "" "a habit needs a name"
        query: "UPDATE {{table}} SET name = {name} WHERE id = {id}"
        returns: changes
    }

    DeleteHabit {
        property int id
        query: "DELETE FROM {{table}} WHERE id = {id}"
        returns: changes
    }
}

Checkins {
    database: habitsdb
    table:    "checkin"

    AllCheckins {
        query: "SELECT habit_id, day FROM {{table}} ORDER BY habit_id, day"
        returns: list
    }

    MarkDone {
        property int habitId
        property int day
        query: "INSERT OR IGNORE INTO {{table}}(habit_id, day) VALUES ({habitId}, {day})"
        returns: changes
    }

    Unmark {
        property int habitId
        property int day
        query: "DELETE FROM {{table}} WHERE habit_id = {habitId} AND day = {day}"
        returns: changes
    }

    ForgetHabit {
        property int habitId
        query: "DELETE FROM {{table}} WHERE habit_id = {habitId}"
        returns: changes
    }
}
```

The essentials (the [`.qry` documentation](qry/README.md) has the rest):

- **`Database`** names a database (`habitsdb`) and its **migrations**: numbered
  SQL scripts run once each, in order. To change the schema later, *add*
  `Migration { version: 2; sql: "ALTER TABLE …" }`; never edit version 1, which
  phones in the field already ran.
- A **group** (`Habits`, `Checkins`) sets defaults for the blocks inside it —
  here the database and the table, which `{{table}}` writes into the SQL.
- **`{name}` binds a value** (a `?` parameter, never spliced into the text), so
  there is no SQL injection to think about. `{{ … }}` is the one that writes
  text, and it only takes things rdilc can check.
- **`kind: insert`** has rdilc write the statement from the properties.
- **`require`** lines are checked before the database is touched; a failure
  comes back as `Failure::Require` with the message.
- **`returns:`** shapes the result: `list` (rows), `one`, `scalar int`,
  `exists`, `changes`, `map K -> V`…

`build.rs` names the file, and the `sql` feature links SQLite in:

```rust
// build.rs
rdilc::build::app(&[/* ... */], &rdilc::build::Options {
    queries: vec!["src/habits.qry".to_string()],
    ..Default::default()
});
```

```toml
# Cargo.toml: the SQL layer, and SQLite with it
[dependencies]
rdil = { version = "1", features = ["sql"] }
rdil-sql = "1"
```

### The store, now backed by the database

rdilc wrote a module with a type per block, under `crate::qry`:
`qry::Habits::AddHabit::new().set_name(n).run(db)` returns an `Outcome` with
`success`, `failure`, `message`, `last_rowid` and `summary()`;
`qry::Habits::AllHabits::new().run(db).rows` is a `Vec` of a `Row` struct with
`id` and `name`. Nothing throws.

The store's *interface* gains one function — `open()` — and otherwise stays
exactly as it was, which is why nothing above it changes:

```rust
    /// Opens (or creates) the database file and reads it. "" when it went well, else what
    /// went wrong, for the screen to say.
    pub fn open(cx: &mut Cx, path: &str) -> String { /* below */ }

    pub fn empty() -> bool {
        STORE.with_borrow(|s| s.habits.is_empty())
    }
```

```rust
/// This thread's connection (DIL's `qry::habitsdb::connection()`); a store that is not open
/// runs nothing.
fn with_db<R: Default>(f: impl FnOnce(&mut rdil_sql::Database) -> R) -> R {
    qry::habitsdb::home().with_connection(f).unwrap_or_default()
}

impl Store {
/// Opens (or creates) the database file and reads it. "" when it went well, else what
/// went wrong, for the screen to say.
pub fn open(cx: &mut Cx, path: &str) -> String {
    let opened = qry::habitsdb::open(path, rdil_sql::Options::default());
    if !opened.success {
        return opened.summary();
    }
    // (DIL's migrate() on the layer's own connection: rdil's migrate_here)
    let migrated = qry::habitsdb::migrate_here();
    if !migrated.success {
        return migrated.summary();
    }
    STORE.with_borrow_mut(|s| s.habits.clear());
    let all = with_db(|db| qry::Habits::AllHabits::new().run(db));
    if !all.success {
        return all.summary();
    }
    let mut habits: Vec<Habit> = all.rows.iter().map(|r| Habit { id: r.id, name: r.name.clone(), done: Vec::new() }).collect();
    let days = with_db(|db| qry::Checkins::AllCheckins::new().run(db));
    if !days.success {
        return days.summary();
    }
    for r in &days.rows {
        for h in habits.iter_mut().filter(|h| h.id == r.habit_id) {
            h.done.push(r.day as Day); // ordered by day already
        }
    }
    STORE.with_borrow_mut(|s| s.habits = habits);
    Self::notify(cx);
    String::new()
}
```

Each change writes to the database first and to the copy in memory only if
the database took it — so the two never disagree, and reading never touches
the disk:

```rust
/// 0 for an empty name.
pub fn add(cx: &mut Cx, name: &str) -> i64 {
    let n = trimmed(name);
    if n.is_empty() {
        return 0;
    }
    let r = with_db(|db| qry::Habits::AddHabit::new().set_name(&n).run(db));
    if !ok(&r, "add") {
        return 0;
    }
    let id = r.last_rowid;
    STORE.with_borrow_mut(|s| s.habits.push(Habit { id, name: n, done: Vec::new() }));
    Self::notify(cx);
    id
}
```

Removing a habit is two statements that must both happen, so they run in a
**transaction**:

```rust
pub fn remove(cx: &mut Cx, id: i64) {
    let Some(at) = STORE.with_borrow(|s| s.habits.iter().position(|h| h.id == id)) else { return };
    // Both, or neither: a habit gone with its check-ins left behind would be rows
    // nothing reads.
    let done = with_db(|db| {
        let mut tx = rdil_sql::Transaction::new(db);
        if !tx.ok() || !ok(&qry::Checkins::ForgetHabit::new().set_habitId(id).run(tx.db()), "forget") || !ok(&qry::Habits::DeleteHabit::new().set_id(id).run(tx.db()), "delete") {
            return false;
        }
        tx.commit()
    });
    if !done {
        return;
    }
    STORE.with_borrow_mut(|s| {
        s.habits.remove(at);
    });
    Self::notify(cx);
}
```

`ok()` is a two-line helper that logs a failed outcome with
`rdil_core::log::warning("habits", …)` — which lands in logcat on Android and on
stderr on the desktop.

### Opening it, and saying when it failed

The bridge opens the database in the app's private storage:

```rust
/// Opens the store and fills the screen's state, once. main.rs calls it before the first
/// frame; the preview reaches it through rows().
pub fn ensure(cx: &mut Cx) {
    if ENSURED.with(|e| e.replace(true)) {
        return;
    }
    Store::on_changed(refresh);
    let path = format!("{}/habits.db", rdil_ui::screen::platform::files_dir(cx));
    let problem = Store::open(cx, &path);
    Tracker::set_problem(cx, problem.clone());
    if problem.is_empty() && Store::empty() {
        seed(cx);
    }
    refresh(cx);
    // ...
}
```

`rdil_ui::screen::platform::files_dir(cx)` is the right folder on every platform (Android's
internal storage, `%LOCALAPPDATA%\<id>\files` on Windows, the XDG data folder
on Linux). It needs no permission. `seed()` now runs only when the database is
new.

An error the user should know about is **state**, so it is a property:
`readonly property string problem: ""` on `Tracker`, and the home screen's
empty-state label shows it:

```dil fragment
            Label {
                anchors.centerIn: parent
                width: parent.width - 32
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.Wrap
                visible: visibleHabits.count == 0 || Tracker.problem != ""
                color: Tracker.problem != "" ? Theme.error : Theme.onSurfaceVariant
                text: Tracker.problem != "" ? dTr("Could not open the habits: %1").arg(Tracker.problem)
                    : Tracker.total == 0    ? dTr("No habits yet")
                                            : dTr("All done for today")
            }
```

### Blocking or not?

`run()` blocks the calling thread. For a handful of rows on the frame thread
that is a fraction of a millisecond, and keeping the store synchronous keeps it
simple — an app does the same. When a query can be slow (thousands of rows, a
`LIKE` over text), use one of:

- `run_async(done)` from Rust: the query runs on the database's worker thread and
  `done` is called back on the frame thread;
- the **`Query` element** in a `.dil`, which does the same declaratively:

```dil fragment
Query {
    id: count
    query: "countNotes"                  // a block's id from the .qry
    onFinished: { app.notes = result.value }
    onFailed:   { app.notice = message }
}
Button { text: "Count"; onClicked: { count.run() } }
```

  `samples/qry` is a whole screen written that way;
- `into model "expr"` in the `.qry`, which lands rows straight into a
  row model — see [Threads and models](qry/09-threads-and-models.md).

> **Exercise.** Add a `position` to habits: a `MoveHabit` block that sets it,
> a `Store::move(id, to)`, and up/down entries in the row's swipe. The
> `ORDER BY position, id` is already there.

---

## 6. Step 5 — Pages and routes

A second screen raises the question every app meets: *how does a page ask for
another page?* The page that holds the "Open" button usually cannot see the
`StackView` it is in. rdil's answer is a **route table** — a `.nav` file — and a
**`Navigator`** that turns a call like `Nav.habit(3)` into the push.

### `ui/routes.nav`

```nav
// Habits' routes: the pages opened over the home screen. Any .dil of the app
// calls them as Nav.habit(3) and Nav.settings(); rdilc checks every call.
routes Nav

route habit(habitId: int) -> HabitPage    path "habit/{habitId}"
route settings()          -> SettingsPage
```

Each `route` has a name, typed parameters, and the component it shows. A
parameter must be a property of that component, of the same type: the route
writes it there before the page is pushed. `path` makes the route reachable
from a link too (`Nav.open("habit/3")`, or a deep link when the app declares
`links`). `Nav` is the name the app chose; every `.dil` sees it as a global.
`build.rs` gains `routes: vec!["ui/routes.nav".to_string()]`.

| | |
| --- | --- |
| `Nav.habit(3)` | open the route |
| `Nav.back()` | pop the newest routed page (its `onBackPressed` asked first) |
| `Nav.current`, `Nav.depth`, `Nav.canGoBack` | readable in bindings |
| `Nav.open(url)` | match a link against every `path` |
| `crate::routes_nav::Nav::fn_habit(cx, 3)` | the same from Rust, served at the next frame |

Calls are checked like any call: `Nav.habit("3")` and `Nav.habbit(3)` are
build errors.

### The shell

The home screen becomes the first page of a `StackView`, and a `Navigator`
serves the routes into it:

```dil fragment
    ApplicationWindow {
        anchors.fill: parent

        StackView {
            id: stack
            anchors.fill: parent
            initialItem: home

            Page {
                id: home

                header: ToolBar { ... }
                footer: ToolBar { ... }

                Item {
                    anchors.fill: parent

                    ListView {
                        anchors.fill: parent
                        model: visibleHabits
                        delegate: HabitRow {
                            width: ListView.view.width
                            onCheck: { Tracker.toggleToday(model.id) }
                            onOpen: { Nav.habit(model.id) }
                            onRemove: { Tracker.remove(model.id) }
                        }
                    }
                    ...
                }
            }

            // Held: written here, so it is built with the app and its settings
            // are read back at start, before anyone opens it.
            SettingsPage { id: settingsPage }

            // HabitPage is written nowhere: the route makes one when it opens.
        }

        Navigator {
            routes: Nav
            stack: stack
        }
    }
```

Where a page is written decides how it lives, and rdilc says which for every
route as it builds (`route settings -> SettingsPage: held by settingsPage`,
`route habit -> HabitPage: created on demand`):

- **Held** — written inside the stack. One instance for the app's life; opening
  it again pops back to it. Use it for a page that must exist (or hear things)
  while it is not shown. `SettingsPage` is held because its `persist`
  properties must be read back at start, before anyone opens it.
- **Created** — written nowhere. Made when the route opens it, destroyed after
  it slides out. Each opening is a fresh page. Use it for pages that only matter
  while they are up — most detail pages.

### The habit page

`ui/habit_page.dil` shows one habit: three numbers, five weeks of days to tick,
the name to edit, and Delete.

```dil fragment
import "globals.dil"

// A number with a word under it. A component this small can live in the file
// that uses it; it is still a component of its own, with its own Rust type.
StatCard : Pane {
    required property int    value
    required property string label

    VerticalLayout {
        width: fill
        height: content
        Label { text: "{value}"; fontSize: Theme.headlineFontSize }
        Label { text: label; color: Theme.onSurfaceVariant }
    }
}

HabitPage : Page {
    id: page

    // Written by the route before the page is pushed.
    required property int habitId

    property model<DayCell> days bind "(crate::app::bridge::days(cx))"

    readonly property real cell: Math.floor((page.width - 32) / 7)

    // The Navigator calls this every time the route is served.
    function routed() {
        Tracker.select(page.habitId)
        nameField.text = Tracker.selName
    }

    function save() {
        if nameField.text.trim() != "" && nameField.text != Tracker.selName {
            Tracker.rename(page.habitId, nameField.text)
        }
    }

    function remove() {
        Tracker.remove(page.habitId)
        Toast.show(dTr("Deleted"))
        Nav.back()
    }

    // Back leaves the page; a changed name is kept on the way out.
    onBackPressed: {
        page.save()
        return false
    }

    header: ToolBar {
        ToolButton {
            text: dTr("Back")
            onClicked: { page.save(); Nav.back() }
        }
        Label {
            stretch: 1
            text: Tracker.selName
            fontSize: Theme.titleFontSize
            elide: "ElideRight"
        }
        ToolButton {
            text: dTr("Delete")
            onClicked: { confirm.open() }
        }
    }

    Flickable {
        anchors.fill: parent
        contentHeight: body.height

        VerticalLayout {
            id: body
            width: parent.width
            height: content
            padding: 16
            spacing: 16

            HorizontalLayout {
                width: fill
                height: content
                spacing: 12

                StatCard { stretch: 1; value: Tracker.selStreak; label: dTr("Streak") }
                StatCard { stretch: 1; value: Tracker.selBest; label: dTr("Best") }
                StatCard { stretch: 1; value: Tracker.selTotal; label: dTr("Days done") }
            }

            Label {
                text: dTr("The last five weeks. Tap a day to tick it off or undo it.")
                wrapMode: Text.Wrap
                width: fill
                color: Theme.onSurfaceVariant
            }

            Grid {
                columns: 7
                spacing: 0

                Repeater {
                    model: page.days
                    delegate: Rectangle {
                        width: page.cell
                        height: page.cell
                        radius: page.cell / 2
                        color: model.done ? Theme.primary : "transparent"
                        border.width: model.isToday ? 2 : 0
                        border.color: Theme.primary
                        opacity: model.future ? 0.35 : 1

                        Label {
                            anchors.centerIn: parent
                            text: model.label
                            color: model.done ? Theme.onPrimary : Theme.onSurface
                        }

                        TapHandler {
                            enabled: !model.future
                            onTapped: { Tracker.setDone(page.habitId, model.day, !model.done) }
                        }
                    }
                }
            }

            TextField {
                id: nameField
                width: fill
                placeholderText: dTr("Name")
                onAccepted: { page.save() }
            }
        }
    }

    MessageDialog {
        id: confirm
        title: dTr("Delete this habit?")
        text: dTr("Its whole history goes with it.")
        buttons: MessageDialog.Ok | MessageDialog.Cancel
        onAccepted: { page.remove() }
    }
}
```

What is new here:

- **`required property int habitId`** is the route's parameter. Because the
  page is *created*, every required property has to be a route parameter.
- **`function routed()`** is called by the Navigator after it has written the
  arguments, every time the route is served — the place to load what the page
  shows. Do not bind a routed property where the page is written
  (`HabitPage { habitId: something }`): the route and the binding would fight.
- **One page, one selection.** The page asks `Tracker.select(id)`; the bridge
  publishes the selected habit as `selName`, `selStreak`, `selBest` and
  `selTotal` and fills the `days()` model. When the store changes — a day
  ticked here, a name changed — `refresh()` refreshes the selection too, so
  the page needs no code to stay current.
- **`onBackPressed`** returns `true` to keep the key (an unsaved-changes
  prompt), `false` to let the Navigator pop.
- **`Grid` + `Repeater`** lays out 35 day cells, seven to a row. Each reads its
  row through `model.<field>`. `TapHandler` makes an element tappable without
  making it a button.
- **`StatCard`** is a second component in the same file — fine for a small
  helper only this file uses.
- **`Flickable`** scrolls its content when it is taller than the page;
  `contentHeight: body.height` says how tall that is, and `height: content` on
  the layout makes it as tall as what it holds.
- **`MessageDialog`** is a ready-made confirmation with button flags.

The contract grows to match. In `globals.dil`:

```dil fragment
// One day of the habit page's calendar.
struct DayCell {
    day: int           // the store's day number, handed back by setDone()
    label: string      // "17"
    done: bool
    isToday: bool
    future: bool
}

global Tracker {
    ...
    // The habit the habit page shows (select()), kept up to date as it changes.
    readonly property int    selId: 0         // 0: none, or it was deleted
    readonly property string selName: ""
    readonly property int    selStreak: 0
    readonly property int    selBest: 0
    readonly property int    selTotal: 0      // days done, ever
    ...
    function setDone(id: int, day: int, done: bool) native { crate::app::habit_store::Store::set_done(cx, id as i64, day, done); }
    function select(id: int) native { crate::app::bridge::select(cx, id as i64); }
}
```

and in `bridge.rs`, `refresh_selected()` fills them and the five weeks of
`DayCell`s, starting the week on the day the active language starts it on
(`rdil_text::date::first_day_of_week()`). Read it in `samples/habits/src/bridge.rs`;
it is the same `sync_rows()` over a second row model, keyed by `day`.

### A page that owns its settings

```dil fragment
// Settings: how the app looks. The page owns its own settings -- `persist`
// keeps them across restarts -- and the shell reads them by the page's id, so
// nothing else has to carry them.

SettingsPage : Page {
    id: page

    persist property int themeMode: 0      // 0 follow the system, 1 light, 2 dark

    header: ToolBar {
        ToolButton {
            text: dTr("Back")
            onClicked: { Nav.back() }
        }
        Label {
            stretch: 1
            text: dTr("Settings")
            fontSize: Theme.titleFontSize
        }
    }

    VerticalLayout {
        anchors.fill: parent
        padding: 16
        spacing: 4

        Label {
            text: dTr("Theme")
            fontSize: Theme.largeFontSize
        }
        RadioButton {
            text: dTr("Follow the system")
            checked: page.themeMode == 0
            onClicked: { page.themeMode = 0 }
        }
        RadioButton {
            text: dTr("Light")
            checked: page.themeMode == 1
            onClicked: { page.themeMode = 1 }
        }
        RadioButton {
            text: dTr("Dark")
            checked: page.themeMode == 2
            onClicked: { page.themeMode = 2 }
        }
        Item { height: fill }
    }
}
```

and the shell turns it into the theme with one binding:

```dil fragment
    // The theme follows the settings page's choice, and the system's dark mode
    // while it says so: Screen.darkMode is reactive, so this recomputes when the
    // phone switches.
    readonly property bool dark: settingsPage.themeMode == 0 ? Screen.darkMode
                               : settingsPage.themeMode == 2
    onDarkChanged: { Theme.dark = app.dark }
```

Step 2's `onActivated: { Theme.dark = Screen.darkMode }` is gone: a binding on
`Screen.darkMode` already follows the system, and `onDarkChanged` (a
*watcher*: it runs when the value really changed) pushes it into the `Theme`.

The RadioButtons are bound *to* `themeMode` and write it in `onClicked` — the
same "data down, events up" shape as `HabitRow`, inside one component.

<p align="center">
<img src="images/creating-an-app/final-habit.png" width="300" alt="The habit page: Streak, Best and Days done cards over a five-week grid of days, today ringed">
&nbsp;
<img src="images/creating-an-app/final-settings.png" width="300" alt="The settings page: Theme and Language, each a set of radio buttons">
</p>

> **Exercise.** Add a route `about() -> AboutPage` with the app's version. Make
> it *created*, and call it from a fourth item in the settings page. Then make
> it *held* instead and watch rdilc's note line change.

---

## 7. Step 6 — Time, threads and the platform

Three things every real app needs sooner or later: reacting to time passing,
doing work off the frame thread, and calling something the platform offers.

### Time: a new day under a running app

"Done today" is about *today*. If the app is open at midnight — or sits in the
background overnight — the list must start over. Two hooks cover it:

```rust
// bridge.rs
thread_local! {
    // ...
    /// the day the screens were last worked out for
    static TODAY: Cell<Day> = const { Cell::new(0) };
}

pub fn ensure(cx: &mut Cx) {
    // ...
    refresh(cx); // sets TODAY

    // "Done today" and the streaks are about today: when the date moves on under a
    // running app, work them out again. A minute is soon enough, and an idle app still
    // sleeps between the checks.
    rdil_core::timer::every(cx, 60.0 * 1000.0, activated);
}

/// The app came back to the front: a new day may have started meanwhile.
pub fn activated(cx: &mut Cx) {
    if ENSURED.with(Cell::get) && today() != TODAY.with(Cell::get) {
        refresh(cx);
    }
}
```

```dil fragment
// globals.dil
    function activated() native { crate::app::bridge::activated(cx); }

// habits.dil
    onActivated: { Tracker.activated() }
```

- **`rdil_core::timer::every(cx, ms, f)`** and **`after(cx, ms, f)`**
  are Rust's timers. The callback runs on the frame thread. The host is asked for
  a frame at the next deadline, so the app sleeps until then — a one-minute
  timer costs one wake-up a minute, nothing in between. Keep the
  `TimerHandle`: dropping it does not cancel, `cx.timers().cancel(h)` does.
- **`onActivated`** runs when the app comes back to the foreground; its twin
  **`onSuspended`** runs when it goes away — the last moment to save on a
  phone, which kills apps rather than quitting them.
- In a `.dil`, the equivalent of `every` is the `Timer` element
  (`Timer { interval: 1000; repeat: true; running: true; onTriggered: … }`).
  Use the element for screen behaviour (a clock, a debounce), and Rust timers
  for app behaviour that should not depend on a screen being up.

### Threads: an export on a worker

**Export as CSV** writes every check-in to a file. Disk I/O does not belong on
the frame thread, so it runs on a **`rdil_core::worker::SerialWorker`** — one thread with a
queue — and hands the result back through a **poster**:

```rust
thread_local! {
    /// The thread files are written on: one, so two exports never interleave. Started on
    /// the first post(), stopped (dropping what is queued) at exit.
    static IO: RefCell<rdil_core::worker::SerialWorker> = RefCell::new(rdil_core::worker::SerialWorker::new());
}

/// Writes every check-in to files_dir()/habits.csv on a worker thread; says
/// Tracker.exported(path) when it is done ("" when it failed).
pub fn export_csv(cx: &mut Cx) {
    // The worker gets a copy: it never touches the store, which belongs to the frame
    // thread.
    let snapshot = Store::all();
    let path = format!("{}/habits.csv", rdil_ui::screen::platform::files_dir(cx));
    Tracker::set_exporting(cx, true);
    let poster = rdil_core::PostHost::posted(cx).poster();
    IO.with_borrow_mut(|w| {
        w.post(move || {
            // On the worker's thread: nothing here may touch a screen or a global.
            let mut text = String::from("habit,day\n");
            for h in &snapshot {
                for &d in &h.done {
                    text += &format!("\"{}\",{}\n", h.name, iso_date(d));
                }
            }
            let ok = std::fs::write(&path, text).is_ok();
            // Back to the frame thread, at the top of the next frame.
            poster.post(move |cx: &mut Cx| {
                Tracker::set_exporting(cx, false);
                Tracker::exported(cx, if ok { path } else { String::new() });
            });
        })
    });
}
```

The three rules this code follows are the whole of rdil's threading model:

1. **Hand the worker a copy.** `snapshot` is moved into the closure. The worker
   never reads the store, so the store needs no lock.
2. **Touch nothing of the UI off the frame thread.** No global setter, no
   model, no screen -- and the compiler holds you to it: the context is not `Send`.
3. **Come back through the poster.** It is the one thing any thread may use: the
   task runs at the top of the next frame, on the frame thread, and wakes an
   idle app to do it.

(`std::thread::spawn` + a poster is fine for a one-off; `SerialWorker` is better
for anything repeated, because the work is ordered and the thread is reused.
`rdil_core::worker::Coalescer` batches high-rate writes — a slider dragged against a device —
if you ever need it.)

### Saying "it happened": a global signal

The export finishes later, and the screen has to hear about it. A property says
"this is now true" (`exporting`); a **signal** says "this happened":

```dil fragment
global Tracker {
    ...
    readonly property bool   exporting: false // an export is being written

    // ---- said by Rust -----------------------------------------------------------
    // An export finished: where the file went, or "" when it could not be written.
    signal exported(path: string)
    ...
}
```

Rust raises it as a plain call, `Tracker::exported(cx, path)`. A screen hears
it with **`Connections`**:

```dil fragment
    // What Rust says, heard where the screen can show it.
    Connections {
        target: Tracker
        function onExported(path: string) {
            if path == "" {
                Toast.show(dTr("Could not write the export"), Toast.Long)
            } else {
                Toast.show(dTr("Saved to %1").arg(path), Toast.Long)
            }
        }
    }
```

A signal raised between frames (from a posted task, a network callback) is
held and delivered as the next frame starts. Every live `Connections` hears it,
in the order they connected; one in a page that has been destroyed simply
stops listening.

The menu item uses the property to stay honest while the export runs:

```dil fragment
                    ToolButton {
                        id: moreButton
                        text: dTr("More")
                        onClicked: { more.open() }

                        Menu {
                            id: more
                            MenuItem {
                                text: dTr("Share progress")
                                onTriggered: {
                                    if !Tracker.shareProgress() {
                                        Toast.show(dTr("Nothing to share with here"))
                                    }
                                }
                            }
                            MenuItem {
                                text: Tracker.exporting ? dTr("Exporting...") : dTr("Export as CSV")
                                enabled: !Tracker.exporting
                                onTriggered: { Tracker.exportCsv() }
                            }
                            MenuSeparator {}
                            MenuItem {
                                text: dTr("Settings")
                                onTriggered: { Nav.settings() }
                            }
                        }
                    }
```

A `Menu` written inside a button opens under that button.

### The platform: sharing

`rdil_ui::screen::platform` is the Rust face of what the
operating system offers: the app's folders, the system language, the share
sheet, files the system asks the app to open, permissions. Some of it is
reachable from `.dil` directly (`Screen.*`, `Platform.vibrate()`,
`Platform.requestPermission()`, `Clipboard`); the rest is one native function
away. Sharing the current streaks as text:

```rust
/// The system's share sheet with the current streaks as text.
pub fn share_progress(cx: &mut Cx) -> bool {
    let day = today();
    let mut text = String::new();
    for h in Store::all() {
        let n = streak(&h.done, day);
        if n > 0 {
            text += &format!("{}: {n}{}", h.name, if n == 1 { " day\n" } else { " days in a row\n" });
        }
    }
    if text.is_empty() {
        text = "Starting my habits today.\n".to_string();
    }
    rdil_ui::screen::platform::share_text(cx, &text, "My habits")
}
```

```dil fragment
    function shareProgress() -> bool native { return crate::app::bridge::share_progress(cx); }
```

`share_text()` is Android's share sheet, the Windows share UI, and so on — and
returns `false` where there is none, which the screen turns into a toast.
Sharing the CSV *file* instead is `rdil_ui::screen::platform::share_file()`, which on
Android needs the `file_provider` feature (the build adds the provider to the manifest);
[`TARGETS.md`](TARGETS.md) walks through that and the rest of each platform's
particulars (permissions, saving to user-visible places, opening files).

> **Exercise.** Add `onSuspended: { … }` to the shell and a Rust
> `bridge::suspended()` that cancels `g_midnight`; restart it in `activated()`.
> Then decide whether it was worth it — what does a one-minute timer cost an
> app the system has already stopped drawing?

---

## 8. Step 7 — The network: a `.req`

Habits greets you with a quote of the day, fetched from a public API. As with
SQL, rdil prefers requests **declared** in a file the build checks — a `.req` —
over URLs and JSON keys scattered through the code.

### `src/quotes.req`

```req
// quotes.req -- the one request Habits makes: a quote to start the day with.
//
// rdilc compiles this into a type, and checks the screen's `Request { request:
// "quote" }` against it: a misspelled field is a build error.

Quote {
    id: quote

    url     "https://dummyjson.com/quotes/random"
    header  string "Accept": "application/json"
    timeout connect 10000 read 15000
    retry   1

    // {"id": 12, "quote": "...", "author": "..."}: the two members the screen
    // shows, into a struct rdilc writes. A missing member is "" rather than a
    // failure, so a changed answer degrades instead of breaking.
    result json object {
        type "QuoteOfTheDay"
        member string "quote": ""
        member string "author": ""
    }
}
```

A block is one request: where it goes, its headers, timeouts and retries,
its parameters (none here; `param get int "userId"` would add a typed query
parameter), and how the answer maps into a Rust type. `build.rs` names the
file with `requests: vec!["src/quotes.req".to_string()]` (and the `net` feature), and the
manifest needs `android.permission.INTERNET` (Habits' has it from step 1).

### Sending it from the screen

```dil fragment
    // The last quote that came, kept so a phone offline still shows one.
    persist property string quote: ""
    persist property string quoteAuthor: ""

    // GET the quote. The request's url, headers, timeouts and the walk into
    // `result` were compiled from src/quotes.req; this only says when to send
    // it and what to do with the answer. Its handlers run on the frame thread.
    Request {
        id: quoteReq
        request: "quote"
        onFinished: {
            if result.quote != "" {
                app.quote = result.quote
                app.quoteAuthor = result.author
            }
        }
        onFailed: { console.log("quote: {failure} {status} {message}") }
    }

    Component.onCompleted: {
        Theme.dark = app.dark
        Tracker.start()
        quoteReq.send()
    }
```

- The **`Request` element** names a block by its id. Fields the block declares
  are properties of the element, checked by rdilc; `result` is the typed
  answer (`result.quote` is a `string` because the `.req` says so).
- **`onFinished` / `onFailed`** run on the frame thread, so they may set
  properties directly. `busy`, `status` and `cancel()` are there too.
- The answer is **cached in `persist` properties**: the screen shows yesterday's
  quote immediately, and the new one replaces it when it arrives. Offline, the
  user still sees something. That one decision — *show what you have, then
  update* — is most of what makes a networked app feel fast.
- `console.log()` goes to logcat on Android and stderr on the desktop.

The quote sits above the list as the `ListView`'s `header`, and exists only
while there is a quote:

```dil fragment
                        // An `if` block: the card exists while there is a quote,
                        // and the header, sized to its content, is empty without it.
                        header: VerticalLayout {
                            width: list.width
                            height: content

                            if app.quote != "" {
                                Pane {
                                    width: fill

                                    VerticalLayout {
                                        width: fill
                                        height: content
                                        spacing: 4
                                        Label {
                                            width: fill
                                            text: "“{app.quote}”"
                                            wrapMode: Text.Wrap
                                            font.italic: true
                                        }
                                        Label {
                                            width: fill
                                            horizontalAlignment: Text.AlignRight
                                            text: app.quoteAuthor
                                            color: Theme.onSurfaceVariant
                                        }
                                    }
                                }
                            }
                        }
```

An **`if` block** makes its element while the condition holds and destroys it
when it stops — unlike `visible: false`, which keeps the element (and its room
in some layouts). A first attempt wrote `height: app.quote != "" ? content : 0`
on the Pane: rdilc refuses it, because `content` is a size *rule*, not a value
an expression can produce. The `if` block is the rdil way to say "this part of
the screen exists only sometimes".

### When the request belongs in Rust

The `Request` element is right when a screen owns the request. When the answer
feeds the app's model — a sync, a download the store keeps — send it from Rust
instead: rdilc wrote a type per block (`crate::req::Quote` here), with a `send()` that
calls back on the frame thread, or use `rdil_net` directly. The reference's
[Networking](REFERENCE.md#networking) and
[Declared requests](REFERENCE.md#declared-requests-req) sections cover both,
with `samples/api` and `samples/fetch` as worked examples.

---

## 9. Step 8 — Tests

rdil has its own test framework, **rdil Test** (`rdil-test`), in the spirit of
the usual C++ and UI test frameworks. Habits gets two kinds of test, the two kinds almost
every app wants:

- **Plain Rust tests** of the rules: the day arithmetic and the streaks.
- **Screen tests** of a component, driven headless the way a finger would
  drive it.

### Making the rules testable

A test is easiest when the code under test opens nothing. Step 8 moves the day
arithmetic out of `habit_store.rs` and `bridge.rs` into its own file,
`src/days.rs`, where every function is pure:

```rust
// src/days.rs -- days and streaks: the arithmetic the app is about, with no database, no
// clock it cannot be handed and no UI. Everything here is a pure function, so
// tests/habits_test.rs checks it without opening anything.

pub type Day = i32;

pub struct Civil {
    pub y: i32,
    pub m: i32, // 1..12
    pub d: i32, // 1..31
}

pub fn days_from_civil(y: i32, m: i32, d: i32) -> Day { /* .. */ }
pub fn civil(z: Day) -> Civil { /* .. */ }
pub fn iso_date(day: Day) -> String { /* "2026-10-19" */ }
pub fn weekday(day: Day) -> i32 { /* 0 Sunday .. 6 Saturday */ }

pub fn today() -> Day { /* .. */ }

pub fn streak(done: &[Day], today: Day) -> i32 { /* .. */ }
pub fn best_streak(done: &[Day]) -> i32 { /* .. */ }
```

Note `streak(done, today)` takes *today* as a parameter instead of calling
`today()` itself. That one choice is what lets a test say "suppose today is day
100" — the most common reason code is hard to test is that it reads the clock.

### `tests/Cargo.toml`

```toml
# tests/Cargo.toml -- one test program, a workspace of its own as the app is
[package]
name = "habits-tests"
version = "0.0.0"
edition = "2024"
publish = false

[workspace]

[dependencies]
rdil-ui = "1"
rdil-core = "1"
rdil-text = "1"
rdil-test = { version = "1", features = ["screen"] }

[build-dependencies]
rdilc = "1"

[[test]]
name = "habits_test"
path = "habits_test.rs"
harness = false
```

```rust
// tests/build.rs: the row component and its TestCase, with reflection (`hooks`) so a test
// finds elements and spies on callbacks
fn main() {
    let opt = rdilc::build::Options { hooks: true, ..Default::default() };
    rdilc::build::app(&["../ui/habit_row.dil", "habit_row.test.dil"], &opt);
}
```

A test crate beside the app makes one desktop test program (`harness = false`: rdil Test
is the runner). Its `build.rs` compiles the screens under test and any `TestCase` files,
with `hooks: true` so the tests can find elements and spy on callbacks. It is a crate of
its own, so it builds for the desktop whatever the app targets.

### Rust tests

```rust
// tests/habits_test.rs
include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));

#[path = "../src/days.rs"]
mod days;

use days::*;
use rdil_test::{compare, rdil_test, rdil_test_main};

rdil_test!(Days, civil_round_trip, {
    compare!(days_from_civil(1970, 1, 1), 0);
    compare!(iso_date(days_from_civil(2026, 10, 19)), "2026-10-19");
    compare!(iso_date(days_from_civil(2024, 2, 29) + 1), "2024-03-01"); // a leap year
    compare!(iso_date(days_from_civil(2025, 12, 31) + 1), "2026-01-01");
});
rdil_test!(Streaks, yesterday_keeps_it_alive, {
    // Not done yet today: the streak that reached yesterday still counts...
    let done = [98, 99];
    compare!(streak(&done, 100), 2);
    // ...but one that stopped the day before is broken.
    compare!(streak(&done, 101), 0);
});
rdil_test!(Streaks, best_is_the_longest_run, {
    compare!(best_streak(&[1, 2, 3, 10, 11, 20, 21, 22, 23]), 4);
    compare!(best_streak(&[5]), 1);
});
rdil_test_main!();
```

`VERIFY(cond)` and `COMPARE(actual, expected)` fail the test and stop it;
`EXPECT` and `EXPECT_COMPARE` report and carry on. A failing `COMPARE` prints
both values.

### A screen test, written in rdil

`HabitRow`'s whole job is to show what it is given and to say what was tapped,
so that is what its test checks. A **`TestCase`** is a component whose
`test_*` functions are tests, with actions (`tap`, `swipe`, `type`, `back`,
`keyClick`) and checks (`compare`, `verify`, `tryCompare`) built in:

```dil fragment
// tests/habit_row.test.dil
import "../ui/habit_row.dil"

HabitRowTest : TestCase {
    id: tc

    property int checks: 0
    property int opens: 0
    property int streakDays: 3

    Column {
        width: 360

        HabitRow {
            id: row
            width: 360
            name: "Walk"
            doneToday: false
            streak: tc.streakDays
            onCheck: { tc.checks += 1 }
            onOpen: { tc.opens += 1 }
        }
    }

    function init() {
        tc.checks = 0
        tc.opens = 0
        tc.streakDays = 3
    }

    function test_shows_the_name() {
        verify(row.name == "Walk")
        tap("text:'Walk'")
        compare(tc.opens, 1)
        compare(tc.checks, 0)
    }

    function test_check_box_says_check() {
        tap("CheckBox")
        compare(tc.opens, 0)
        compare(tc.checks, 1)
    }

    rows test_streak_line {
        row "none" { days: 0; want: "No streak yet" }
        row "some" { days: 5; want: "5 day(s) in a row" }
    }
    function test_streak_line(days: int, want: string) {
        tc.streakDays = days
        wait(50)
        // The label is found by its text: a tap on a missing one fails the test.
        tap(`text:'${want}'`)
        compare(tc.opens, 1)
    }
}
```

- **Selectors** find what to act on: `"CheckBox"` (a type — the first one),
  `"text:'Walk'"` (by text — the text is quoted; `"text:Walk"` is a "bad
  selector"), `"#id"`, `"role:"`/`"name:"` (by `Accessible.*`),
  `"Column > HabitRow"`, `"Button{text='Save'}"`, `"Label:nth(1)"`.
- **`init()`** runs before each test. The `TestCase` instance is kept for the
  whole file, so reset what tests change.
- **`rows test_x { row "name" { … } }`** is data-driven: the function runs once
  per row, with the row's values as arguments.
- **`wait(ms)`** advances a *virtual* clock: animations and timers run, but the
  test does not actually sleep.

The same thing from Rust uses `rdil_test::screen::Screen<T>`, which is handy when a test
needs Rust state set up first (in `tests/habits_test.rs`):

```rust
use habit_row::HabitRow;
use rdil_test::screen::{Screen, ScreenOptions};

rdil_test!(HabitRowScreen, check_box_says_check, {
    let opts = ScreenOptions { width: 360.0, height: 120.0, ..ScreenOptions::default() };
    let mut s: Screen<HabitRow> = Screen::with(opts);
    s.call_with(|k, cx, c| k.set_name(cx, c, "Walk".to_string()));
    s.settle(2000); // frames until nothing moves
    let checks = s.spy("check"); // the component's own callback
    let opens = s.spy("open");
    s.tap("CheckBox");
    compare!(checks.count(), 1);
    compare!(opens.count(), 0);
});
rdil_test!(HabitRowScreen, streak_line_follows_the_streak, {
    let mut s: Screen<HabitRow> = Screen::with(ScreenOptions::default());
    s.call_with(|k, cx, c| k.set_name(cx, c, "Read".to_string()));
    s.settle(2000);
    compare!(s.text("Label:nth(1)"), "No streak yet");
    s.call_with(|k, cx, c| k.set_streak(cx, c, 12));
    s.settle(2000); // one frame recomputes what reads it
    compare!(s.text("Label:nth(1)"), "12 day(s) in a row");
});```

`s` derefs to the generated `HabitRow` itself — its getters, typed; `call_with` reaches its
setters.
A value set from outside a frame is only recomputed into what reads it at the
next frame; `settle()` always runs one before it waits for the screen to go
idle, so reading the label after it sees the new streak. (A plain `s.frame()`
does the same when nothing animates.)

### What the tests found

The first run of this suite failed, and it is worth saying how, because it is
why tests are worth writing even for a row of a list:

- `test_check_box_says_check` reported `opens: 1, checks: 0`. In the first
  version of `HabitRow` the check box was *inside* the SwipeDelegate's
  `contentItem`, and a tap there went to the delegate. The app looked right and
  every tap on a check box opened the habit instead of ticking it. A probe
  (DIL's `tests/guide-creating-an-app/delegate-tap`) narrowed it down: an
  `ItemDelegate`'s content gets its own taps, a `SwipeDelegate`'s does not.
  `HabitRow` now keeps the check box beside the delegate (step 2 shows the
  final version). The rdil bug was fixed on 2026-10-19, so the test is also a
  regression test: a test that catches a framework bug is worth keeping.
- The text selectors were unquoted, and the Rust test set a property without
  drawing a frame — both mistakes in the tests, both now shown corrected
  above.

### Running them

```powershell
cargo test --manifest-path samples\habits\tests\Cargo.toml --target-dir target   # build and run; one table
```

or with the workspace's runner:

```powershell
.\tests\rdil-test.ps1 -Filter habits     # with every other suite of the workspace's runner
```

`tests\rdil-test.ps1` with no arguments runs every suite of rdil's workspace — it finds
every test program with `harness = false`.

**What about the store?** Testing `Store` means a database. An engine suite
compiles its `.qry` into the test, opens a SQLite
file in a temporary folder per test and fakes the clock — the same is done in a test
crate with `queries` in its `build.rs`, when your store grows rules worth that. Pictures can be
checked too: `s.grab().matches("golden/row.png")` compares a rendering with a
stored PNG.

---

## 10. Step 9 — Other languages

Every string a person reads has gone through `dTr()` since step 1, so the app
is ready to be translated. Translations are gettext `.po` files, compiled into
the app as tables — a language costs its strings and nothing else, and one
that is not built in costs nothing.

### Writing translatable text

Three rules, all of which Habits already follows:

```dil
text: dTr("Habits")                                                  // a plain string
text: dTr("%1 of %2 done today").arg(Tracker.doneToday).arg(Tracker.total)   // values as %1, %2
text: dTr("%n day(s) in a row", "", row.streak)                      // a count: plural forms
```

- **Never interpolate inside `dTr`.** `dTr("{a} of {b} done")` would look up
  the *finished* sentence ("3 of 5 done") in the catalog, which is never there.
  rdilc warns about it. Use `%1`…`%9` and `.arg()`.
- **Counts use `%n` and the third argument.** The catalog then picks the right
  plural form for the number — one form in Japanese, two in English and
  Portuguese, three in Polish. Without a catalog, the source text is shown as
  written, which is why English source strings are written "day(s)", the
  convention.
- **Do not translate a language's own name** ("English", "Português
  (Brasil)") — it is how its speakers find it in the list.

### The catalog

DIL's `dilc --extract-strings` writes a template of every `dTr()` literal (rdilc has no
extractor yet; the `.dil` files are the same). It
checks each file as a build would, so give it what the build gives the
screens: the routes, the queries and the requests.

```powershell
# DIL's extractor (rdilc has none yet) reads the same .dil files
cd samples\habits
..\..\..\build\dilc\bin\dilc.exe --extract-strings i18n\habits.pot ui\habits.dil ui\habit_row.dil ui\habit_page.dil ui\settings_page.dil `
    --routes ui\routes.nav --queries src\habits.qry --requests src\quotes.req
```

(Before 2026-10-19 `--extract-strings` did not take `--routes`, and a screen
that calls `Nav.*` stopped it with "unknown name 'Nav'";
DIL's `tools/docs-guides/creating-an-app/extract_qstr.py`, which reads the source
text instead, is kept for that older rdilc.)

Copy the template to `i18n/pt_BR.po`, fill in the header's `Language` and
`Plural-Forms`, and translate each `msgstr` — by hand or in any `.po` editor
(Poedit, Lokalize, Weblate):

```po
msgid ""
msgstr ""
"Content-Type: text/plain; charset=UTF-8\n"
"Language: pt_BR\n"
"Plural-Forms: nplurals=2; plural=(n > 1);\n"

#: ui/habits.dil:96
msgid "Habits"
msgstr "Hábitos"

#: ui/habits.dil:136
msgid "%1 of %2 done today"
msgstr "%1 de %2 feitos hoje"

#: ui/habit_row.dil:60
msgid "%n day(s) in a row"
msgid_plural "%n day(s) in a row"
msgstr[0] "%n dia seguido"
msgstr[1] "%n dias seguidos"
```

An entry left empty falls back to the source text, so a half-translated
catalog is never broken — just partly English.

### Building it in

`rdilc --compile-catalog pt_BR.po -o <dir>` turns a `.po` into a Rust catalog module, which
registers itself when the program starts. The build does that for each `.po` that
`translations` names, with the `translations` feature:

```toml
# Cargo.toml: each i18n/<lang>.po, a table compiled into the app; a language not listed costs nothing
[features]
default = ["accessibility", "translations"]
translations = ["rdil/translations"]

[package.metadata.rdil]
translations = ["i18n/pt_BR.po"]
```

The preview does not get the catalogs, so it shows the source text.

### Which language

With a catalog built in, **the app follows the system's languages without any
code**: before `main`'s closure runs, the host hands `rdil_text::i18n` the person's list
(most preferred first) and picks the best match among what the app ships —
`pt-BR` matches `pt_BR`, `pt-PT` falls back to it too, and anything else gets
the source text. When the person changes the system language while the app
runs, it follows (on Android, add `locale` to the activity's
`android:configChanges`, as Habits' manifest does, or the activity is restarted
instead).

An app that lets the user choose calls `rdil_text::i18n::set_language()`. Habits
puts that behind a native function and a setting:

```dil fragment
// globals.dil
...
    // "" follows the system's languages; anything else is a language the app
    // ships a catalog for ("pt_BR"), or "en" for the source text.
    function setLanguage(tag: string) native {
        if tag.is_empty() {
            rdil_text::i18n::set_follow_system(true);
        } else {
            rdil_text::i18n::set_language(&tag);
        }
    }
```

```dil fragment
// settings_page.dil
    persist property string languageTag: ""   // "" follow the system, "en", "pt_BR"

    // The language is Rust's to set (rdil_text::i18n); the page only remembers it.
    // Applied when the page is built -- at start, since the page is held -- and
    // whenever it changes.
    Component.onCompleted: { Tracker.setLanguage(page.languageTag) }
    onLanguageTagChanged: { Tracker.setLanguage(page.languageTag) }
    ...
        // RadioButtons are exclusive with their siblings: each set of choices
        // is a column of its own, or picking a language would uncheck the theme.
        VerticalLayout {
            width: fill
            height: content
            RadioButton {
                text: dTr("Follow the system")
                checked: page.languageTag == ""
                onClicked: { page.languageTag = "" }
            }
            ...
            RadioButton {
                text: "Português (Brasil)"
                checked: page.languageTag == "pt_BR"
                onClicked: { page.languageTag = "pt_BR" }
            }
        }
```

The theme's three RadioButtons move into a column of their own too. Written as
six siblings, they were *one* exclusive set — the preview showed the theme
unchecked as soon as a language was picked.

Changing the language recomputes exactly the bindings that call `dTr()` and
lays the screen out again, in one frame — no restart.

> The property is `languageTag` because it is what the setting holds (a BCP 47
> tag). A property called `language` works too since 2026-10-19; before that,
> in a component that calls `dTr()`, it collided with the slot rdilc uses for
> "the active language changed" (`redefinition of enumerator 'S_language'`;
> the old reproduction is in DIL's `tools/docs-guides/creating-an-app/dilc-bug-language/`).

Numbers and dates follow the language too: `n.toLocaleString()` in a binding
groups digits and picks the decimal separator, and `Date`'s `toLocaleString()` writes
dates the language's way. Right-to-left languages mirror the layout
automatically. See [Translations](REFERENCE.md#translations) and
[Dates and calendars](REFERENCE.md#dates-and-calendars) in the reference.

---

## 11. Architecture: the rules of thumb

Everything the steps did, as rules you can apply to the next app.

### Where state lives

| state | lives in | example in Habits |
| --- | --- | --- |
| what is true for the app (records, rules, results) | Rust: a store or an engine | `app::habit_store::Store` |
| how that is shown (rows, counts, the selection) | a global's `readonly` properties and row models, written by the bridge | `Tracker.total`, `rows()`, `days()` |
| how *this screen* is shown (a filter, a tab, which dialog) | the screen's own properties | `hideDone`, `nameField.text` |
| a setting a page owns | `persist property` on that page | `SettingsPage.themeMode` |
| a cached answer from the network | `persist property` (small) or the store (large) | `quote`, `quoteAuthor` |
| an error the user should see | a property, not a log line | `Tracker.problem` |
| "this happened" (an export finished) | a global `signal` | `Tracker.exported` |

### The contract file

- **One `globals.dil` per domain**, holding the row structs, the global's
  `readonly` properties, its `signal`s and its native functions. A bigger app
  has several (`Tracker`, `Sync`, `Device`); an app has one, another app several.
- **Native functions are thin.** One line that calls into Rust — never logic.
  The logic is then testable and debuggable as ordinary Rust, and the `.dil`
  shows at a glance everything the screens can ask for.
- **Readonly globals are written in one place**, the bridge's `refresh()`,
  driven by the store's change notice. Screens never compute what Rust already
  knows.
- **Ids cross the boundary.** Not row indexes (meaningless once a list is
  filtered), not pointers (nothing keeps them alive).

### Components

- **Data down, events up.** A component takes what it shows as properties
  (`required` when it cannot do without) and reports what happened as
  callbacks. It never reaches out to change what it was given.
- **Small and many.** A component is a Rust class; there is no cost in having
  dozens. One per file, named like the file, except for tiny helpers used by
  one file (`StatCard`).
- **Prefix reads with ids** (`app.habits`, `row.name`, `page.habitId`): it says
  whose property it is at the point of use, and it survives moving code
  between components.
- **Write in handlers, read in bindings.** If you want a binding to "do"
  something, you want a watcher (`onXChanged`) or a handler instead.

### Rust

- **The store knows nothing of the screens.** No generated type, no global.
  That is what makes it testable from a plain `rdil_test!`, and reusable from a
  command-line tool or a background job.
- **Pure functions for rules**, with the clock passed in (`streak(done, today)`).
- **One thread owns the store**: the frame thread. Work elsewhere gets a copy
  and comes back through a poster.
- **Keep models in step, do not rebuild them.** A keyed `sync_rows()` turns
  "here is the new list" into minimal notices, so delegates keep their state.
- **Open things before the first frame** (`main.rs` → `ensure()`), and make
  the preview's entry point (`rows()`) call the same `ensure()`.

### Build

- **Opt in to what you use** — the features (`accessibility`, `sql`, `audio`,
  `bluetooth`, `notifications`…) and `build.rs`'s `queries`, `requests`, `routes`. An app
  pays (in size, in build time) only for the modules it names. `tools\size-report.ps1` shows what
  each costs.
- **Declare, do not scatter.** SQL in `.qry`, HTTP in `.req`, navigation in
  `.nav`: each is checked at build time, and each is the one place to look.
- **Keep the app's Rust in modules `main.rs` declares**, so the preview compiles the same
  code, and what you see on the desktop is what the phone runs.

---

## 12. Common mistakes

| symptom | cause | fix |
| --- | --- | --- |
| `error: 'X' is the name of both a component and a type` | a struct and a component share a name (components, structs, enums and globals share one namespace) | rename one: `HabitInfo` for the row data, `HabitRow` for the component |
| `'bump' assigns 'n', so a binding cannot call it; call it from a handler` | a binding calls a function that assigns something | compute in the binding, assign in a handler or a watcher (`onXChanged`) |
| the screen does not update after Rust changed something | Rust wrote a field directly, or changed the rows without a notice | use the setter (`Tracker::set_x(cx, ..)`) and the model's methods (`set/insert/remove`) |
| the screen only updates when you touch it | Rust changed state outside a frame without waking the app | post the change (it wakes the host), or `cx.tree.want_next_frame()` |
| a delegate loses its state (swipe, animation) on every change | the model is reset (`assign`, `reset()`) instead of updated row by row | sync by key, as `sync_rows()` does |
| `dTr over a string with { } holes cannot be translated` (warning) | `{x}` interpolation inside `dTr` | `dTr("%1 …").arg(x)` |
| `'Accessible.role' … are left out` (warning) | `Accessible.*` written without the `accessibility` feature | turn it on, or drop the lines |
| `'content' is only valid as a width: or height: value` | `content` inside an expression | an `if` block, or a fixed size |
| `'implicitHeight' of a Pane is placed by what it is attached to` | reading a size the layout decides | let the layout decide (`height: content`), or restructure |
| a routed page shows stale data | the page loads in `Component.onCompleted` (once) instead of `routed()` (every time) | load in `function routed()` |
| a held page's route argument flickers or is overwritten | the page is also given that property where it is written | do not bind a routed property where the page is written |
| a setting is lost on Android but not in the preview | saved in `Component.onDestruction`, which a killed app never runs | save as you go (`persist` does), or in `onSuspended` |
| the preview shows nothing from Rust | nothing calls `ensure()` in the preview (it does not run `main.rs`) | make the model accessor call `ensure()` |
| two sets of RadioButtons uncheck each other | RadioButtons are exclusive with their siblings | put each set in a layout of its own, or a `ButtonGroup` |
| a tap on a control inside a `SwipeDelegate`'s `contentItem` opens the row instead | rdil before 2026-10-19: the delegate took the tap | update rdil; or put the control beside the SwipeDelegate |
| a test's `tap("text:Walk")` says "bad selector" | text selectors are quoted | `tap("text:'Walk'")` |
| a Rust test sees the old value right after a setter through `call_with` | a setter between frames is recomputed into what reads it at the next frame | `s.frame()` or `s.settle()` before reading |
| `build.ps1` fails reading the manifest | `--` inside an XML comment (not allowed by XML) | use a different dash in manifest comments |

---

## 13. Where to go next

**In this repository**

| to … | read |
| --- | --- |
| know every control and its options | [`docs/controls/`](controls/README.md) |
| talk to Bluetooth devices | [`docs/BLUETOOTH.md`](BLUETOOTH.md) |
| play, record and synthesise sound | [`docs/AUDIO.md`](AUDIO.md) |
| handle what differs between Android, Windows, Linux and macOS (sharing, permissions, files) | [`docs/TARGETS.md`](TARGETS.md) |
| write SQL in `.qry` files in depth | [`docs/qry/`](qry/README.md) |
| chase a layout bug, or memory on Android | [`docs/debugging/`](debugging/) |
| look anything up | [`REFERENCE.md`](REFERENCE.md) — the language, every element, every module |

**Apps to read, smallest first**

| app | what it adds to this guide |
| --- | --- |
| `samples/notes` | a complete app in rdil alone, no Rust |
| `samples/qry`, `samples/api` | the `Query` and `Request` elements, a screen each |

**Sections of the reference this guide leaned on**

[Properties](REFERENCE.md#properties) ·
[Functions](REFERENCE.md#functions) ·
[Native Rust](REFERENCE.md#native-rust) ·
[Enums, structs and lists](REFERENCE.md#enums-structs-and-lists) ·
[Models](REFERENCE.md#models) ·
[Globals](REFERENCE.md#globals) ·
[Controls](REFERENCE.md#controls) ·
[Navigation](REFERENCE.md#navigation-routes-and-the-navigator) ·
[Timers for C++](REFERENCE.md#timers-for-rust) ·
[A background thread](REFERENCE.md#a-background-thread-serialworker-and-coalescer) ·
[An app project](REFERENCE.md#an-app-project) ·
[The desktop preview](REFERENCE.md#the-desktop-preview) ·
[Testing](REFERENCE.md#testing)
