# rdil without a GPU: the software renderer and embedded boards

rdil draws with a GPU on every phone and desktop it runs on. This is the other way to
draw, for what has none: a Linux board that boots straight into its app, a microcontroller
with a panel on a bus, and a test run on a machine with no graphics context. It is DIL's,
ported; DIL's `docs/EMBEDDED.md` is the longer account, and what is said here is what
differs.

**Status.** Everything here is built and checked on a PC; nothing has run on a device.

## The pieces

- **The renderer**: rdil-render's `soft` feature (`src/gpu/soft.rs`), in the place of every
  GPU backend -- the two cannot be in one build. The draw list then keeps items in place of
  triangles (`src/draw/items.rs`).
- **The host**: `crates/rdil-host-embedded`. A device writes a `Board` -- where pixels go,
  what was touched or typed, a clock -- and `Host` runs the app on it: frames on demand,
  only what changed drawn, in bands for a panel on a bus or into a framebuffer, turned for
  a panel mounted turned, with a mouse's arrow drawn where there is a mouse.
  - `MemoryBoard`: a board with no hardware, its events and clock scripted. What the
    crate's tests run on, and what an app's can.
  - `LinuxFb` (Linux only): DRM/KMS or `/dev/fb0`, evdev touch, mouse and keyboard, nothing
    linked but libc. The keyboard's layout is `DIL_KEYMAP` (`us gb de fr es it pt br`, or a
    file; `src/keymap.rs`).
  - `pico/`: a Raspberry Pi Pico 2. Read `pico/README.md` first: the standard library is
    built for it in a way that wants explaining.
- **An app**: `samples/thermostat`. Its own workspace, as the host is, because `soft` is a
  feature of crates the desktop hosts build without.

## Running it

```powershell
.\tools\cargo-config.ps1 samples\thermostat            # once: where rdil is, for plain cargo
cd samples\thermostat
cargo run --release -- shot.bmp                      # a frame on a board in memory, as a picture
cargo run --release -- --tap 290,90 shot.bmp         # ...after a tap
cd ..\..
.\tools\embedded\thermostat-pico.ps1                 # RP2350 firmware: build\thermostat-pico\thermostat.elf
```

**Glyphs made ahead of time.** `--bake-glyphs <file>` writes the glyph atlas the run ends
with (`rdil_render::font::write_baked`); built with `THERMOSTAT_GLYPHS=<file>` in the
environment, the app carries it (`rdil_host_embedded::add_glyphs`) and under the software
renderer draws its text from there: no atlas page in memory, no glyph to make on the first
frame. The Pico script does both. The file is DIL's format, and for the thermostat the
same bytes DIL's simulator writes.

What rdil does not have, and DIL does: a build with no TrueType code in it and one with no
picture decoders. The firmware carries its fonts, cut to the app's characters (build.rs,
`rdilc::font_subset`).

## Checks

```powershell
cd crates\rdil-host-embedded; cargo test             # the loop, bands and framebuffer, turned panels, the arrow, the layouts
.\tests\soft-render\soft-shots.ps1                   # twelve sample pages: the software renderer against OpenGL
.\tests\soft-render\soft-shots.ps1 -Dil <DIL's pictures>   # ...and against DIL's software renderer: no pixel apart
.\tools\soft-parity\run.ps1                          # one sheet of everything, DIL's frame and rdil's: the same bytes
cargo check --target aarch64-unknown-linux-gnu       # (in crates\rdil-host-embedded) the Linux board
```

## What is owed

A run on a Linux board and on a Pico: see DIL's `docs/EMBEDDED.md`, "What is owed", for
what to look at first on each, and `crates/rdil-host-embedded/pico/README.md` for what is
particular to rdil on a microcontroller. DIL's `docs/MCU_BRINGUP.md` is the full list of
what is still to write and to try on a Pico, for both trees.
