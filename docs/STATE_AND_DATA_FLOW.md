# State and data flow in rdil: a cookbook

[Creating an app](CREATING_AN_APP.md) builds one app from nothing: the project,
the first screen, Rust behind it, a list. This guide comes after it. It is a
collection of **recipes** for the questions every app of any size runs into:

- where does this value live: in the page, in a global, in Rust?
- how does Rust tell the screen something changed, and how does the screen ask Rust for something?
- how do I edit a copy of something and know whether it is dirty?
- what do I put on screen while a request is in flight, failed, or came back empty?
- how do I undo things?
- why does my watcher run eight times, and why did my binding stop following?

Each recipe has the same shape: **the problem**, **the rdil solution** (a `.dil`, and
the Rust when there is some), **why it works** (what the compiler does with it), and
**variations**. The recipes build on each other, so the first time through read them
in order; after that, the [cheat sheet](#cheat-sheet) at the end is the index.

## The sample

Every example here is compiled. They come from one small app,
[`samples/stateguide`](../samples/stateguide), a pantry list with a page per recipe:

```powershell
.\build.ps1 samples\stateguide                  # an APK
.\tools\preview.ps1 -App samples\stateguide    # run it on the desktop
```

| file | recipe |
| --- | --- |
| `app.rs` | the Rust "business layer": items, a model, an optimistic toggle, a worker thread |
| `ui/globals.dil` | the `Session`, `Pantry` and `Picks` globals, the row structs |
| `ui/main.dil` | the shell: a StackView, its Navigator, one listener for toasts |
| `ui/where_page.dil` | 1. where state lives |
| `ui/lists_page.dil`, `ui/detail_page.dil` | 4 and 5. lists, master and detail, optimistic updates |
| `ui/form_page.dil`, `ui/presets_page.dil` | 6 and 8. a form, and a page that answers |
| `ui/twoway_page.dil` | 7. two-way bindings |
| `ui/loading_page.dil`, `stateguide.req` | 9. loading states |
| `ui/undo_page.dil` | 11. undo and redo |
| `ui/settings_page.dil` | 12. persist and Settings |
| `ui/watch_page.dil` | 13. watchers, Connections, Binding, debouncing |

![The sample's home page](images/state/home.png)

Snippets that are not in the sample (mostly the mistakes) are in
DIL's `tools/docs-guides/state/cases/`, one `.dil` each, with what rdilc says about them.

---

## 0. Four rules underneath every recipe

Every recipe in this guide follows from four facts about how rdil runs. They are worth
reading once, because rdil is compiled underneath.

**1. A write is a setter, and a setter is one OR.** `rdilc` works out every binding's
dependencies when it compiles the `.dil`. A property write compiles to its setter,
which compares the value, stores it, and ORs a constant bitmask into the component's
dirty set. At the next recompute, the bindings in that mask run, in dependency
order, as straight-line Rust, and nothing else does. There is no dependency tracking
at run time. That is why rdil is fast, and also why some things are compile errors
here that are run-time warnings elsewhere: a binding cycle, a binding calling a
function that writes, a two-way ring.

**2. A binding says what a value *is*; a handler says what to *do*.** A binding
(`text: "{count} items"`) must not change anything, and rdilc enforces it: a function
that assigns a property, or emits a signal, can only be called from a handler
(`onClicked`, `onXChanged`, `Component.onCompleted`, `routed()`, ...).

```dil fragment
// tools/docs-guides/state/cases/err_write_in_binding.dil
Writes : Item {
    property int taps: 0
    function bump() -> int { taps += 1; return taps }
    Text { text: "{bump()}" }
}
```

```
err_write_in_binding.dil:4:24: error: 'bump' assigns 'taps', so a binding cannot call it; call it from a handler
```

**3. Assigning a bound property replaces its binding**. `property int
shown: total` follows `total` until a handler, Rust, or the place the component is
used gives `shown` a value of its own; from then on it keeps that value. A
`readonly property` keeps its binding forever, and nothing outside the component may
give it a value. **Make every derived value `readonly`** unless you mean to let it be
overridden. Then a stray assignment is a compile error, not a binding that quietly
stops following.

**4. There is one frame thread.** Bindings, handlers, `rdil_net` callbacks, timers,
`.req` results, native-object signals and global signals all run on it. Rust that
works on a thread of its own hands its result back with a poster (`rdil_core::PostHost::posted(cx).poster()`). Recipe 15
covers this.

---

## 1. Where state lives

**The problem.** A value has to live somewhere. Put it too low (in a delegate) and the
page that needs it cannot see it; too high (in a global) and every screen depends
on it; in the wrong language and you write glue for nothing.

**The rdil solution.** There are five homes. Pick the lowest one that every reader can
reach:

| home | written as | lives as long as | reach it from | good for |
| --- | --- | --- | --- | --- |
| an element's own property | `property bool open` on a delegate or any child | the element (one per copy in a repeated block) | that element, and `<id>.open` | "this row is expanded", "this card is pressed" |
| the component's property | `property int localTaps` on the root | the component (a created page: until popped) | the component, and its instance's parent | a page's working state, a form's draft |
| a global | `global Session { property int taps }` | the process | every `.dil` that imports the file, and Rust (`crate::globals::Session::set_taps(cx, ..)`) | UI state the whole app shares: the theme, the signed-in user's name |
| Rust behind a global | `readonly property` that Rust sets, plus native functions | whatever Rust decides | every `.dil`, through the global | domain data and rules: the items, the sync, the database |
| `persist` / Settings | `persist property int tab` | across restarts | the component that declares it | what the user expects to find again (recipe 12) |

`ui/where_page.dil` counts taps in four of them:

```dil fragment
WherePage : Page {
    id: page

    // 1. The page's own: gone when the page is (this page is created by its
    //    route, so every visit starts at 0).
    property int localTaps: 0

    // Derived: worked out again whenever localTaps changes. Nothing writes it.
    readonly property string verdict: page.localTaps == 0 ? dTr("not yet")
                                    : page.localTaps < 5  ? dTr("warming up")
                                                          : dTr("enthusiastic")

    header: PageBar { title: dTr("Where state lives") }

    ScrollView {
        anchors.fill: parent
        Column {
            width: page.width
            padding: 16
            spacing: 10

            Label { text: "Page: {page.localTaps} taps, {page.verdict}" }
            Button { text: dTr("Tap the page"); onClicked: { page.localTaps += 1 } }

            // 2. A global: one value for the whole app, read from any file.
            Label { text: "Session: {Session.taps} taps" }
            Button { text: dTr("Tap the session"); onClicked: { Session.taps += 1 } }

            // 3. C++: the pantry owns its items; the page asks, C++ answers by
            //    publishing Pantry.count and Pantry.left.
            Label { text: "Pantry: {Pantry.count} items, {Pantry.left} left" }
            Button {
                text: dTr("Add an item (C++)")
                onClicked: { Pantry.add("Item {Pantry.count + 1}", 1) }
            }

            // 4. A delegate's own: one `open` per copy, kept with its row.
            Repeater {
                model: 3
                delegate: Rectangle {
                    required property int index
                    property bool open: false
                    width: page.width - 32
                    height: open ? 64 : 36
                    radius: 6
                    color: open ? Theme.accent : Theme.buttonColor
                    Label {
                        x: 12
                        anchors.verticalCenter: parent.verticalCenter
                        text: "Row {index}: {open ? \"open\" : \"closed\"}"
                    }
                    TapHandler { onTapped: { open = !open } }
                }
            }
        }
    }
}
```

The global is two lines in `ui/globals.dil`:

```dil
global Session
{
    property int taps: 0
}
```

**Why it works.** A global is one static per property, each with a version counter.
A component that reads `Session.taps` compares that counter once a frame and
dirties exactly the bindings that read it. So the home page's line
(`"{Pantry.count} items, ... {Session.taps} taps"`, in `main.dil`) and this page's
line update in the same frame, and neither knows the other exists.

A delegate's own property is stored once per copy, and the copy follows its row: a
row inserted above it does not move `open` to another row.

**Rules of thumb.**

- Start low. Move a value up only when a second reader appears.
- A value that two pages need is a global, not a property one page passes to the
  other. Routes carry *which* thing a page shows (an id), not the thing itself
  (recipe 8).
- Rules (what may be deleted, what "left" means, what a sync does) belong in Rust
  behind a global. The screen asks, Rust decides and publishes, and the screen
  follows. That is recipe 2.
- Do not mirror state. If Rust has the list, the page does not keep a copy of it
  "for display". It binds to Rust's model (recipe 4).

---

## 2. Talking to Rust: down and back up

**The problem.** The domain lives in Rust: the items, the rules, the database, the
network. The screen has to show it, ask it to change, and hear when it changes by
itself.

**The rdil solution.** A global is the boundary. Its readonly properties are what Rust
publishes. Its native functions are what the screen may ask. Its signals are what
Rust announces. This is `ui/globals.dil`'s `Pantry`:

```dil fragment
global Pantry
{
    // ---- published by the app's Rust (app.rs) ------------------------------------
    readonly property int  count: 0
    readonly property int  left: 0
    readonly property bool importing: false
    readonly property bool canRestore: false

    // ---- a switch the lists page flips: the fake server fails what follows ----
    property bool failSync: false

    // ---- what the pantry announces --------------------------------------------
    signal toast(text: string)
    signal itemChanged(id: int)

    // ---- what the screens may ask ----------------------------------------------
    function start() native {
        crate::app::pantry::start(cx);
    }
    function add(name: string, qty: int) -> int native {
        return crate::app::pantry::add(cx, &name, qty);
    }
    function save(id: int, name: string, qty: int) native {
        crate::app::pantry::save(cx, id, &name, qty);
    }
    function toggle(id: int) native {
        crate::app::pantry::toggle(cx, id);
    }
    function remove(id: int) native {
        crate::app::pantry::remove(cx, id);
    }
    function restore() native {
        crate::app::pantry::restore_last_removed(cx);
    }
    function importSlowly(n: int) native {
        crate::app::pantry::import_slowly(cx, n);
    }

    // For handlers: what an item is right now.
    function loadName(id: int) -> string native {
        return crate::app::pantry::name_of(cx, id);
    }
    function loadQty(id: int) -> int native {
        return crate::app::pantry::qty_of(cx, id);
    }

    // For bindings: the same, followed by key. A binding reading nameOf(7) is
    // worked out again when itemChanged(7) fires, and only then.
    function nameOf(id: int) -> string reads(key id) notify itemChanged native {
        return crate::app::pantry::name_of(cx, id);
    }
    function qtyOf(id: int) -> int reads(key id) notify itemChanged native {
        return crate::app::pantry::qty_of(cx, id);
    }
    // doneOf and exists are the same shape.
}
```

The Rust side changes its own data, then publishes. In `app.rs`, every change
ends in one function, so no change can forget a count:

```rust
// Everything the screens read besides the rows, in one place: called after every
// change, so no function can forget a count.
pub fn publish(cx: &mut Cx) {
    let (count, left) = {
        let rows = rows_of(cx);
        (rows.count(), rows.rows().iter().filter(|g| !g.done).count() as i32)
    };
    Pantry::set_count(cx, count);
    Pantry::set_left(cx, left);
}

pub fn changed(cx: &mut Cx, id: i32) {
    publish(cx);
    Pantry::item_changed(cx, id); // a global signal, raised from Rust
}

pub fn add(cx: &mut Cx, name: &str, qty: i32) -> i32 {
    let id = STATE.with_borrow_mut(|s| {
        s.next_id += 1;
        s.next_id - 1
    });
    let g = Grocery { id, name: name.to_string(), qty, done: false, pending: false };
    rows_of(cx).append(g); // the model announces the insert itself
    changed(cx, id);
    id
}
```

`app.rs` uses the generated `crate::globals` module, which gives Rust `Grocery` and
`Pantry`. `main.rs` starts the pantry before the first frame:

```rust
fn main() -> std::process::ExitCode {
    dil_start(|app| {
        app.with_cx(|cx| crate::app::pantry::start(cx));
        app.run::<main::StateGuide>()
    })
}
```

The screen listens to the announcements once, in the shell (`ui/main.dil`):

```dil fragment
Connections {
    target: Pantry
    function onToast(text) { Toast.show(text) }
}
```

**Why it works.**

- `readonly property` on a global means a `.dil` handler cannot assign it, but Rust
  can (`Pantry::set_count(cx, ..)`). Only one side owns the value. A plain `property`
  (`failSync`) may be written by both.
- A native function **with no `reads(...)` list** may do anything, so rdilc lets only
  handlers call it. That is right for `add`, `toggle` and `save`.
- A native function **with a `reads(...)` list** is `const` and may sit in a binding.
  `reads(key id) notify itemChanged` is the keyed form: a binding that called
  `nameOf(7)` is recomputed when `itemChanged(7)` fires, and not when
  `itemChanged(9)` fires. A hundred bindings on a hundred ids cost a hundred integer
  comparisons a frame, not a hundred re-reads. This is the reference's
  [keyed reactive reads](REFERENCE.md#keyed-reactive-reads).
- A global signal raised between frames (from a network callback, a timer, a posted
  task) is held and delivered as the next frame starts. One raised inside a frame
  runs every listener at once, in the order they connected.

**Variations.**

- **`bind` instead of a published property.** `property int inFlight: 0 bind
  "rdil_net::in_flight()"` polls a Rust expression once per frame drawn. It is fine
  for a value Rust already has and changes on the frame thread. It cannot wake an
  idle app, though: if the value changes while nothing draws, nobody looks. Prefer
  publishing (`set_...`), which asks for a frame.
- **A `native object`** is a Rust object a component owns, made and destroyed with
  it: properties read through its getters, functions called on it, its signals
  handled with `on<Signal>`. An app's profile editor is one
  (`ProfileEditModel`, recipe 11). Use it for state that belongs to one page's
  lifetime, rather than to the app's.
- **"Something happened" vs "something is now true".** A signal is an event: toast
  this, item 7 changed. A property is a state: is importing, can restore. Before
  globals had signals, apps bumped a counter (`toastCount`) and watched it, as
  an app and another app still do. That works, but a signal says what is meant.
- **The preview runs no `main.rs`.** It builds the screens and the app's Rust (the
  `PREVIEW_HARNESS` sources), but not `dil_main`, so anything started there never
  starts. Make the start idempotent and reachable from the screen: the sample's
  `rows()` calls `start()` itself, and `StateGuide`'s `Component.onCompleted` calls
  `Pantry.start()`. An app's `bridge::ensure()` is the same idea. Note also that the
  preview compiles a plain `bind "..."` out (the panel edits that property instead);
  a `model<T>`'s `bind` is kept.
- **Bulk changes.** If Rust changes many things in one go, coalesce the publish: an app's
  bridge posts one `refresh_all()` per frame however many times the engine says
  "changed".

---

## 3. Derived state

**The problem.** "Items left", "can save", "the filtered list", "the label on the
button" are all computed from other values. If you store them, you have to remember
to update them, and one day you forget.

**The rdil solution.** Derive everything that can be derived, with `readonly
property` or a function a binding calls:

```dil fragment
// ui/form_page.dil
readonly property bool   isNew: page.itemId == 0
readonly property bool   unsaved: page.draft != page.original
readonly property string nameError: page.draft.name.trim() == "" ? dTr("A name is needed")
                                  : page.draft.name.length > 40  ? dTr("40 characters at most")
                                                                 : ""
readonly property string qtyError: page.draft.qty < 1 ? dTr("At least one") : ""
readonly property bool   valid: page.nameError == "" && page.qtyError == ""
```

A derived value can be a block, when one expression is not enough
(`ui/twoway_page.dil`):

```dil fragment
readonly property int doneCount: {
    let n = 0
    for c in page.chores {
        if c.done { n += 1 }
    }
    return n
}
```

Or a function, which rdilc follows through every call it makes:

```dil fragment
// ui/lists_page.dil
function shown(g: Grocery) -> bool {
    return page.query == "" || g.name.toLowerCase().includes(page.query.toLowerCase())
}
```

A filtered or sorted *list* is a `SortFilterModel` over the source, not a copied
list:

```dil fragment
SortFilterModel {
    id: shownRows
    model: page.items          // a model<T>, a ListModel, a list property
    filter: shown              // a function of this component, taking a row
    sortBy: "name"
}
```

**Why it works.** rdilc computes, for every property, the set of bindings it
invalidates, transitively. `unsaved` depends on `draft` and `original`, `valid` on
`nameError` and `qtyError`, which depend on `draft`. One keystroke that writes
`draft.name` dirties exactly those, in the right order, in the same frame. A
function's reads count as the binding's reads, so `filter: shown` is filtered again
when `page.query` changes, with no extra wiring.

**Variations and traps.**

- **A struct is one value.** `draft.name` and `draft.qty` are fields of one
  property, so changing either recomputes everything that reads any part of
  `draft`. That is usually what you want for a form. For a big struct read by many
  bindings, split it into properties.
- **Comparing structs.** `draft != original` works: rdilc gives every struct `==`, and
  a struct holding a list compares the lists too. That is how recipe 6's dirty
  check and recipe 11's "nothing changed, no step" work.
- **Do not derive what you cannot recompute.** A value that depends on *when*
  something happened ("the name as it was when the page opened") is state, not
  derived. It is `original` in the form, written once in `routed()`.
- **Local types.** `var total = 0` in a function is an `int`, because its first value
  was. Adding reals to it truncates them, and rdilc warns
  (`cases/warn_int_local.dil`):

  ```
  warning: 'total' is an int, as its first value was, so the real given to it here is cut
  down to a whole number; declare it `let total: real` to keep the fraction, ...
  ```

---

## 4. Lists and models

**The problem.** Lists are where most of an app's state is, and the choice of
container decides what a change costs and what happens to the rows on screen.

**The rdil solution.** There are four kinds. Pick by who owns the rows:

| rows | written as | changed by | a change does | use it for |
| --- | --- | --- | --- | --- |
| a `list<T>` property | `property list<Chore> chores` | rdil handlers (`append`, `insert`, `removeAt`, `xs[i].f = v`, `clear`, or assigning the whole list) | element-wise changes touch exactly that row; assigning the whole list starts the copies again | a page's own small lists: tags, chores, presets |
| a `ListModel` | `ListModel { ListElement {...} }` | its methods: `append`, `insert`, `remove`, `move`, `set`, `setProperty`, `clear` | exactly those rows | ports; literal data |
| a `model<T>` from Rust | `property model<Grocery> items bind "(crate::app::pantry::rows(cx))"` | the Rust that owns it (a row model in the context, `rdil_ui::model::app_model`) | whatever the Rust announces, row by row | the domain's lists |
| a `.req` / `.qry` result | `into model "app::todos()" key "id"` | the generated code | merged by key: rows still there keep their place and delegate | lists from a server or a database |

The pantry's rows are a `model<T>`. The row is a rdil struct (`ui/globals.dil`):

```dil fragment
struct Grocery
{
    id: int
    name: string
    qty: int
    done: bool
    pending: bool      // changed here, not yet confirmed by the "server"
}
```

Rust owns a row model of `Grocery` (`rdil_ui::model::app_model`), which announces its own changes. A change
that touches some fields says which, with the flags rdilc generates:

```rust
pub fn save(cx: &mut Cx, id: i32, name: &str, qty: i32) {
    let i = index_of(cx, id);
    if i < 0 {
        return;
    }
    // Only what reads `name` or `qty` in that row's delegate is recomputed.
    rows_of(cx).edit_row(i, Grocery::F_name | Grocery::F_qty, |g| {
        g.name = name.to_string();
        g.qty = qty;
    });
    changed(cx, id);
}
```

The page binds the model and shows it (`ui/lists_page.dil`). The delegate is a small
component whose `required` properties are filled from the row's fields by name:

```dil fragment
GroceryRow : ItemDelegate {
    id: row
    required property int    itemId
    required property string name
    required property int    qty
    required property bool   done
    required property bool   pending

    callback checkToggled()

    text: "{row.name} x {row.qty}"
    opacity: row.pending ? 0.6 : 1.0

    // The box flips itself when tapped; the binding is the row's, and pushes
    // `done` into the box again every time it changes -- the tap's own change
    // once C++ makes it, and the server's rollback.
    CheckBox {
        anchors.right: parent.right
        anchors.verticalCenter: parent.verticalCenter
        checked: row.done
        onClicked: { row.checkToggled() }
    }
}

ListsPage : Page {
    id: page

    property model<Grocery> items bind "app::pantry::rows()"
    // ...
    ListView {
        // ...
        model: shownRows                    // the SortFilterModel of recipe 3
        delegate: GroceryRow {
            width: ListView.view.width
            itemId: model.id
            name: model.name
            qty: model.qty
            done: model.done
            pending: model.pending
            onClicked: { Nav.detail(model.id) }
            onCheckToggled: { Pantry.toggle(model.id) }
            onPressAndHold: { Pantry.remove(model.id) }
        }
    }
}
```

**Why it works.** A model says *what* changed: rows inserted, removed, moved, or row
*i*'s fields *F*. The view applies that at the start of the next recompute, so a
delegate's handler may even remove its own row. Copies follow their rows: an insert
above a row does not rebuild it, and a change to `qty` recomputes only the bindings
in that one copy that read `qty`. A delegate's own state (a pressed look, an
animation, a half-typed text) stays with its row.

A frame's notices are merged: a hundred appends in one frame are one insert. Only a
burst of more than 4,096 scattered notices in one frame becomes a reset.

**Variations.**

- **Replacing a whole list without losing the rows.** When Rust rebuilds a list from
  scratch (a refresh, a regroup), do not `assign()` it, because that resets every
  copy. Diff it by key, in about 30 lines: walk the new rows, `set` the ones whose key matches
  and whose value changed, `remove` the rows that went, `insert` the new ones. A
  `.req`'s `into model ... key "id"` and a `.qry`'s keyed merge do the same for you.
- **A page's own list.** For a handful of values the page itself owns, a
  `list<T>` property is simpler than any model. `for row[i] in page.chores { ... }`
  and `xs[i].done = true` change one row.
- **Do not read a model through an index you kept.** An index is only valid until
  the next insert or remove. Keep ids (recipe 5).
- **ListModel rows are a struct rdilc makes** from the roles the ListElements and the
  `append` literals write. A role only ever given non-literals needs `rowType:
  MyStruct`.
- **`rdil_ui::model::row_at(rows, i)`** reads a row safely from Rust (a default row when out of
  range).

---

## 5. Master and detail

**The problem.** A list, and a page about one of its rows. The detail must show the
current row even when the list changes under it, and must not fall over when the
row is deleted while the page is up.

**The rdil solution.** Pass the **id**, never the index and never a copy of the row.
The detail page reads the item *by id* through keyed functions, so it is always
current (`ui/detail_page.dil`):

```dil fragment
ItemDetailPage : Page {
    id: page

    property int itemId: 0

    readonly property bool   there: Pantry.exists(page.itemId)
    readonly property string name:  Pantry.nameOf(page.itemId)
    readonly property int    qty:   Pantry.qtyOf(page.itemId)
    readonly property bool   done:  Pantry.doneOf(page.itemId)

    header: PageBar {
        title: page.there ? page.name : dTr("Gone")
        ToolButton {
            text: dTr("Edit")
            enabled: page.there
            onClicked: { Nav.edit(page.itemId) }
        }
    }

    Column {
        anchors.fill: parent
        padding: 16
        spacing: 12

        Label { text: page.there ? "{page.qty} to buy" : dTr("This item was removed.") }
        Label { visible: page.there; text: page.done ? dTr("In the basket") : dTr("Still to get") }
        Row {
            spacing: 8
            visible: page.there
            Button { text: "-"; enabled: page.qty > 1; onClicked: { Pantry.save(page.itemId, page.name, page.qty - 1) } }
            Button { text: "+"; onClicked: { Pantry.save(page.itemId, page.name, page.qty + 1) } }
            Button { text: page.done ? dTr("Not yet") : dTr("Got it"); onClicked: { Pantry.toggle(page.itemId) } }
        }
    }
}
```

The list opens it with a route (`ui/stateguide.nav`):

```nav
route detail(itemId: int)  -> ItemDetailPage
```

```dil fragment
onClicked: { Nav.detail(model.id) }
```

**Why it works.** The route writes `itemId` through the page's setter before the push.
Every binding on the page depends on `Pantry.<fn>(itemId)` *keyed by that id*, so
an edit to this item (from the detail page's own buttons, from the list's check
box, from the form) fires `Pantry.itemChanged(id)` and the page follows. Edits to
other items do not touch it. When the item is removed, `exists(id)` turns false and
the page says so instead of showing stale data.

The list page is **held**: it is written inside the StackView in `main.dil`, so it
lives for the app's life and keeps following the model while the detail page covers
it. The detail page is **created**: written nowhere, made when its route opens it and
destroyed when popped. rdilc prints which, for every route:

```
dilc: route lists -> ListsPage: held by listsPage
dilc: route detail -> ItemDetailPage: created on demand
```

**Variations.**

- **Selection on one screen.** On a tablet the detail sits beside the list. Keep
  `property int selectedId: 0` on the shell and bind the detail pane's `itemId` to
  it, or route into a second stack with the Navigator's `placeOf` (see the reference's
  [Navigation](REFERENCE.md#navigation-routes-and-the-navigator)).
- **A whole record.** A native function returns an int, real, bool, string,
  colour, native type, or a list of the first five. It cannot return a struct. So
  a detail reads its record field by field, as above, or Rust publishes "the open
  item" as global properties when only one is ever open (an app's `ed*`
  properties, filled by `an app(id)`).
- **Highlight the open row in the list.** Bind the delegate's `highlighted:
  model.id == Session.openId`, not `index == ...`.

---

## 6. Forms: validation and dirty tracking

**The problem.** An editor shows a record, lets the user change it, says what is wrong,
enables Save only when there is something valid to save, and asks before throwing
changes away.

**The rdil solution.** Edit a **copy**. Keep what was loaded (`original`) and what is
being edited (`draft`) as two values of one struct, and derive everything else from
them (`ui/form_page.dil`):

```dil fragment
struct Draft
{
    name: string
    qty: int
}

ItemFormPage : Page {
    id: page

    // Given by the route (Nav.edit(id)); 0 is a new item.
    property int itemId: 0

    property Draft original
    property Draft draft

    // ---- derived -----------------------------------------------------------------
    readonly property bool   isNew: page.itemId == 0
    readonly property bool   unsaved: page.draft != page.original
    readonly property string nameError: page.draft.name.trim() == "" ? dTr("A name is needed")
                                      : page.draft.name.length > 40  ? dTr("40 characters at most")
                                                                     : ""
    readonly property string qtyError: page.draft.qty < 1 ? dTr("At least one") : ""
    readonly property bool   valid: page.nameError == "" && page.qtyError == ""
    // Errors show once the field has been touched, not on an empty new form.
    property bool touched: false
```

**Loading** happens in `routed()`, which the Navigator calls every time the route is
served, after it wrote `itemId`:

```dil fragment
    function routed() {
        // The route's parameter, not isNew: on a page the route has just
        // created, routed() runs before the first recompute, so a derived
        // property still holds its default here.
        if page.itemId == 0 {
            page.original = Draft { name: "", qty: 1 }
        } else {
            page.original = Draft { name: Pantry.loadName(page.itemId), qty: Pantry.loadQty(page.itemId) }
        }
        page.draft = page.original
        page.touched = false
        // A field typed into keeps its own text: give it the loaded value.
        nameField.text = page.draft.name
    }
```

**Read the parameters in `routed()`, not what is derived from them.** On a page the
route has just *created*, the Navigator writes the parameters and calls `routed()`
before the page's first recompute, so every derived property still holds its
type's default. The first version of this form tested `page.isNew` there, which
was still `false`, and a new item opened with a quantity of 0. `page.itemId == 0`
reads the parameter itself. On a *held* page, or on any later visit, the derived
values are current.

**Editing** writes the draft from the controls' "the user did this" signals
(`onTextEdited`, `onValueModified`), never from their change signals:

```dil fragment
        TextField {
            id: nameField
            width: page.width - 32
            placeholderText: dTr("Name")
            onTextEdited: {
                page.draft.name = text
                page.touched = true
            }
        }
        Label {
            visible: page.touched && page.nameError != ""
            text: page.nameError
            color: Theme.error
        }

        Row {
            spacing: 12
            SpinBox {
                from: 0
                to: 99
                value: page.draft.qty      // follows a preset pick and a discard
                onValueModified: {
                    page.draft.qty = value
                    page.touched = true
                }
            }
            Button {
                text: dTr("Presets")
                onClicked: { Nav.presets(page.draft.qty) }
            }
        }
```

**Saving** hands the draft back in one call, then makes the page clean, so leaving
does not ask:

```dil fragment
    function save() {
        page.touched = true
        if !page.valid {
            return
        }
        if page.isNew {
            Pantry.add(page.draft.name.trim(), page.draft.qty)
        } else {
            Pantry.save(page.itemId, page.draft.name.trim(), page.draft.qty)
        }
        page.original = page.draft      // not dirty any more: Back leaves at once
        Nav.back()
    }
```

**Leaving** with unsaved changes asks. The Navigator asks the top page's
`onBackPressed` first; `true` keeps the key:

```dil fragment
    onBackPressed: {
        if page.unsaved {
            discard.open()
            return true                 // keep the key: the dialog decides
        }
        return false
    }

    header: ToolBar {
        ToolButton {
            text: dTr("Cancel")
            onClicked: {
                if page.unsaved { discard.open() } else { Nav.back() }
            }
        }
        Label {
            stretch: 1
            text: page.isNew ? dTr("New item") : dTr("Edit item")
            fontSize: Theme.titleFontSize
        }
        ToolButton {
            text: dTr("Save")
            enabled: page.unsaved && page.valid
            onClicked: { page.save() }
        }
    }

    Dialog {
        id: discard
        title: dTr("Discard changes?")
        standardButtons: Dialog.Discard | Dialog.Cancel
        onDiscarded: {
            page.draft = page.original
            Nav.back()
        }
    }
}
```

**Why it works.**

- `unsaved` is a comparison, not a flag. Type a letter and delete it again and the
  form is clean again, which a hand-kept `edited = true` gets wrong.
- The controls **report** edits through the signals that fire only for the user's own
  edits, `onTextEdited` and `onValueModified`. A watcher on `text` (`onTextChanged`)
  would also fire for the program's write in `routed()`, and mark a freshly loaded
  form as touched.
- The SpinBox is **bound** to the draft (`value: page.draft.qty`), and that binding
  survives the SpinBox's own +/- taps. In rdil a binding written where a control is
  used belongs to the page, and pushes the source into the control again **every
  time the source changes**, whatever the control did to its own value meanwhile.
  So a quantity picked on the presets page (recipe 8), or a discard that puts the
  original back, shows in the box. This differs from toolkits where a SpinBox's
  internal `increase()` breaks the binding for good. What the binding does not do
  is undo the control's own change while the source stays put: the round trip
  through `onValueModified` is what keeps the two equal.

  In the preview: + tapped twice (3), then 6 picked on the presets page. The
  binding carried the pick into the box although the box had changed its own value
  in between:

  ![The form after two taps on +, and after picking 6](images/state/form_presets.png)
- The TextField is **told** its value once, in `routed()`. Binding `text:
  page.draft.name` would work as well, by the rule above; telling is what a page
  does when the field should start from a value and then be the user's (an app's
  editor does the same).

**Variations.**

- **The names you cannot use.** `dirty` and `changed` are members every generated
  class already has, so rdilc refuses them as property names:

  ```
  error: 'dirty' cannot be the name of a property: it is a member every generated class
  already has, and the generated C++ would not compile; call it something else
  ```

  A component based on a control also inherits its names: `title` is taken on a
  `Page`, and `toggled` on an `ItemDelegate`. rdilc says which base declared it.
- **Async save.** If saving is a request, add `property bool saving`, disable Save
  while it is true, and call `Nav.back()` from the request's `onFinished`. On
  `onFailed`, stay, and show `message` (recipe 9).
- **Validation from Rust.** A rule Rust owns ("this name is taken") is a keyed read:
  `function nameTaken(name: string) -> bool reads(key name) notify namesChanged
  native { ... }`, and Rust raises `namesChanged(name)` when that name's answer may
  have moved. The form derives `nameError` from it like any other value
  (`cases/ok_keyed_string.dil`).
- **Separate properties** instead of a struct, plus an explicit `edited` flag,
  do the same. Both work. The
  struct form gives you the dirty check for free.

---

## 7. Two-way bindings and their pitfalls

**The problem.** Some values are edited in two places: a TabBar and a SwipeView, a
field and a property, a control inside a component and the screen that holds it.
Writing two watchers that copy each way is tedious and easy to get wrong.

**The rdil solution.** `<=>` links two properties that each hold a value
(`ui/twoway_page.dil`):

```dil
struct Chore
{
    title: string
    done: bool
}

// A component that offers a two-way property of its own: `level` is the
// slider's value under another name. Whoever holds a Volume may link to it.
Volume : Column {
    id: vol
    property real level <=> slider.value     // starts as the slider is: 0.4
    spacing: 4
    Label { text: "Volume {Math.round(vol.level * 100)} %" }
    Slider { id: slider; width: 240; value: 0.4 }
}

TwoWayPage : Page {
    id: page

    property int    tab: 0
    property string heading: "Groceries"
    property real   loudness: 0.4
    property list<Chore> chores: [{ title: "Sweep", done: false }, { title: "Dishes", done: true }]

    // Column { ... }

        // A tab bar and a swipe view on one page number: either moves both.
        TabBar {
            id: tabs
            width: page.width - 32
            currentIndex <=> page.tab
            TabButton { text: dTr("One") }
            TabButton { text: dTr("Two") }
        }
        SwipeView {
            width: page.width - 32
            height: 60
            currentIndex <=> tabs.currentIndex
            Label { text: dTr("Page one") }
            Label { text: dTr("Page two") }
        }
        Button { text: dTr("Go to the other tab"); onClicked: { page.tab = 1 - page.tab } }

        // A field and the property it edits.
        TextField { width: page.width - 32; text <=> page.heading }
        Button { text: dTr("Reset the title"); onClicked: { page.heading = "Groceries" } }

        // A component's own two-way property, linked to the page.
        Volume { level <=> page.loudness }

        // A row of a list: `row.done` is written back as chores[i].done.
        for row[i] in page.chores {
            CheckBox {
                text: row.title
                checked <=> row.done
            }
        }
}
```

**Why it works.** `<=>` is compiled onto what rdil already has. `w <=> o` written on an
element is:

1. the ordinary binding `w: o`, which carries `o`'s changes to `w`;
2. a watch on `w`, which writes `o` when `w` changes where rdilc cannot see it (the
   user typed, swiped, dragged);
3. a rewrite of every handler that assigns `w`: it assigns `o` instead, so the
   binding in (1) is never replaced, and the value comes back to `w` through it.

There is still one value and one owner per frame, and no loop: the watch writes `o`,
`o`'s setter compares and stops when nothing changed.

**Which side starts.** Written on an element, `w <=> o` makes `w` **start as `o` is**:
the TabBar starts on `page.tab`. Written on a declaration, `property real level <=>
slider.value` makes `level` start as the slider is (0.4), taking over the constant
the element gave it.

**Pitfalls.**

- **A ring is an error.** `a <=> b` and `b <=> a` (or a longer ring) has no end to
  start from (`cases/err_link_ring.dil`):

  ```
  error: these properties are linked with <=> in a ring: a <=> b <=> a; one of them has to be the end
  ```

  Chains are fine: `tabs.currentIndex <=> page.tab` and the SwipeView `<=>
  tabs.currentIndex` is a chain of two.
- **A readonly or computed property cannot be the other side**, since it cannot be
  written back (`cases/err_link_readonly.dil`):

  ```
  error: 'b' is computed from other values and cannot be assigned
  ```

  A *plain* derived property (`property int b: a * 2`, not readonly) can be linked,
  and rdilc accepts it (`cases/ok_link_derived_replaces_binding.dil`). By rule 3,
  though, the first time the slider writes it back, `b` stops following `a`. If you
  meant "show `a * 2` and edit `a`", link `a` and convert in the handler instead.
- **A linked row writes back by its index.** `for row in page.chores { CheckBox {
  checked <=> row.done } }` writes back `chores[<this row>].done`; rdilc gives the
  block an index of its own when you don't name one (`for row[i] in ...` works the
  same, and lets you read `i` too). Before 2026-10-19 the short form failed with
  `unknown name 'index'` (`cases/twoway_row_no_index.dil` is now accepted).
- **What cannot be linked:** `x`, `y`, `width` and `height` of a built-in element (the
  layout decides them); the row of a `model<T>` (Rust owns it, so send the change to
  Rust instead, as `onCheckToggled: { Pantry.toggle(model.id) }` does); anything
  that is not a property. `<=>` takes a name, `<id>.<name>` or a row, never an
  expression.
- **Do not link a form's field to its draft** if you need "touched" or "edited by the
  user". A link cannot tell the program's writes from the user's. Use
  `onTextEdited` as recipe 6 does.
- **One link per property.** A second `<=>` on the same property is an error.

---

## 8. Results from a page, and other cross-page state

**The problem.** Pages cannot see each other. The form opens a "pick a quantity" page,
and needs the answer back. The list needs to know an item was saved in the form.

**The rdil solution.** Three tools, one rule each:

1. **What a page shows is its route's parameters.** The route writes them before the
   push. Nothing else is passed in.
2. **What a page answers is a global signal**, emitted before `Nav.back()`. Whoever
   cares listens with `Connections`.
3. **What many pages share is a global**, or Rust behind one (recipes 1 and 2).

The presets page (`ui/presets_page.dil`) is opened with the current quantity and
answers with a signal:

```dil
// ui/globals.dil
global Picks
{
    signal qtyPicked(qty: int)
}
```

```dil fragment
PresetsPage : Page {
    id: page

    property int qty: 1
    readonly property list<int> presets: [1, 2, 6, 12]

    header: PageBar { title: dTr("Pick a quantity") }

    Column {
        anchors.fill: parent
        padding: 16
        spacing: 8
        Label { text: "Now: {page.qty}" }
        for p in page.presets {
            Button {
                text: "{p}"
                highlighted: p == page.qty
                onClicked: {
                    Picks.qtyPicked(p)
                    Nav.back()
                }
            }
        }
    }
}
```

The form listens:

```dil fragment
    Connections {
        target: Picks
        function onQtyPicked(qty) {
            page.draft.qty = qty
            page.touched = true
        }
    }
```

and opens it with `Nav.presets(page.draft.qty)`, from

```nav
route presets(qty: int)    -> PresetsPage
```

**Why it works.** The form is still alive under the presets page (a pushed page does not
destroy what is under it), so its `Connections` hears the signal and writes the
draft. The SpinBox's binding and the derived `unsaved` follow. The presets
page knows nothing about who opened it, so a second caller can use it unchanged.

A route call is checked like any call. `Nav.presets("6")` is an error, since route
arguments are not converted. The created page's `required` properties must all be
route parameters.

**Variations.**

- **A page that must do something every time it is shown** (fetch, scroll to the
  top, reload a form) declares `function routed()`. The Navigator calls it after
  writing the parameters, every time the route is served.
- **Do not bind a routed property where the page is written.** `ItemFormPage {
  itemId: shell.selected }` in the StackView makes the route's write and the
  binding fight. Let the route be the only writer.
- **Kept across a kill.** `Navigator { routes: Nav; stack: stack; persist: true }`
  writes the back stack, route and parameters, and replays it at start. Because a
  page is only its parameters, that is all it takes.
- **A popup route.** `route confirm(itemId: int) -> ConfirmDialog popup` opens a
  Dialog over the top page, and Back closes it. The answer is again a global signal.

---

## 9. Loading states

**The problem.** A request is in flight, failed, came back empty, or came back with
rows. Screens that keep separate `busy`, `error` and `empty` flags end up showing
a spinner over an error.

**The rdil solution.** One enum says what the page is doing. It is **derived** from the
request's polled properties and the model's count, and every part of the screen
reads that one value. The request is declared in a `.req` (`stateguide.req`):

```req
Todos {
    id: todos

    base    "https://jsonplaceholder.typicode.com/"
    url     "todos"
    header  string "Accept": "application/json"
    timeout connect 10000 read 20000

    param get int "userId"

    result json array path "" into model "app::todos()" key "id" {
        type native "app::Todo"
        member int    "id"
        member string "title"
        member bool   "completed"
    }
}
```

The row type is a Rust struct of the app's own (in `app.rs`), so the generated request
code names it as it is. rdil reads the same struct as a `native struct`:

```rust
/// A todo, as stateguide.req maps it (`type native "crate::app::Todo"`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Todo {
    pub id: i32,
    pub title: String,
    pub completed: bool,
}

thread_local! {
    static TODOS: AppModelSlot<Todo> = const { std::cell::Cell::new(None) };
}

/// The model the .req's `into model "crate::app::todos(cx)"` fills.
pub fn todos(cx: &mut Cx) -> AppRows<'_, Todo> {
    app_model(cx, &TODOS)
}

/// What the screen binds: `property model<Todo> todos bind "(crate::app::todo_rows(cx))"`.
pub fn todo_rows(cx: &mut Cx) -> Option<ModelId<Todo>> {
    todos(cx).id()
}
```

```dil fragment
// ui/globals.dil
native struct Todo class "crate::app::Todo" header "src/todo_types.h" {
    id:        int
    title:     string
    completed: bool
}

enum LoadState { Idle, Loading, Ready, Empty, Failed }
```

The page (`ui/loading_page.dil`):

```dil fragment
LoadingPage : Page {
    id: page

    property model<Todo> todos bind "app::todo_rows()"
    property int  userId: 1
    property bool asked: false          // has anything been sent yet?
    property string lastError: ""

    readonly property LoadState state: todosReq.busy           ? LoadState.Loading
                                     : !page.asked             ? LoadState.Idle
                                     : page.lastError != ""    ? LoadState.Failed
                                     : page.todos.count == 0   ? LoadState.Empty
                                                               : LoadState.Ready

    function load(user: int) {
        page.userId = user
        page.asked = true
        page.lastError = ""
        todosReq.send()                 // a second send() supersedes the first
    }

    Request {
        id: todosReq
        request: "todos"
        userId: page.userId             // evaluated again by every send()
        onFailed: { page.lastError = "{failure}: {message}" }
    }

    header: PageBar {
        title: dTr("Loading states")
        ToolButton {
            text: dTr("Cancel")
            visible: todosReq.busy
            onClicked: { todosReq.cancel() }
        }
    }

    Column {
        id: tools
        width: page.width
        padding: 12
        spacing: 8
        Row {
            spacing: 8
            Button { text: dTr("User 1"); onClicked: { page.load(1) } }
            Button { text: dTr("User 2"); onClicked: { page.load(2) } }
            Button { text: dTr("Nobody"); onClicked: { page.load(99) } }
        }
        Label { text: "State: {page.state}" }
        ProgressBar {
            width: page.width - 24
            visible: page.state == LoadState.Loading
            indeterminate: todosReq.progress < 0
            value: todosReq.progress < 0 ? 0 : todosReq.progress
        }
    }

    ListView {
        anchors.top: tools.bottom
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        model: page.todos
        opacity: page.state == LoadState.Loading ? 0.5 : 1.0
        delegate: CheckDelegate {
            width: ListView.view.width
            text: model.title
            checked: model.completed
            enabled: false
        }
    }

    // One place says what an empty screen means.
    Column {
        anchors.centerIn: parent
        spacing: 8
        visible: page.state == LoadState.Idle || page.state == LoadState.Empty || page.state == LoadState.Failed
        Label {
            text: page.state == LoadState.Idle  ? dTr("Pick a user to load their todos")
                : page.state == LoadState.Empty ? dTr("Nothing to do")
                                                : "Could not load: {page.lastError}"
        }
        Button {
            visible: page.state == LoadState.Failed
            text: dTr("Try again")
            onClicked: { page.load(page.userId) }
        }
    }
}
```

In the preview: before anything is sent, after "User 1", and after "Nobody" (whose
answer is `[]`):

![Loading states: idle, ready, empty](images/state/loading_states.png)

The `.req` goes in the build with one line, beside the routes:

```rust
// build.rs
rdilc::build::app(&[/* the .dil files */], &rdilc::build::Options {
    routes: vec!["ui/stateguide.nav".to_string()],
    requests: vec!["stateguide.req".to_string()],
    ..Default::default()
});
```

**Why it works.**

- `busy`, `progress`, `success`, `failure` and `message` on a `Request` are polled
  once a frame, so a binding follows the request with no handler at all. The only
  handler, `onFailed`, keeps the message, because a later success should clear it
  and a binding cannot say "the last failure".
- A second `send()` **supersedes** the first, and a superseded or cancelled request
  runs neither `onFinished` nor `onFailed`. Tapping "User 1" then "User 2" quickly
  cannot show user 1's todos under user 2's name.
- `into model ... key "id"` merges the answer into the model on the frame thread.
  Rows that are still there keep their delegates, and rows that left are removed.
  "Nobody" answers `[]`, the model empties, and `Empty` follows.
- **Stale while revalidating.** The rows from the last answer stay on screen, dimmed,
  while the next request is in flight. That is less jarring than blanking the list.
  Clear the model first if old rows would mislead.
- `"State: {page.state}"` prints the enum's name (`Loading`), which is handy while
  developing.

**Variations.**

- **From Rust, without a Request element.** `rdil_net::get(cx, url, move |cx, r| { ... })`
  or a generated `crate::req::Todos::new().set_user_id(n).send(cx, |cx, r| { ... }, None)`. The
  callback runs on the frame thread, so it may set the page's properties directly.
  See the reference's [Reaching it from a .dil](REFERENCE.md#reaching-it-from-a-dil).
- **Retry and offline.** `failure == ReqFailure.Offline` is checked at compile time.
  Show "no network" for it and the message for the rest. `retry 2` in the `.req`
  retries before failing at all.
- **A load per page visit.** Call `page.load(...)` from `routed()` for a created page.
- **SQL.** A `.qry` query's `Query` element follows the same shape (`busy`, results
  into a model); see [`docs/qry`](qry/README.md).

---

## 10. Optimistic updates

**The problem.** Ticking an item off should feel instant. Waiting 300 ms for the server
before the check box moves feels broken. But the server may say no.

**The rdil solution.** Change the row **now**, mark it `pending`, send the change, and
when the answer comes: clear `pending`, or put the old value back and say so. This
is Rust's job, because Rust owns the row. `app.rs` fakes the server with a
600 ms timer, and a switch on the lists page makes it fail:

```rust
// The optimistic update: the row flips now and says it is pending; a fake server
// answers 600 ms later. A failure (Pantry.failSync, a switch on the lists page) puts
// the old value back and says so.
pub fn toggle(cx: &mut Cx, id: i32) {
    let i = index_of(cx, id);
    if i < 0 {
        return;
    }
    let was = rows_of(cx)
        .edit_row(i, Grocery::F_done | Grocery::F_pending, |g| {
            let was = g.done;
            g.done = !was;
            g.pending = true;
            was
        })
        .unwrap_or(false);
    changed(cx, id);

    let fail = Pantry::fail_sync(cx);
    rdil_core::timer::after(cx, 600.0, move |cx: &mut Cx| {
        let j = index_of(cx, id); // the row may have moved, or gone
        if j < 0 {
            return;
        }
        let name = rows_of(cx).edit_row(j, Grocery::F_done | Grocery::F_pending, |h| {
            if fail {
                h.done = was; // roll back
            }
            h.pending = false;
            h.name.clone()
        });
        changed(cx, id);
        if fail {
            Pantry::toast(cx, format!("Could not save \"{}\": put back", name.unwrap_or_default()));
        }
    });
}
```

The delegate shows the pending state with nothing but bindings (recipe 4's
`GroceryRow`):

```dil fragment
GroceryRow : ItemDelegate {
    // ...
    opacity: row.pending ? 0.6 : 1.0
    CheckBox {
        checked: row.done
        onClicked: { row.checkToggled() }
    }
}
```

In the preview, driven with `--tap`: a tick confirmed with "Server fails" off; then,
with it on, a tick pending (dimmed) and the same tick rolled back 600 ms later:

![Optimistic toggle: confirmed, pending, rolled back](images/state/optimistic.png)

**Why it works.**

- The answer finds its row **by id**, not by the index it had when the request left.
  Rows may have been inserted, sorted or removed in the meantime. A row that is
  gone is simply not rolled back.
- The CheckBox flips itself on the tap, so the user sees the click at once, and the
  model's change (`done` flipped) agrees with it. When a rollback flips `done` back,
  the row's `checked: row.done` binding pushes it into the box again. In rdil a
  binding written where a control is used outlives the control's own changes (recipe
  6); there the box's internal toggle would have broken it, and the rollback would
  not show.
- The one case this does not cover: Rust refusing a tap **without changing the row**
  (an item that is locked, say). The source never moves, so nothing pushes, and the
  box keeps showing a tick the model does not have. Have Rust flip and revert, as the
  optimistic path does anyway, or disable the box (`enabled: !row.locked`) so the tap
  never happens.
- `rdil_core::timer::after` runs its callback on the frame thread, like a `rdil_net` completion,
  so it may touch the model and the global. In a real app the timer is the
  request's handler.

**Variations.**

- **Offline first.** An app keeps a `dirty` flag per note in its local SQLite store.
  An edit is saved locally at once, the note is marked dirty, and the sync clears
  the flag when the server has the new version.
  The screen shows `Notes.unsynced`, a count Rust publishes. That is the same
  pattern stretched over minutes instead of milliseconds.
- **Remove with undo** is the optimistic delete. Remove now, offer "Undo" for a few
  seconds, and only then make it final. `Pantry.remove(id)` keeps the removed row
  and its index, and `Pantry.restore()` puts it back:

  ```rust
  pub fn remove(cx: &mut Cx, id: i32) {
      let i = index_of(cx, id);
      if i < 0 {
          return;
      }
      let row = rows_of(cx).rows()[i as usize].clone();
      STATE.with_borrow_mut(|s| {
          s.removed = row;
          s.removed_at = i;
      });
      rows_of(cx).remove(i, 1);
      changed(cx, id);
      Pantry::set_can_restore(cx, true);
  }
  ```

  ```dil fragment
  Row {
      spacing: 12
      visible: Pantry.canRestore
      Label { text: dTr("Item removed"); anchors.verticalCenter: parent.verticalCenter }
      Button { text: dTr("Undo"); onClicked: { Pantry.restore() } }
  }
  ```

  A polished version:
  the engine decides how long the window is, and the bar is shown while `shown` is
  true.
- **Several in flight for one row.** Keep a per-row revision number, and apply an
  answer only if it is for the latest revision. Otherwise a slow first answer can
  roll back a newer change.

---

## 11. Undo and redo

**The problem.** The user wants to take back the last few edits, and redo them.

**The rdil solution.** **Snapshots.** Everything the page edits is one struct value. A
step is the value *before* it, pushed on a list. Undo swaps the present for the
newest past, and redo does the reverse. Typing is one step however many keys it
takes: the first key opens a step, and the step closes when the typing pauses
(`ui/undo_page.dil`):

```dil fragment
struct Board
{
    title: string
    tags: list<string>
}

UndoPage : Page {
    id: page

    property Board       board: Board { title: "Shopping", tags: ["fruit", "bread"] }
    property list<Board> past
    property list<Board> future
    readonly property int maxSteps: 50

    // An open step: typing in the title.
    property bool  typing: false
    property Board beforeTyping

    readonly property bool canUndo: page.past.length > 0 || page.typing
    readonly property bool canRedo: page.future.length > 0 && !page.typing

    // ---- the history ------------------------------------------------------------
    function record(before: Board) {
        if before == page.board {
            return                       // nothing changed: no step
        }
        page.past.append(before)
        if page.past.length > page.maxSteps {
            page.past.removeAt(0)
        }
        page.future.clear()
    }

    // Every edit but typing: make the new value, then record the old one.
    function apply(next: Board) {
        page.closeTyping()
        let before = page.board
        page.board = next
        page.record(before)
    }

    function closeTyping() {
        if !page.typing {
            return
        }
        page.typing = false
        typingDone.stop()
        page.record(page.beforeTyping)
    }

    function undo() {
        page.closeTyping()
        if page.past.length == 0 {
            return
        }
        page.future.append(page.board)
        page.board = page.past[page.past.length - 1]
        page.past.removeAt(page.past.length - 1)
        titleField.text = page.board.title
    }

    function redo() {
        if page.future.length == 0 {
            return
        }
        page.past.append(page.board)
        page.board = page.future[page.future.length - 1]
        page.future.removeAt(page.future.length - 1)
        titleField.text = page.board.title
    }

    // ---- the edits ------------------------------------------------------------------
    function addTag(tag: string) {
        if tag == "" || page.board.tags.includes(tag) {
            return
        }
        var next: Board = page.board
        next.tags.append(tag)
        page.apply(next)
    }

    function removeTag(at: int) {
        var next: Board = page.board
        next.tags.removeAt(at)
        page.apply(next)
    }

    Component.onCompleted: { titleField.text = page.board.title }

    Timer {
        id: typingDone
        interval: 800
        onTriggered: { page.closeTyping() }
    }

    Shortcut { sequence: "Ctrl+Z"; onActivated: { page.undo() } }
    Shortcut { sequences: ["Ctrl+Shift+Z", "Ctrl+Y"]; onActivated: { page.redo() } }

    header: PageBar {
        title: dTr("Undo and redo")
        ToolButton { text: dTr("Undo"); enabled: page.canUndo; onClicked: { page.undo() } }
        ToolButton { text: dTr("Redo"); enabled: page.canRedo; onClicked: { page.redo() } }
    }

    Column {
        // ...
        TextField {
            id: titleField
            width: page.width - 32
            placeholderText: dTr("Title")
            onTextEdited: {
                if !page.typing {
                    page.beforeTyping = page.board
                    page.typing = true
                }
                page.board.title = text
                typingDone.restart()
            }
        }
        // ... the tag field, and the tags as buttons that remove themselves:
        Flow {
            width: page.width - 32
            spacing: 8
            for tag[i] in page.board.tags {
                Button {
                    text: tag
                    onClicked: { page.removeTag(i) }
                }
            }
        }
    }
}
```

In the preview: the page as it opens, after tapping "fruit" (one step back), and after
Undo (one step forward):

![Undo: start, a tag removed, undone](images/state/undo.png)

**Why it works.**

- A struct (lists inside it included) is a **value**. `var next: Board = page.board`
  is a copy, and `past.append(before)` stores a copy. Nothing in the history can be
  changed by a later edit. Comparing two snapshots with `==` compares everything,
  which is how a step that changed nothing is dropped.
- Every edit goes through `apply()`, so there is one place that records. The typing
  path records in `closeTyping()`, which every other entry point calls first, so a
  half-open step is never lost or doubled.
- The title field is told the restored value (`titleField.text = ...`), as a form is
  told its loaded value (recipe 6). The Flow of tags is a repeated block over
  `page.board.tags`, so assigning a whole new board rebuilds it.

**Variations.**

- **Undo in Rust.** When the edited data is Rust's, so is the history. An editor keeps
  a list of steps, each step being the editable state before and after plus the
  selection at both ends. `beginStep()` and `endStep()` bracket a user action (a
  drag from press to release is one step). Nested steps fold into the outermost,
  and a step that changed nothing is dropped. The history is capped at 200. The
  screen reads `canUndo` and `canRedo` as native-object properties, polled:

  ```dil fragment
  // ui/graphs.dil
  native object ProfileEditor : ProfileEditModel class "ProfileEditor" header "model/profile/profileeditor.h"
  {
      readonly property bool canUndo read canUndo
      readonly property bool canRedo read canRedo
      // ...
  }
  ```

  ```dil fragment
  // ui/profileeditor.dil
  function undoEdit() {
      if (profileEditorModel.undo())
          profileCommentsLabel.text = profileEditorModel.getComments()
  }
  Shortcut {
      sequence: "Ctrl+Z"
      enabled: profileVisualEditScreenBody.visible && !profileVisualEditorCommentsInputDialog.visible
      onActivated: { undoEdit() }
  }
  ```

  The `enabled` condition gives Ctrl+Z to the comments dialog's own TextArea while
  that dialog is open. A text editor has its own undo.
- **Commands instead of snapshots.** For a big document, store what each step did
  (inserted at 3, removed "x") instead of the whole state. It is more code, and only
  worth it when snapshots get big. A list of 50 small structs is nothing.
- **Clear the history when the subject changes.** An app calls `clearHistory()`
  in `routed()` when another profile is loaded. Undoing into a different profile's
  edits would be nonsense.

---

## 12. What survives a restart

**The problem.** The user expects the app to reopen as they left it: the tab, the sort
order, the name they typed, which sections were open.

**The rdil solution.** `persist property` keeps a value the component owns, under
`"<Component>.<property>"` (`ui/settings_page.dil`):

```dil fragment
SettingsPage : Page {
    id: page

    persist property bool         compact: false
    persist property int          sortOrder: 0
    persist property string       nickname: ""
    persist property list<string> recent: []

    // Remember the last five things typed, newest first.
    function remember(s: string) {
        if s == "" {
            return
        }
        var r: list<string> = [s]
        for old in page.recent {
            if old != s && r.length < 5 {
                r.append(old)
            }
        }
        page.recent = r                 // assigned whole: one write, one save
    }
```

Bool, int, real, string and colour are stored as they are. A list, a struct or an
enum is stored as JSON text (an enum by its value's name, so reordering the enum
keeps what was saved). The value is read back when the component is built, so the
initialiser is only what a first run gets. It is written whenever it changes, by
whoever changed it.

**Per row.** A persisted property of an element in a repeated block is kept for each
copy, under a key you choose:

```dil fragment
struct Section
{
    key: string
    title: string
}

    readonly property list<Section> sections: [
        { key: "general", title: "General" },
        { key: "sync",    title: "Sync" }
    ]

            for s in page.sections {
                Rectangle {
                    persist(key: s.key) property bool expanded: false
                    width: page.width - 32
                    height: expanded ? 80 : 40
                    radius: 6
                    color: Theme.buttonColor
                    Label {
                        x: 12
                        y: 10
                        text: "{s.title} {expanded ? \"(open)\" : \"\"}"
                    }
                    TapHandler { onTapped: { expanded = !expanded } }
                }
            }
```

Without `persist(key: ...)`, a row with a `key` or `id` field is keyed by it, and
otherwise by its index (which changes when rows move, so give a key).

**A group under its own name.** The `Settings` element keeps its properties under
its `category`:

```dil fragment
    Settings {
        id: look
        category: "look"
        property real  fontScale: 1.0
        property color accent: "#7a5af0"
    }

            Slider {
                width: page.width - 32
                from: 0.8
                to: 1.4
                value: look.fontScale
                onMoved: { look.fontScale = value }
            }
```

**From Rust**, the same store is `rdil_ui::settings`:
`get_int(cx, "App.tab", 0)`, `set_string(cx, ..)`, and
`set_autoflush(cx, false)` to hold a burst of writes.

**Why it works, and the rules.**

- Only a property the component **owns** can persist. A derived one would be
  recomputed over the restored value on the first frame, so rdilc refuses it
  (`cases/err_persist_derived.dil`):

  ```
  error: 'total' is computed from other values, so a saved one would be overwritten on the
  first frame; persist a property the screen itself writes
  ```

  An alias, a `bind` or a property a state changes has no value of its own either.
- The store is one `key=value` text file in the app's internal storage (not
  SharedPreferences). A write goes through a temporary file renamed into place,
  because losing a value to a kill is worse than the write.
- **A persisted value that moves every frame writes the file every frame.** Never
  persist a property an animation drives. A slider written from `onMoved` writes once
  per move of the drag, which is tolerable for a short drag; for anything busier,
  keep the live value in a plain property and copy it to the persisted one when the
  gesture ends, or hold writes with `rdil_ui::settings::set_autoflush(cx, false)`.
- **Persist the input, not the output.** Persist `sortOrder`, not the sorted list.
- **Load the field from it once.** A TextField's text is its own, so
  `Component.onCompleted: { nickField.text = page.nickname }` shows the saved value,
  and `onEditingFinished` writes it back.
- **The preview** starts from the defaults every run unless given
  `--settings <file>`, so a screenshot is always reproducible.
- **Lists of records** belong in a database (`.qry`), not in a persisted JSON list,
  once they grow past a few dozen entries, or once anything else needs to query
  them.

> **Note.** `samples/notes` still says "`persist` keeps a component's own values,
> not a list" and flattens its notes into one string. That was true before lists
> and structs could persist as JSON; today `persist property list<Note> notes`
> would do.

**Variations.** The navigation stack persists too: `Navigator { ...; persist: true }`
(recipe 8). A phone app is killed, not quit: anything else that must be saved, save
in `onSuspended`, not in `Component.onDestruction`.

---

## 13. Watching and reacting

**The problem.** Some changes need an *action*, not a value: log it, start a timer,
clamp it, tell Rust. A binding cannot do any of that, because it must not write.

**The rdil solution.** Three tools (`ui/watch_page.dil`):

**`on<Property>Changed`** runs when a property really changed, in the frame it
changed. On the component's root it watches the component's own properties, and on
an instance, that component's:

```dil
// A component that announces: its own property, watched by whoever holds it.
Stepper : Row {
    id: st
    property int value: 0
    signal limitReached(which: int)
    spacing: 8
    Button { text: "-"; onClicked: { st.value -= 1 } }
    Label { text: "{st.value}"; anchors.verticalCenter: parent.verticalCenter }
    Button { text: "+"; onClicked: { st.value += 1 } }
    onValueChanged: {
        if st.value == 10 || st.value == -10 {
            st.limitReached(st.value)
        }
    }
}
```

On a built-in element it watches anything, including the geometry the layout
decides:

```dil fragment
        Rectangle {
            id: band
            width: page.width / 2 + stepper.value * 8
            height: 24
            radius: 4
            color: Theme.accent
            onWidthChanged: { page.log = "band {Math.round(band.width)} dp wide" }
        }
```

A watcher may write, and what it writes is recomputed in the same frame. Clamping
is the classic case:

```dil fragment
    property int level: 0
    onLevelChanged: {
        if page.level > 5 {
            page.level = 5
        }
        page.changes += 1
    }
```

**`Connections`** gathers handlers for something held elsewhere: a global, an
instance, a native object:

```dil fragment
    Connections {
        target: Pantry
        function onItemChanged(id) { page.log = "item {id} changed" }
    }
```

**`Binding`** overrides a property while a condition holds, and puts back exactly what
the element says for itself when it stops:

```dil fragment
        Binding { on: band.color; value: "#d03030"; when: page.alarm }
        Switch { text: dTr("Alarm"); checked: page.alarm; onToggled: { page.alarm = checked } }
```

**A Timer debounces**: every key restarts it, and only a pause acts:

```dil fragment
    Timer {
        id: debounce
        interval: 400
        onTriggered: {
            page.searched = page.query
            page.searches += 1
        }
    }

        TextField {
            width: page.width - 32
            placeholderText: dTr("Search (debounced)")
            onTextEdited: {
                page.query = text
                debounce.restart()
            }
        }
```

**Why it works.**

- "Really changed" is exact. A setter compares before it dirties, so writing the same
  value is no change and runs no watcher. That is what makes the clamp settle: `6`
  becomes `5`, the watcher runs again, sees `5`, and writes nothing.
- A watcher runs **once a frame** with the value the frame ended on, however many
  times it moved in between. A value that moves and comes back within one frame is
  no change.
- The first value a watched element property settles on is where the watch starts,
  not a change. `onWidthChanged` does not fire for the first layout.
- `Connections` connects when its component is made and disconnects when it goes, so
  a created page that listens to a global stops listening when it is popped. Nothing
  dangles.
- `Binding` has no runtime object. rdilc compiles the override and the restore into
  the property's binding.

**When to use which.**

| you want | use |
| --- | --- |
| a value that follows others | a binding (a `readonly property`) |
| to do something when a value changes | `on<Property>Changed` |
| to hear a component, a global or a native object you did not write the handler on | `Connections` |
| a temporary override that undoes itself | `Binding { when: }` or `states` |
| to act once things are quiet | a `Timer` restarted on each change |

**Variations and limits.**

- **Inside a repeated block or a delegate**, `on<Property>Changed` on a built-in
  element is refused, unless the runtime reports that property by itself (a
  Flickable's `contentY`, a TextInput's `text`). Bind a property of the block's own
  element to it and watch that.
- **Watch the event, not the state, when you can.** `onTextEdited` (the user typed) is
  more precise than `onTextChanged` (anyone changed it), and `onMoved` more precise
  than `onValueChanged`.

---

## 14. Loops, fights and other feedback

**The problem.** Reactivity with writes in it can feed back on itself. rdil catches the
static cases at compile time. The dynamic ones are yours.

**Caught by rdilc:**

| mistake | what rdilc says |
| --- | --- |
| two bindings that read each other (`a: b + 1`, `b: a + 1`) | `error: binding cycle: a -> b -> a` |
| a binding that reads the property it gives (`property int total: total + n`, `opacity: opacity * 0.5`; in an instance, `Part { u: u + 1 }` -- a bare name there is the instance's own `u`, write `root.u` for the outer one) | `error: binding cycle: total -> total` |
| a binding calling a function that writes | `error: 'bump' assigns 'taps', so a binding cannot call it; call it from a handler` |
| a `<=>` ring | `error: these properties are linked with <=> in a ring: a <=> b <=> a; one of them has to be the end` |
| linking a readonly or computed property | `error: 'b' is computed from other values and cannot be assigned` |
| persisting a derived property | `error: 'total' is computed from other values, so a saved one would be overwritten on the first frame; ...` |
| an anchor or layout cycle | `error: layout cycle: a.width -> (layout) -> b.width -> (layout) -> a.width` |

Each is a case in DIL's `tools/docs-guides/state/cases/`.

**Not caught, and what to do:**

- **Watcher ping-pong.** Two watchers that each write the other's property with a
  *different* value never settle (`cases/ok_watch_pingpong.dil` compiles):

  ```dil
  Ping : Item {
      property int a: 0
      property int b: 0
      onAChanged: { b = a + 1 }
      onBChanged: { a = b + 1 }
  }
  ```

  At run time watchers that set each other off go round up to eight times in a
  frame. Whatever is left waits for the next frame, so this one keeps the app
  drawing forever, a frame at a time. Make one side derived (`readonly property int
  b: a + 1`) or make the writes converge, as the clamp in recipe 13 does.
- **A route and a binding writing the same property.** `ItemFormPage { itemId:
  shell.selected }` held in a stack, plus `Nav.edit(7)`: the route writes 7 and the
  binding writes `selected` back. Let the route be the only writer (recipe 8).
- **A handler that quietly ends a binding.** By rule 3, `shown = 3` in a handler
  replaces `shown: total`'s binding for good. If that was not meant, make `shown`
  readonly (the assignment becomes an error) or write the input (`total`) instead.
- **A control that changes itself is out of step until the source moves.** A
  CheckBox, Switch or checkable Button flips its own `checked` when tapped, a SpinBox
  and a Slider set their own `value`. The `checked: page.flag` your screen wrote is
  still there, and pushes `flag` in again the next time `flag` changes (unlike some toolkits,
  where the control's own write ends the binding). Until then, the control shows the
  tap and `flag` does not. Close the loop: write the source from the user's signal
  (`onToggled: { page.flag = checked }`, `onValueModified`), or link the two
  (`checked <=> page.flag`, recipe 7). `ui/watch_page.dil` has the three side by
  side:

  ![A bound box after its own tap, then after the flag flips](images/state/control_binding.png)

  On the left, "Bound" was tapped: it shows a tick while the flag is still false.
  On the right, "Flip from outside" set the flag to true, and all three agree.
- **Setting a control's value from its own change watcher.** `Slider { value:
  page.volume; onValueChanged: page.volume = value }` is a loop through the binding,
  and it also fires for the program's writes. Use `onMoved` (the user's change) or
  `value <=> page.volume`.
- **A `bind` that never updates.** `bind "expr"` is read once per frame *drawn*. A Rust
  value changed from another thread, or while the app is idle, is not seen until
  something else draws a frame. Publish with a setter from the frame thread
  instead, or call `cx.tree.want_next_frame()` / `app.request_frame()` (recipe 15).
- **Derived values read too early.** `routed()` on a freshly created page, and Rust
  that sets a property and reads a derived one back before the next frame, see the
  derived value as it was, because the recompute has not run yet. Read the inputs,
  or act in a watcher on the derived value (recipe 6).
- **`console.log` in a function.** A function may log, as it may assign: it is
  then a function with an effect, which handlers may call and bindings may not
  ("'shout' writes to the log ('console.log'), so a binding cannot call it").
  Before 2026-10-19 rdilc refused `console.log` in any function body
  (`cases/err_log_in_called_function.dil`, `cases/err_log_in_function.dil` now
  compile). A `native` function that calls `rdil_core::log::info("app", &s)` still
  works too (`cases/ok_native_trace.dil`).
- **A name the generated class already has.** `dirty`, `changed`, `root`, `build`,
  `create`, `destroy`, `completed`, and anything ending in `_` or starting with
  `dil_`. rdilc refuses them with the reason. Pick another name.

---

## 15. Threads

**The problem.** Slow work (hashing, parsing, a blocking device read, a big import)
must not freeze the screen. But the screen's state may only be touched from one
thread.

**The rdil solution.** Do the work on a thread of your own, and touch nothing shared
from it. When the work is done, hand plain values back with a poster (`rdil_core::PostHost::posted(cx).poster()`), the one
rdil call any thread may make (`app.rs`):

```rust
// A thread of the app's own. It builds plain values and touches nothing shared; the
// poster carries them to the frame thread, where the model and the global may be
// written.
pub fn import_slowly(cx: &mut Cx, n: i32) {
    if Pantry::importing(cx) {
        return;
    }
    Pantry::set_importing(cx, true);
    let poster = rdil_core::PostHost::posted(cx).poster();
    std::thread::spawn(move || {
        let mut names: Vec<String> = Vec::new();
        for k in 0..n {
            std::thread::sleep(std::time::Duration::from_millis(150)); // "slow work"
            names.push(format!("Imported {}", k + 1));
        }
        poster.post(move |cx: &mut Cx| {
            for s in &names {
                add(cx, s, 1);
            }
            Pantry::set_importing(cx, false);
            Pantry::toast(cx, format!("{} items imported", names.len()));
        });
    });
}
```

```dil fragment
Button {
    text: Pantry.importing ? dTr("Importing...") : dTr("Import 5")
    enabled: !Pantry.importing
    onClicked: { Pantry.importSlowly(5) }
}
```

**Why it works.** a poster (`rdil_core::PostHost::posted(cx).poster()`) queues the task and wakes the host. The task runs at the
top of the next frame, before timers and every other frame task, in the order
posted. There it is ordinary frame-thread code: it may append to the model, set the
global, and raise a signal. The `importing` flag is set and cleared on the frame
thread only, so it needs no lock.

**The rules.**

| runs on the frame thread | so it may touch screens, globals and models |
| --- | --- |
| bindings, handlers, `routed()`, watchers | yes |
| `rdil_net` and `.req` callbacks, `Request` handlers | yes |
| `rdil_core::timer::after` / `every` callbacks | yes |
| a posted task | yes |
| a native object's signals | yes (raised at once inside a frame, else at the next frame's start) |
| a global signal raised from Rust between frames | delivered at the next frame's start |
| **your own `std::thread`** | **no**: the compiler refuses; build values, then post them |
| **a `SerialWorker`'s tasks and ticks** | **no**: the same |
| **a background-work task (`rdil_work::register_task`)** | **no screen at all**: it may run with the app closed; files, net, SQL, notify only |

**Tools for Rust that owns a thread.**

- `rdil_core::worker::SerialWorker`: one thread, a queue, an optional
  recurring tick. Use it for a device link or an embedded engine; an app's synth
  runs on one.
- `rdil_core::worker::Coalescer<K, V>`: last value per key on a
  window, with an immediate lane. A knob dragged at display rate sends only the
  value still pending when the window flushes (an app flushes about 20 times a
  second), and a press/release pair sent with `put_now()` is never dropped.
- `rdil_core::timer::after(cx, ms, f)` and `every(cx, ms, f)`: timers for
  Rust, on the frame thread. An idle app sleeps until the next one is due.
- A `.qry` database with `connection: per_thread` gives each thread its own
  connection; see [docs/qry, chapter 9](qry/09-threads-and-models.md).

**Waking the screen.** An idle rdil app draws no frames. Anything that changes the
screen by itself must say so, or nothing looks until the next touch:

- from a frame task (a posted task, a `rdil_core::timer::after` timer, a network callback): a
  setter is enough, because the task runs at the top of a frame that is being drawn;
- from frame-thread code of your own that runs outside a frame: `cx.tree.want_next_frame()`
  or `cx.tree.want_frame_at(t)`;
- from another thread: post (it wakes the host), or
  `rdil::host::request_frame_from_anywhere()`.

"My screen only updates when I touch it" is almost always a write from the wrong
thread, or a `bind` on a value that changed while nothing was drawing.

---

## Cheat sheet

| I want to... | recipe | in one line |
| --- | --- | --- |
| keep a value for one row | 1 | `property bool open` on the delegate |
| keep a value for one page | 1 | a property on the page's root |
| share a value across pages | 1 | a `global` |
| keep domain data and rules | 2 | Rust behind a global: readonly properties, native functions, signals |
| let a binding read Rust | 2 | `function f(id) -> T reads(key id) notify changed native { ... }` |
| tell the screen something happened | 2 | a global signal, `crate::<file>::G::sig(cx, ..)` from Rust, `Connections` to hear it |
| compute a value from others | 3 | `readonly property` |
| filter or sort a list | 3 | `SortFilterModel { model; filter; sortBy }` |
| show Rust's list | 4 | `property model<T> rows bind "..."` over a row model (`app_model`) |
| replace a list without losing rows | 4 | diff by key (`sync_rows`), or `into model ... key "id"` |
| open the detail of a row | 5 | `Nav.detail(model.id)`: an id, never an index |
| know whether a form is dirty | 6 | `readonly property bool unsaved: draft != original` |
| ask before leaving | 6 | `onBackPressed: { if unsaved { dialog.open(); return true } return false }` |
| keep two values the same | 7 | `a <=> b` |
| get an answer from a page | 8 | the page emits a global signal, then `Nav.back()` |
| do something every time a page opens | 8 | `function routed()` |
| show loading / empty / failed | 9 | one derived `LoadState` |
| make a change feel instant | 10 | change now, mark pending, roll back on failure, find the row by id |
| undo | 11 | snapshot struct values on a `list<T>`; one place that records |
| keep a value across restarts | 12 | `persist property` (lists and structs as JSON), `persist(key: ...)` per row |
| act when a value changes | 13 | `on<Property>Changed` |
| wait for typing to stop | 13 | a Timer, restarted on each edit |
| do slow work | 15 | your own thread, then post the result |

## Where to look next

- [Creating an app](CREATING_AN_APP.md): the step-by-step tutorial this guide assumes.
- [rdil controls](controls/README.md): every control's properties and signals
  (`onTextEdited`, `onValueModified`, `onMoved`, `onToggled`, ...).
- [`.qry`](qry/README.md): SQL whose results land in models, keyed.
- The reference, [`REFERENCE.md`](REFERENCE.md): [How reactivity works](REFERENCE.md#how-reactivity-works),
  [Properties](REFERENCE.md#properties),
  [Aliases, default children, Connections, Binding and Timer](REFERENCE.md#aliases-default-children-connections-binding-and-timer),
  [Models](REFERENCE.md#models), [Globals](REFERENCE.md#globals),
  [Navigation](REFERENCE.md#navigation-routes-and-the-navigator),
  [The `Request` element](REFERENCE.md#the-request-element),
  [Timers for Rust](REFERENCE.md#timers-for-rust),
  [A background thread](REFERENCE.md#a-background-thread-serialworker-and-coalescer).
