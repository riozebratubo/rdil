# 6. Talking to Rust

**Modules:** `rdil-ui` (the generated structs, `bind`, `native`, globals, `Cx`) and
`rdil-core` (posting from another thread).

A screen can do a lot on its own. When it needs your own code — a calculation,
a file, a database, a device — that code is Rust, and this page shows the four
ways a screen and Rust reach each other. It assumes you can read a little Rust;
[Native code in Rust](../FROM_DIL_TO_RDIL.md#4-native-code-in-rust) has the whole picture.

| you want | use |
| --- | --- |
| the screen to **show** a Rust value | `bind` |
| a tap to **run** Rust | a `native` function |
| Rust to **change** what the screen shows | a `global`, or the screen's setters |
| Rust on **another thread** to report back | a poster |

## 1. Showing a Rust value: bind

```dil
native {
thread_local! {
    pub static DOWNLOADS: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
}
}

Stats : Column {
    property int downloads: 0 bind "DOWNLOADS.with(|d| d.get())"

    Text { text: "{downloads} files downloaded" }
}
```

`native { ... }` at the top of a file is Rust, copied as it is into the module rdilc
writes for that file. Usually it is a `use` of your own module, or a few small items.

`bind "DOWNLOADS.with(|d| d.get())"` means: once per frame drawn, work out this Rust
expression, and if it changed, set the property. The text follows. The expression can use
`cx`, the context (section 3), and anything the module reaches: `crate::library::count(cx)`.

## 2. Running Rust from a tap: native functions

A function whose body is Rust is marked `native`:

```dil
native {
pub fn reversed(s: &str) -> String {
    s.chars().rev().collect()
}
}

Reverser : Column {
    property string input: "hello"
    property string output: ""

    function reverse() native {
        let r = reversed(&self.input());
        self.set_output(r);
    }

    TextField { text: input; onTextChanged: { input = text } }
    Button { text: "Reverse"; onClicked: { reverse() } }
    Text { text: output }
}
```

Inside the body, `self` is the component. Each property `x` has a getter
`self.x()` and a setter `self.set_x(value)`; a property written `camelCase` in the `.dil`
is `snake_case` here (`wordCount` is `self.word_count()`). Using the setter (not some other
way of changing the value) is what makes the screen update. `self.cx()` is the context, for
the calls of rdil's that take it.

A native function that a **binding** calls must say what it reads, with
`reads(...)`, because rdilc cannot see inside Rust:

```dil
Hasher : Column {
    property string title: "rdil"

    function hash() -> int reads(title) native {
        let mut h: u32 = 5381;
        for b in self.title().bytes() {
            h = h.wrapping_mul(33).wrapping_add(b as u32);
        }
        (h & 0x7fff_ffff) as i32
    }

    TextField { text: title; onTextChanged: { title = text } }
    Text { text: "hash: {hash()}" }
}
```

## 3. Rust changing the screen: globals

A `global` is a set of properties every screen can read, and Rust can set:

```dil
global Player {
    property string song: ""
    property bool   playing: false
}

NowPlaying : Column {
    Text { text: Player.playing ? "Playing {Player.song}" : "Stopped" }
}
```

From your Rust, on the frame thread, with the context:

```rust
// the global is declared in hello.dil, so it is crate::hello::Player
use crate::hello::Player;

pub fn on_song_started(cx: &mut rdil_ui::Cx, title: &str) {
    Player::set_song(cx, title.to_string());
    Player::set_playing(cx, true);
}
```

Every screen that reads `Player.song` updates in the same frame. Globals are
the usual way to publish an app's state — the signed-in user, a download's
progress — from Rust.

**The context.** Everything rdil keeps for the running app — the screens, the models, the
timers, the settings, the globals — lives in one value, the context (`rdil_ui::Cx`). A
function that changes what the screen shows takes it as `cx: &mut rdil_ui::Cx`. You get one
from wherever rdil calls you: `self.cx()` in a native body, the first argument of a callback,
`app.with_cx(|cx| ...)` in `main.rs`.

## 4. Work on another thread: a poster

Everything the screen does happens on one thread, the **frame thread**. Slow
work — a big file, a long calculation — belongs on a thread of its own, so the
screen keeps moving. When it is done, hand the result back with a **poster**:

```rust
pub fn count_words_in_background(cx: &mut rdil_ui::Cx, path: String) {
    let poster = rdil_core::PostHost::posted(cx).poster(); // taken on the frame thread
    std::thread::spawn(move || {
        let words = count_words(&path);                    // slow, on this thread
        poster.post(move |cx: &mut rdil_ui::Cx| {          // runs on the frame thread, next frame
            crate::hello::Library::set_word_count(cx, words);
        });
    });
}
```

Another thread has no context, so it cannot call a setter at all: the compiler will not let
it. The poster is the way back. rdil's own modules (network, Bluetooth, files) already call
you back on the frame thread, so you only need this for threads you start.

## Where to put the Rust

In the app's `main.rs`, or better in `.rs` files of your own, declared as modules in
`main.rs`:

```rust
// main.rs
include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));
include!(concat!(env!("OUT_DIR"), "/dil_host_app.rs"));

mod library;   // library.rs, beside main.rs

fn main() -> std::process::ExitCode {
    dil_start(|app| app.run::<hello::Hello>())
}
```

and reached from the `.dil` by its path, `crate::library::...`, in a `native` body or a
`bind`.

## Next

- [Native code in Rust](../FROM_DIL_TO_RDIL.md#4-native-code-in-rust) — every way Rust and
  rdil meet, in detail
- [7. Networking](07-networking.md) — the first of the module guides
