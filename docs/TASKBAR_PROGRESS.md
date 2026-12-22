# Progress on the taskbar button

A long job -- a copy, a download, an export, a render -- is usually watched
from somewhere else: the window is behind others, or minimised. The desktop has
a place for exactly this: a progress bar drawn on the app's own button in the
taskbar (Windows), on its Dock icon (macOS) or on its launcher icon (Linux).

rdil gives you that bar with one API on every desktop, `Dil.taskbarProgress` in a
`.dil` and `rdil_ui::taskbar` in Rust, and does nothing on a phone. This
guide shows how to turn it on, the five calls and what each one shows, and
the patterns that keep the bar honest: always ending it, pausing it, failing it,
reporting from a worker thread, and more than one window.

Every `dil` example here compiles (`tests/guide-docs/doc_examples.py`).
The sample that tries every call is `samples/taskbarprogress`.

![The app's taskbar button on Windows: none, indeterminate, 40 %, paused, error, 50 %, ended, error right after start, and an independent window's own button at 60 % and ended](images/taskbar_progress/windows-states.png)

## Contents

1. [Turning it on](#1-turning-it-on)
2. [The five calls](#2-the-five-calls)
3. [A first bar](#3-a-first-bar)
4. [Paused and failed](#4-paused-and-failed)
5. [From Rust](#5-from-rust)
6. [More than one window](#6-more-than-one-window)
7. [Phones, and saying so](#7-phones-and-saying-so)
8. [What each desktop shows](#8-what-each-desktop-shows)
9. [Linux: the .desktop file](#9-linux-the-desktop-file)
10. [Mistakes](#10-mistakes)
11. [Reference](#11-reference)

---

## 1. Turning it on

The bar is opt-in, like the tray icon and the other desktop modules: turn on the
`taskbar_progress` feature in the app's `Cargo.toml`, and name the `taskbar` module in
`build.rs`, which gives the `.dil` files `Dil.taskbarProgress`.

```toml
# Cargo.toml
[features]
default = ["taskbar_progress"]
taskbar_progress = ["rdil/taskbar_progress"]
```

```rust
// build.rs
rdilc::build::app(&["main.dil"], &rdilc::build::Options {
    modules: vec!["taskbar".to_string()],
    ..Default::default()
});
```

Without the word the app carries none of it: no COM on Windows, no D-Bus
signal on Linux, no Dock drawing on macOS. A `.dil` that uses
`Dil.taskbarProgress` anyway does not compile, and the error says what to add:

```
main.dil:37:42: error: 'Dil.taskbarProgress.start' needs the taskbar progress bar: add "taskbar" to `modules` in build.rs, with the `taskbar_progress` feature in Cargo.toml (DIL's TASKBAR_PROGRESS)
```

The same word builds for Android and iOS too, where every call does nothing,
so one `.dil` serves every platform without `if`s.

## 2. The five calls

| call | shows |
| --- | --- |
| `Dil.taskbarProgress.start()` | busy, no value yet: an **indeterminate** bar |
| `Dil.taskbarProgress.set(percent)` | the value, 0 to 100, in the normal colour |
| `Dil.taskbarProgress.pause()` | the bar as it is, in the **paused** colour |
| `Dil.taskbarProgress.error()` | the bar as it is, in the **error** colour |
| `Dil.taskbarProgress.end()` | no bar |

plus `Dil.taskbarProgress.available()`, which says whether this platform shows
one at all (section 7).

How they follow one another:

- `start()` stays indeterminate until the first `set()`.
- `set()` works from any state. It starts the bar if none is up, and it ends a
  pause or an error: **`set()` is how you resume**.
- `pause()` and `error()` keep the value and change only the colour. If they
  are called while there is no value yet (right after `start()`), they show a
  **full** bar in that colour, because an empty red bar would show nothing.
- `end()` takes the bar away, whatever it was showing.
- A value outside 0..100 is clamped. Calling `set()` with the value it already
  shows costs nothing: the call returns before it reaches the system.

Each call also takes a Window last, optionally (section 6). Leaving it out
means the app's own window.

## 3. A first bar

A job that reports 0 to 100. A `Timer` stands in for the real work. The bar
goes up when the job starts and goes away when it finishes:

```dil
CopyJob : ApplicationWindow {
    id: win
    title: "Copy"

    property real done: 0          // 0..100
    property bool running: false

    // Stands in for real work: one percent every 40 ms.
    Timer {
        id: work
        interval: 40
        repeat: true
        onTriggered: {
            win.done = Math.min(100, win.done + 1)
            Dil.taskbarProgress.set(win.done)
            if (win.done >= 100) {
                work.stop()
                win.running = false
                Dil.taskbarProgress.end()
            }
        }
    }

    VerticalLayout {
        anchors.fill: parent
        anchors.margins: 16
        spacing: 12
        ProgressBar { width: fill; from: 0; to: 100; value: win.done }
        Button {
            text: win.running ? "Copying..." : "Copy"
            enabled: !win.running
            onClicked: {
                win.done = 0
                win.running = true
                Dil.taskbarProgress.start()     // busy before the first value
                work.start()
            }
        }
    }
}
```

Three habits are worth copying from it:

- **`start()` before the first value.** The bar appears the moment the user
  asks, even if the first real number takes a while (opening files, a
  connection, counting what to copy).
- **The same number in both places.** The in-window `ProgressBar` and the
  taskbar show `win.done`, so they can never disagree.
- **Every way out ends it.** Finished, cancelled, failed and dismissed: each
  path that stops the job calls `end()` (or `error()`, section 4). A bar left up
  after the work has stopped is the one real bug this API makes possible. When
  the app quits, the system takes the button and its bar away by itself.

## 4. Paused and failed

The same job, paused and resumed, and a failure that stays on the button
until the user does something about it:

```dil fragment
    function pauseJob() {
        work.stop()
        win.state = "paused"
        Dil.taskbarProgress.pause()             // the bar stays where it is, paused colour
    }

    function resumeJob() {
        win.state = "running"
        Dil.taskbarProgress.set(win.done)       // set() ends the pause
        work.start()
    }

    function fail() {
        work.stop()
        win.state = "failed"
        Dil.taskbarProgress.error()             // red until the user does something
    }

    function dismiss() {
        win.state = "idle"
        win.done = 0
        Dil.taskbarProgress.end()
    }
```

(The whole screen is `cases/ok_pause_error.dil`.)

There is no `resume()`: `set()` with the current value is the resume, and
**Retry** reuses `resumeJob()` for the same reason. Leave an error up until the
user has seen it (they may come back to the window only because the button
turned red), and end it when they dismiss it or retry.

Pausing is for a job that is **waiting** (for the user, for a network to come
back, for a disk to be plugged in), not for one that is slow. A slow job keeps
calling `set()`.

## 5. From Rust

When the work is Rust, the same five calls are in `rdil_ui::taskbar`, with the context
first, `set(cx, percent, ..)` and an optional window last.

Like every call that touches a window, they belong to the **frame thread**.
A job on a thread of its own reports back through a poster, as
[From DIL to rdil, section 4.7](FROM_DIL_TO_RDIL.md#47-threads) explains:

```rust
fn copy_one_file(index: i32) -> bool { true } // yours: the slow part

pub fn copy_files(cx: &mut rdil_ui::Cx, count: i32) {
    rdil_ui::taskbar::start(cx, None);                       // frame thread: indeterminate
    let poster = rdil_core::PostHost::posted(cx).poster();
    std::thread::spawn(move || {
        for i in 0..count {
            if !copy_one_file(i) {
                poster.post(|cx: &mut rdil_ui::Cx| rdil_ui::taskbar::error(cx, None));
                return;
            }
            let percent = 100.0 * f64::from(i + 1) / f64::from(count);
            poster.post(move |cx: &mut rdil_ui::Cx| rdil_ui::taskbar::set(cx, percent, None));
        }
        poster.post(|cx: &mut rdil_ui::Cx| rdil_ui::taskbar::end(cx, None));
    });
}
```

You don't need to slow the updates down. Posting a `set()` for every file is fine:
posted work runs once per frame, and a value the bar already shows is dropped
before it reaches the system.

When the screen shows the job too, it is usually simpler to have Rust set one
property (a global's `progress`, say) and let the `.dil` make the
`Dil.taskbarProgress` calls in one place, as in section 3.

## 6. More than one window

On Windows every window that has a taskbar button can have a bar of its own.
That is the app's own window, and every `Window` that is `independent: true`.
Name the window as the last argument:

```dil
Studio : ApplicationWindow {
    id: main
    title: "Studio"

    Window {
        id: renderWin
        title: "Render queue"
        independent: true            // its own taskbar button
        width: 360
        height: 160

        property real done: 0

        Timer {
            id: render
            interval: 60
            repeat: true
            onTriggered: {
                renderWin.done = Math.min(100, renderWin.done + 2)
                Dil.taskbarProgress.set(renderWin.done, renderWin)
                if (renderWin.done >= 100) {
                    render.stop()
                    Dil.taskbarProgress.end(renderWin)
                }
            }
        }

        Button {
            anchors.centerIn: parent
            text: "Render"
            onClicked: {
                renderWin.done = 0
                Dil.taskbarProgress.start(renderWin)
                render.start()
            }
        }
    }

    Button {
        anchors.centerIn: parent
        text: "Open the render queue"
        onClicked: { renderWin.show() }
    }
}
```

What to know:

- Each window keeps its **own** state: the main window can show 40 % while the
  render queue shows an error.
- A Window that is **owned** (the default: no `independent`) has no taskbar
  button, so a bar named for it shows nowhere. Leave the window out, and the bar
  goes on the main button, which is usually what you want.
- A call made **before** the window is shown is kept, and appears when its
  button does. A window that is hidden and shown again gets its bar back.
- **macOS and Linux** have one Dock or launcher icon for the whole app. The
  window argument is accepted and ignored there: whatever was called last, for
  any window, is what the icon shows. An app that runs two jobs at once in two
  windows should decide which one the icon follows (the most recent, or the
  one that failed).

## 7. Phones, and saying so

On Android and iOS there is no taskbar or dock to put a bar on. Every call
does nothing there, so the code in sections 3 to 6 runs unchanged. Use
`available()` to leave out a setting that would mean nothing:

```dil
Settings : ApplicationWindow {
    id: win
    title: "Settings"

    persist property bool showOnTaskbar: true

    VerticalLayout {
        anchors.fill: parent
        anchors.margins: 16
        CheckBox {
            visible: Dil.taskbarProgress.available()   // no such setting on a phone
            text: "Show progress on the taskbar button"
            checked: win.showOnTaskbar
            onToggled: {
                win.showOnTaskbar = checked
                if (!checked) {
                    Dil.taskbarProgress.end()
                }
            }
        }
    }
}
```

`available()` never changes while the app runs, so a binding may read it. The
other five may not: they change something outside the screen, so they belong in
handlers and functions (section 10).

On Linux `available()` is true even where the desktop draws nothing (stock
GNOME, section 8). No program can ask the shell whether it listens.

## 8. What each desktop shows

| | Windows | macOS | Linux |
| --- | --- | --- | --- |
| where | the window's taskbar button | the Dock icon | the launcher / dock icon |
| `start()` | sliding marquee | a segment sliding across the bar | an empty bar |
| `set(v)` | green bar | bar in the system accent colour | bar |
| `pause()` | yellow | yellow | the bar as it is (no paused state) |
| `error()` | red | red | the icon is marked **urgent** (it flashes or highlights) |
| `end()` | gone | the plain icon again | gone, urgent cleared |
| per window | yes, for each button | no, one icon | no, one icon |
| how | `ITaskbarList3` | rdil draws the Dock tile | `com.canonical.Unity.LauncherEntry` over D-Bus |

On **Windows** the bar comes back by itself when the shell makes the button
again: after Explorer restarts, or after the window was hidden (to the tray, say)
and shown.

On **macOS** rdil draws the icon with the bar over its foot. While the bar is
indeterminate a timer redraws it about 12 times a second; at any other time
the Dock is redrawn only when you call.

On **Linux** the bar is a message on the session bus that docks listen for:
KDE Plasma's task manager, Ubuntu Dock (Dash to Dock), Dash to Panel, Plank and
Latte. **Stock GNOME Shell shows nothing.** The calls are still safe there.

## 9. Linux: the .desktop file

A Linux dock knows which icon is yours by your app's `.desktop` file, so the
bar's message names that file. By default it is `<id>.desktop`, the name the
build gives the file it generates (`id` in the Linux manifest). That is right
for any app installed the rdil way (`--install-desktop`, the AppImage).

If the app is installed under another file name (a distribution package, a
Flatpak, a `.desktop` you write yourself), say so in `LinuxManifest.json`:

```json
{
  "id": "org.example.Copier",
  "desktop_id": "copier"
}
```

`desktop_id` is the file's name without `.desktop`. A variant build adds its
suffix to it, as it does to `id`. The apps in this repository spell theirs out
even where it equals `id`, so the key is easy to find.

If the bar never shows on a desktop that should show it, watch the bus while
pressing Start:

```sh
dbus-monitor "interface='com.canonical.Unity.LauncherEntry'"
```

Each change is an `Update` naming `application://<desktop_id>.desktop`. If they
arrive but the dock shows nothing, the name does not match an installed
`.desktop` file.

## 10. Mistakes

**A call in a binding.** The calls change something outside the screen, so
`rdilc` refuses them where a value is computed:

```dil fragment
Text { text: Dil.taskbarProgress.set(done) }
```
```
error: 'Dil.taskbarProgress.set' reaches outside the screen, so it belongs in a handler rather than a binding
```

To make the bar follow a property, call `set()` where the property changes (a
handler, the function that does the work) or in an `onDoneChanged` handler.

**A name that is not one of the six.** There is no `stop()`, `resume()` or
`clear()`:

```
error: unknown builtin 'Dil.taskbarProgress.stop'
```

Use `end()` to stop and `set()` to resume.

**Forgetting the word.** See section 1. The error names `TASKBAR_PROGRESS`.

**A bar left up.** Not an error anyone reports for you. Check every path out of
the job: finished, cancelled, failed, the window closed in the middle.

**A bar on an owned Window.** Shows nowhere (section 6). Leave the window out.

**Calling from a worker thread in Rust.** Go through a poster (section 5); the compiler
will not let a worker reach the context.

## 11. Reference

`.dil` (the `taskbar_progress` feature, the `taskbar` module):

| | |
| --- | --- |
| `Dil.taskbarProgress.available() -> bool` | false on Android and iOS; may be read in a binding |
| `Dil.taskbarProgress.start(window?)` | indeterminate until the first `set()` |
| `Dil.taskbarProgress.set(percent, window?)` | 0..100, clamped; starts the bar, ends a pause or an error |
| `Dil.taskbarProgress.pause(window?)` | value kept, paused colour (full bar while indeterminate) |
| `Dil.taskbarProgress.error(window?)` | value kept, error colour (full bar while indeterminate) |
| `Dil.taskbarProgress.end(window?)` | no bar |

`window` is a `Window` (an id, a `property Window`, a component built on
`Window`). Left out, it is the app's own window.

Rust (`rdil_ui::taskbar`):

```rust
pub fn available(cx: &Cx) -> bool;
pub fn start(cx: &mut Cx, window: Option<ItemId>);
pub fn set(cx: &mut Cx, percent: f64, window: Option<ItemId>);
pub fn pause(cx: &mut Cx, window: Option<ItemId>);
pub fn error(cx: &mut Cx, window: Option<ItemId>);
pub fn end(cx: &mut Cx, window: Option<ItemId>);
```

Frame thread only. A window is the root item of a Window element. `None` is the app's
own window.

Linux manifest: `desktop_id` (section 9). Specification:
[`REFERENCE.md`](REFERENCE.md), "The desktop's own state". Sample:
`samples/taskbarprogress`.
