# 8. Rust back ends

This is the chapter where Qt and rdil differ most. In Qt you write `QObject`
subclasses and *register* them with QML. In rdil your back end is plain Rust, and the
`.dil` *declares* the shape of what it uses; `rdilc` generates the glue.

(The file name keeps DIL's: in DIL, this chapter is about C++.)

## The map

| In Qt | In rdil |
| --- | --- |
| singleton `QObject` (`qmlRegisterSingletonInstance`, context property) | a `global` (state rdil owns) **or** a `native type`/`native object` + `bind` (state you own) |
| `Q_PROPERTY(T x READ x WRITE setX NOTIFY xChanged)` | `native object` property `read getX write setX`; or a plain property with `bind "expr"` |
| `Q_INVOKABLE` method | `function name(...)` in a `native object`; `reads()` if it may be used in a binding |
| `signals:` on a QObject | `signal` in a `native object`: the type takes a closure per signal (`on_<name>`) |
| `connect(sender, &S::sig, receiver, &R::slot)` | `sender.sig.connect_to(handle, ..)` on an `rdil_core::signal::Signal`; a `.dil` signal: a handler, or the holder's `on<Name>` |
| `qmlRegisterType<T>("Ns", 1, 0, "T")` (a visual item) | `native element T : PaintedItem` |
| `qmlRegisterType<T>` (a non-visual object) | `native object T` (owned by the component that writes it) |
| a pointer to your object handed in from C++ | `native type` (an `Rc` to it, compared by identity) |
| `Q_GADGET` value type | `struct` / `native struct` |
| `Q_ENUM` | `enum` in `.dil`, or in a native declaration |
| `QAbstractListModel` | a row model in the context (chapter 6) |
| `QQuickPaintedItem` | `native element : PaintedItem`, implement `paint(&mut Painter)` |
| `QTimer` | `rdil_core::timer::every` / `after` |
| `QThread`, `QtConcurrent` | `std::thread` + a poster, or `rdil_core::worker::SerialWorker` |
| `QSettings` | `persist property`, `Settings {}`, or `rdil_ui::settings` |
| `QTimer::singleShot(0, ...)`, queued connection | `rdil_core::timer::after(cx, 0.0, ..)`, a poster, `connect_queued` |
| `QCoreApplication::applicationState` | `Application.state`, `onActivated`, `onSuspended` |

## Style A — a `global` your Rust feeds

Best for "state a service publishes for screens to read".

```dil
global App {
    readonly property bool  connected: false
    readonly property real  temperature: 0
    signal toast(text: string)
}
```

```rust
crate::app::App::set_temperature(cx, t);            // readonly for .dil handlers; Rust sets it
crate::app::App::toast(cx, "connected".to_string()); // a global signal, delivered next frame if between frames
```

(`crate::app` is the module of the `.dil` file the global is declared in: `app.dil`.)

Every global property carries a version counter bumped on a real change; a
component that reads one compares the counter once per frame and dirties exactly the
bindings that read that property. A theme change recolours everything in one frame.

## Style B — `bind` a property to a Rust expression

```dil
native {
// the app's own state: here in the .dil file's module; usually a module of your crate
pub struct State { pub frames: i32 }
thread_local! {
    pub static STATE: std::cell::RefCell<State> = const { std::cell::RefCell::new(State { frames: 0 }) };
}
}

Screen : VerticalLayout {
    property int frames: 0 bind "STATE.with_borrow(|s| s.frames)"
    property int inFlight: 0 bind "rdil_net::in_flight()"
}
```

`bind` takes a quoted Rust expression of the property's type, with the context as `cx`.
It is read **once per frame drawn** and the setter is called only if the value changed —
so a bound property that sits still costs one comparison. This replaces the pattern
"Q_PROPERTY + NOTIFY signal + context property" for read-mostly state. It costs you a
poll, not a signal; the price is bounded and cheap.

Reading a Rust value like this **cannot wake an idle app**: if your code changes it from
another thread, post the change (below), which wakes the host.

## Style C — `native` functions and handlers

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
    Text {
        text: "hash {root.titleHash()}"
        onClicked: native { self.set_taps(0); }
    }
}
```

In a native body:

| name | is |
| --- | --- |
| parameters | by their `.dil` names, snake_case |
| `self` | the component's native view: `self.taps()`, `self.set_taps(v)` (dirties dependents), `self.emit_tapped(n)` |
| `self.cx()` | the context: the tree, timers, settings, models |
| an element with an `id` | `self.<id>_item()` (its item in the tree), `self.<id>_with(..)` for a held component |
| `self.me()` | a handle to the component for a callback that runs later |

rdilc compiles the body inside the generated module and keeps a map from the generated
lines back to the `.dil`, so Rust errors and panics point at the `.dil` line.

**Read first, then call.** `self.cx()` borrows the component, so read what you need before
the call that takes the context: `let url = self.url().to_string(); rdil_net::get(self.cx(), &url, ..)`.

**The crucial rule — `reads(...)`.** `rdilc` can't see what Rust reads, so a native
function used in a *binding* says it:

- `reads(title, list.offset)` lists what it reads besides its parameters; a
  binding calling it depends on exactly those. The function then gets a read-only
  view, so a write doesn't compile.
- `reads()` — nothing but its parameters.
- No `reads` list — it may do anything, so only a **handler** can call it (directly
  or through other functions).
- A native *handler* needs no list.

Changing an element's field from Rust behind rdil's back (through the tree) **bypasses
the bindings**: nothing that reads it recomputes, and a binding on it will overwrite the
value. Set component properties through `self.set_<name>()` instead.

This is the counterpart to Qt's `NOTIFY` discipline: in Qt you emit a signal so the
engine knows a value changed; in rdil you tell `rdilc` what a function reads and go
through the setters so the dirty bits get set.

## Style D — native declarations: the `qmlRegisterType` replacement

Written at file scope. `class` names the Rust type. Every declaration says a `header`
(the syntax is DIL's, where it is the C++ include); rdil uses it only for a native
element, where `header "x.h"` names the Rust file beside the `.dil` (`x.rs`) that
implements it, and passes over it elsewhere.

```dil
native type RoastLog class "crate::roast::RoastLog" header "roast.h"

native object ProfileViewModel class "crate::profile::ProfileViewModel" header "profile.h"
{
    function hasProfile() -> bool reads()
}

native object ProfileEditModel : ProfileViewModel class "crate::profile::ProfileEditModel" header "profile.h"
{
    readonly property real energy read getEnergy
    property int crackTime read getCrackTime write setCrackTime
    function loadProfile(id: int) -> bool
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

### `native type` — an object the app owns

An `Rc` to the app's object (`Rc<crate::roast::RoastLog>`), empty until given, compared by
identity, passed through properties, parameters, returns and native element properties.
rdil never reads into it.

### `native object` — an object a component owns

```dil fragment
ProfileEditModel { id: model }        // built with the component, dropped with it
Button { onClicked: model.loadProfile(7) }
Connections { target: model; onPointsChanged: refresh() }
```

- Made with `Default` with the component's instance and dropped with it; in the
  tree but not in the picture (like a Timer). The component holds it as an `Rc`, so the
  type keeps what changes behind `Cell`/`RefCell`.
- **Properties are the type's getters**, read every frame they are read
  (`fn getEnergy(&self) -> f64`) and, unless `readonly`, written through its setter
  (`fn setCrackTime(&self, cx: &mut Cx, v: i32)`). This is polling, not `NOTIFY`.
- **Functions** take the context after `self` (`fn loadProfile(&self, cx: &mut Cx, id: i32) -> bool`)
  and are called from handlers; one marked `reads()` may be called from a binding and is
  re-evaluated only when its arguments change — "as QML treats a Q_INVOKABLE".
- **Signals** are closures the type is handed: `fn on_points_changed(&self, f: Box<dyn Fn()>)`,
  arguments as the closure's parameters. The type calls the closure when it emits; what it
  carries waits in the component and is raised at the start of the next frame, on the frame
  thread.
- `model` is also a **value of the object's type**: `profileModel: model` gives
  it to a native element; `property ProfileEditModel m` holds one. An empty `m`
  calls nothing and answers the return type's zero.
- `: Base` names the native type it derives from: the type gives the base's members too
  (Rust has no inheritance; a `Deref` to the base, or the methods written out).

Functions of native declarations take and return `int`, `real`, `bool`, `string`,
`color`, a `native type`, or a `list` of the first five (a `Vec` by value).
**Not** arbitrary structs. If a call needs more, use a `native struct`.

A native object's property read *through* another property that holds the object
(`log.yellowingTime`) is polled each frame like an element property.

### `native element` — your custom-painted item

`rdilc` writes, for `ProfileDrawer`, a `ProfileDrawerBase` with each property's storage
(and the painted item's own, `painted`), and a trait `ProfileDrawerItem` with each
property's getter and setter (a setter repaints), `update()`, and the functions to write.
Your file (`profiledrawer.rs` beside the `.dil`, the module rdilc includes) defines the
type and implements the trait:

```rust
use super::*;
use rdil_ui::painted::Painter;

#[derive(Default)]
pub struct ProfileDrawer {
    base: ProfileDrawerBase,
}

impl ProfileDrawerItem for ProfileDrawer {
    fn base(&self) -> &ProfileDrawerBase { &self.base }
    fn base_mut(&mut self) -> &mut ProfileDrawerBase { &mut self.base }
    fn paint(&mut self, p: &mut Painter<'_>) { /* rdil_ui::painted: QPainter's subset, in dp */ }
    fn set_option(&mut self, key: String, value: String) { /* .. */ }
}
```

`Painter` is a `QPainter` subset. `self.update()` repaints the item. A `readonly`
property is the type's to set and is read back polled. For imperative drawing *inside* a
`.dil`, `Canvas { onPaint: ... }` is QML's Context2D, all of it, retained as Qt's is;
`Shape`/`ShapePath` with every `Path` element, `ShaderEffect` (one per element, with a
vertex stage and other items as textures) and `MultiEffect` are there too.

### What replaced `Q_GADGET`

```dil
native struct ParamMeta class "crate::synth::ParamMeta" header "synth.h" {
    exists: bool
    name:   string
    min:    real
    max:    real
}

Knob : Item { property ParamMeta meta }
```

Listed field names must match the struct's fields; the struct derives `Clone`,
`Default` and `PartialEq`.

## Calling into the screen from Rust

Rust reaches a component through the native view its native bodies get, and later through
the handle `self.me()` gives:

```dil
MainScreen : Column {
    property string title: ""
    signal tapped(n: int)

    function startLoad() native {
        let me = self.me();
        rdil_core::timer::after(self.cx(), 500.0, move |cx| {
            me.with(cx, |s| {
                s.set_title("from Rust".to_string());
                s.emit_tapped(3);
            });
        });
    }

    Text { text: title }
}
```

`me.with(cx, |s| ..)` runs on the next frame with the component's native view, and does
nothing if the component is gone. A component a handler makes (`Card.create(board, {..})`)
is a `Handle<Card>` in the context's store.

A generated module's types (enums, structs) are in the module of their `.dil` file, so
`s.set_mood(crate::main::Mood::Busy)` works.

**Setting from Rust vs. from a handler:** both go through `set_<name>()`, which ORs
the dirty mask; what depends on it is recomputed in that frame. A derived
property given a value from Rust **replaces its binding** (QML's rule).

## Signals and slots in Rust

`rdil_core::signal::Signal` is Qt's `connect` without `moc`. A signal of your own is a
field:

```rust
use rdil_core::signal::{Connection, Receiver, Signal};
use rdil_ui::Cx;

#[derive(Default)]
pub struct Thermostat {
    pub changed: Signal<Cx, f64>,               // 8 bytes; emitting to nobody is one test
    pub failed: Signal<Cx, (i32, String)>,
}

pub struct Panel {
    pub receiver: Receiver,                     // its links go when it is dropped
}

pub fn wire(t: &mut Thermostat, panel: &mut Panel, cx: &mut Cx) {
    t.changed.connect(|_cx, c| println!("{c:.1}"));          // lives as long as t
    t.changed.connect_receiver(&mut panel.receiver, |_cx, _c| {}); // dropped when panel goes
    let mut c: Connection = t.changed.connect(|_cx, _c| {}); // c.disconnect() drops it
    t.changed.connect_queued(|_cx, _c| {});                  // Qt::QueuedConnection
    t.changed.emit(cx, &21.5);                               // emit
    c.disconnect();
}
```

| Qt | rdil |
| --- | --- |
| `connect(&t, &T::changed, &p, &P::show)` | `t.changed.connect_to(p_handle, \|p, cx, v\| p.show(cx, *v))` (a component) |
| `connect(&t, &T::changed, ctx, lambda)` | `t.changed.connect_receiver(&mut ctx.receiver, closure)` |
| `connect(...)` returns a `QMetaObject::Connection` | `connect()` returns a `Connection` (`disconnect()`, `connected()`) |
| receiver destroyed: disconnected | the same for a `Receiver` or an rdil component; keep the `Connection` for anything else |
| several arguments | a tuple: `Signal<Cx, (i32, String)>` |
| `Qt::QueuedConnection` | `connect_queued(f)` |
| emit from another thread (AutoConnection) | another thread never touches a signal: it posts a closure that emits |

A signal a `.dil` declares is heard in the `.dil` (a handler, `Connections`), and from Rust
through the component's native view (`self.emit_<name>(..)` raises it).

What it costs: a `Signal` is one pointer, and a component pays nothing until something
connects to it. Emitting calls the listeners connected when it starts, in order; one
disconnected meanwhile is not called.

## Threads: one frame thread

Everything rdil runs is on the frame thread: bindings, handlers, network
callbacks, timer callbacks, native-object signal deliveries. The compiler enforces it: the
context and the screen are not `Send`. So:

```rust
fn derive_later(cx: &mut rdil_ui::Cx) {
    let poster = rdil_core::PostHost::posted(cx).poster();
    std::thread::spawn(move || {
        let key = derive_slowly();
        poster.post(move |cx: &mut rdil_ui::Cx| crate::app::App::set_key(cx, key)); // frame thread, next frame
    });
}
```

- A poster is the one thing any thread may use; the task runs at the top of
  the next frame, before timers and frame-task hooks, in posted order, and wakes
  an idle host.
- `rdil_core::worker::SerialWorker` is one thread with a queue and an optional recurring
  `tick(ms, f)`. Lazily started, stopped when dropped (dropping queued tasks). Use it for
  a device link or an embedded engine.
- `rdil_core::worker::Coalescer<K, V>` batches last-value-per-key on a fixed window with
  an immediate lane (`put_now`) — what a 20 Hz knob-write loop needed.

```rust
let mut io = rdil_core::worker::SerialWorker::new();
io.tick(50, move || flush_writes());
io.post(move || send(frame));
```

There is no `QMetaObject::invokeMethod(..., Qt::QueuedConnection)`; a poster is its
replacement. No `QObject` thread affinity to think about.

## Timers from Rust

```rust
use rdil_core::timer::TimerHost;

let tick = rdil_core::timer::every(cx, 60000.0, |cx| crate::scheduler::check(cx));
rdil_core::timer::after(cx, 0.0, |cx| crate::queue::pump(cx)); // "once this stack has unwound"
cx.timers().cancel(tick);
```

Callbacks run on the frame thread from the frame-task hook; a timer asks the host
for a frame at the soonest deadline, so an idle app sleeps until then. Nothing
runs while the host draws no frames (activity without a window); what fell due
runs once on the first frame back — an `every` doesn't replay missed intervals.

## Persistence

- `persist property int page: 0` — saved as `"<Component>.<property>"` in one
  text file in the app's data folder; read back when the component is built (so the
  default is what a first run gets), written whenever it moves (write-through via
  temp + rename). bool/int/real/string/color, and -- kept as JSON text -- a
  list, a struct or an enum (an enum by its value's name). A `persist` property
  in a repeated block is kept per copy, under the row's `key`/`id` field or its
  index, or under `persist(key: expr)`. Only a property the component owns can
  persist (not a computed one, an alias, a `bind` or a `state`). A `persist`
  property animated every frame writes the file every frame.
- QtCore's `Settings { category: "x"; property int a; property alias b: foo.text }`
  also exists; an alias persists through its getter/setter.
- From Rust: `rdil_ui::settings` (`get_string`, `set_bool`, ...;
  `set_autoflush(cx, false)` holds writes for a burst). The preview keeps values only with
  `--settings <file>`.

## Lifecycle

```dil
MainScreen : VerticalLayout {
    function refresh() { }
    function save() { }

    onActivated: refresh()      // came to the foreground (handlers on a component's root)
    onSuspended: save()         // stopped being visible (suspended or hidden)
}
```

`Application.state` is `"active" | "inactive" | "suspended" | "hidden"`. They
count transitions, so a suspension and the return that ended it both run even
with no frame between them. On Android the host builds one frame the moment the
app is stopped (no surface), so `onSuspended` runs before the process can be killed.
Use it in place of `Qt.application.onStateChanged`.

## Frame scheduling for your own code

An idle screen draws nothing. Things that change by themselves say so. If your
Rust changes something on screen by itself, call `cx.tree.want_next_frame()` or
`cx.tree.want_frame_at(t)`; from another thread post the change (a post wakes the host)
or call `rdil::host::request_frame_from_anywhere()`. A missing wake is why "my screen only
updates when I touch it".

## Where to look in the samples

- `samples/habits` — a Rust back end (a store over SQLite, a bridge) exposed through
  globals and a row model.
- `samples/btguide` — a device link on callbacks, `Rc`/`Weak` wiring, posted results.
- `samples/graphicsguide` — a `native element` painting a chart.
