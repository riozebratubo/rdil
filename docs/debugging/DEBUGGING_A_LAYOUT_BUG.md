# Debugging a layout bug, step by step

A worked example: an app's **Add a library** dialog in a landscape phone
(2026-10-18). The bug was found and fixed in DIL, and rdilc has carried the same
rule since; this guide walks the same hunt with rdil's tools, in the order it was
run. The same steps fit most "it draws in the wrong place / overflows / overlaps"
bugs in a rdil app.

The symptom, on the phone (Xiaomi, `<serial>`, 2400x1080, 440 dpi):

- the fields ran on below the dialog's bottom edge, over the bottom bar;
- the Cancel / Next buttons were drawn on top of the Password field.

The cause turned out to be in **the compiler**, not in the app: `dlg.height`, read
inside a Dialog's own binding, compiled to the dialog's *content* height
instead of the height the app gave it. The ScrollView sized from it became as
tall as everything it held (6312 dp), so it had nothing to scroll, and it
clipped nothing.

Contents:

1. [See it on the device](#1-see-it-on-the-device)
2. [See it on the desktop preview](#2-see-it-on-the-desktop-preview)
3. [Measure the elements](#3-measure-the-elements)
4. [Rule out the paint cache](#4-rule-out-the-paint-cache)
5. [Read the generated Rust](#5-read-the-generated-rust)
6. [Find the rdilc code that wrote it](#6-find-the-rdilc-code-that-wrote-it)
7. [Fix rdilc and rebuild](#7-fix-rdilc-and-rebuild)
8. [Check what else the fix changes](#8-check-what-else-the-fix-changes)
9. [Write a regression test that fails without the fix](#9-write-a-regression-test-that-fails-without-the-fix)
10. [Back to the device](#10-back-to-the-device)
11. [Run the suites the change touches](#11-run-the-suites-the-change-touches)
12. [A second example: memory, with a profiler](#12-a-second-example-memory-with-a-profiler)
13. [Cheat sheet](#13-cheat-sheet)

All commands run from the repository's root, PowerShell unless it says Git
Bash. `<app>` is the app's folder (`samples\btguide`, `..\myapp`, ...).

---

## 1. See it on the device

### 1.1 Build and install a test copy

Never install a test build over the copy someone uses: give it another app id
with a variant (`AndroidManifest.<variant>.xml`, see
[Release](../RELEASE.md)), and build that:

```powershell
.\build.ps1 -Project <app> -Variant dil2 -Install -Serial <serial>
```

For an app you *can* install over, leave the variant out:

```powershell
.\build.ps1 -Project <app> -Install -Serial <serial>
```

### 1.2 Drive it with adb

The phone has to be awake. Then taps go in **screen pixels** of the phone
(2400x1080 in landscape):

```bash
adb -s <serial> shell input keyevent KEYCODE_WAKEUP
adb -s <serial> shell input tap 944 1000        # the Libraries tab
adb -s <serial> shell input tap 1252 778        # "Add a library"
adb -s <serial> shell input text "192.0.2.10" # types into the focused field
adb -s <serial> shell input keyevent KEYCODE_BACK # hides the keyboard
```

### 1.3 Take a screenshot

```bash
adb -s <serial> exec-out screencap -p > build/phone/rl-wiz1.png
```

Open the PNG to look at it. A screenshot that comes back **all black** means the
screen went to sleep: check with
`adb shell dumpsys power | grep mWakefulness` (`Dozing` = asleep) and wake it.

**Coordinates.** To tap something you see in a screenshot, take its pixel
position in the *full-size* PNG. If an image viewer shows it scaled, multiply
back (a 2400-wide PNG shown 2000 wide: × 1.2).

### 1.4 Logs and memory while it runs

```bash
pid=$(adb -s <serial> shell pidof org.example.app)
adb -s <serial> logcat -d | grep " $pid " | grep -E " [EWF] "      # errors and warnings
adb -s <serial> shell "grep VmRSS /proc/$pid/status"               # memory in use
```

Note the quotes around the `adb shell "..."` command: without them the `|` and
`$pid` are run by Git Bash on the PC, not on the phone.

---

## 2. See it on the desktop preview

The phone is slow to iterate on. The **preview** runs the same UI on Windows,
pretending to be a phone, and takes the same taps from the command line. Get the
bug there first.

### 2.1 Build and run the preview of the app

`tools\preview.ps1` builds the preview for an app's folder (the files, requests,
queries, routes, modules and style its `build.rs` gives `rdilc::build::app`) and
runs it. Everything it does not recognise goes to the preview itself:

```powershell
.\tools\preview.ps1 -App <app> --list
```

It compiles the `.dil` files with the rdilc of this working tree, so a change to
rdilc (step 7) is in the next run. `-BuildOnly` builds without running,
`-NoBuild` runs what was built last.

### 2.2 Pick the component and the device

`--list` prints every component compiled in (the **first one is the default**,
which need not be the app) and the device presets:

```
  0  moto g86 5G              1220 x 2712 @ 450 dpi
  1  generic phone            1080 x 2400 @ 420 dpi
  ...
```

So the app in a landscape phone is `Main --device 1 --landscape`.

### 2.3 Tap through to the bug and take a shot

```powershell
$O = 'build\phone'
.\tools\preview.ps1 -App <app> Main --device 1 --landscape --no-watch --no-font-pull --zoom 0.5 `
     --tap 300,344 --wait 600 --tap 1456,842 --wait 1500 --frames 120 `
     --shot "$O\pv-3.bmp"
python -c "from PIL import Image; Image.open(r'$O\pv-3.bmp').save(r'$O\pv-3.png')"
```

What each option does:

| option | why |
|---|---|
| `Main` | the component to show |
| `--device 1 --landscape` | the screen to pretend to be |
| `--no-watch` | do not wait for edits; exit after the shot |
| `--no-font-pull` | do not try to fetch the phone's fonts over adb |
| `--zoom 0.5` | the window, and the shot, at half the device's pixels |
| `--tap x,y` | a finger tap, in **device pixels** (not shot pixels) |
| `--wait ms` | let a page change or a popup open before the next tap |
| `--frames 120` | frames to draw before the shot; a popup needs some to open |
| `--shot file.bmp` | save the screen and exit |

With `--zoom 0.5` a point at (150, 172) in the shot is device pixel
(300, 344). Take one shot with no taps first, find the next thing to tap in it,
add the tap, shoot again. That is how the two taps above were found.

**Got nothing?** The first try showed no dialog at all: `--frames 30` was too few
for it to open. More frames, and a longer `--wait` after the tap that opens it.

The preview showed the same bug as the phone: Cancel/Next over the Password
row, and the fields running to the bottom edge.

---

## 3. Measure the elements

A screenshot shows *that* something is wrong. Numbers show *what*.

### 3.1 The accessibility dump: every element's box in dp

Build the preview with `-Accessibility`, so the controls keep their
`Accessible.*`, and add `--dump-a11y`:

```powershell
.\tools\preview.ps1 -App <app> -Accessibility Main --device 1 --landscape --no-watch --no-font-pull --zoom 0.5 `
     --tap 300,344 --wait 600 --tap 1456,842 --wait 1500 --frames 120 `
     --shot "$O\pv-4.bmp" --dump-a11y "$O\pv-4-a11y.txt"
Get-Content "$O\pv-4-a11y.txt"
```

```
# depth role x y w h (dp) name
0 StaticText 156.3 21.1 620.0 59.0 Add a library
0 EditableText 180.3 104.1 572.0 56.0 Name
0 EditableText 180.3 314.0 256.8 56.0 User name
0 StaticText 180.3 382.0 572.0 27.4 Leave both empty if ...
0 Button 629.0 348.6 67.3 52.0 Cancel
0 Button 704.3 348.6 64.0 52.0 Next
```

Read it like this: the buttons start at y = 348.6, but the User name field ends
at 314 + 56 = 370, and the hint text at 409. So the content really does run
**past the top of the buttons**: the boxes overlap, it is not just a drawing
problem.

### 3.2 Making an element show up in the dump

Only elements with an accessible role are in the dump; the ScrollView wasn't.
So give it one, **temporarily**, in the app's `.dil`:

```dil fragment
contentItem: ScrollView
{
    Accessible.role: Accessible.StaticText   // PROBE -- remove after
    Accessible.name: "PROBE-SV"
    ...
```

(`Accessible.Pane` is refused: rdilc lists the roles it takes in the error.)
Run the dump again (the preview rebuilds the changed `.dil`):

```
0 StaticText 180.3 96.1 572.0 6312.5 PROBE-SV
```

**6312.5 dp tall.** The ScrollView is meant to be the room between the title
and the buttons (about 236 dp). It is the full height of everything inside it,
so it scrolls nothing and clips nothing. That is the bug; now find out why.
Remove the probe lines afterwards.

The preview's side panel shows the same numbers by hand: pick an element in the
inspector and read its frame. `--dump-inspect <file>` writes the properties and
every frame that did work, for a run with no window to look at.

---

## 4. Rule out the paint cache

rdil keeps recordings of drawn subtrees (the paint cache). When a picture looks
stale or wrong, check it is not the cache before anything else. Same run, with
`--no-paint-cache`:

```powershell
.\tools\preview.ps1 -App <app> -NoBuild Main --device 1 --landscape --no-watch --no-font-pull --no-paint-cache --zoom 0.5 `
     --tap 300,344 --wait 600 --tap 1456,842 --wait 1500 --frames 120 --shot "$O\pv-5.bmp"
```

Same picture, so the cache is not it. Other switches worth knowing:

| switch | checks |
|---|---|
| `--no-paint-cache` | every subtree painted fresh each frame |
| `--no-dynamic-paint-cache` | only the static (rdilc-proved) caches |
| `--check-paint` | paints each replay fresh too and reports any difference |
| `--check-layout` | lays out from scratch too and reports any difference |
| `--no-incremental-layout` | full layout every pass |

If one of these makes the bug go away, the bug is in that machinery, not in
the app.

---

## 5. Read the generated Rust

rdilc turns each `.dil` into Rust. When a size is wrong, read **what the binding
compiled to**. The generated files are in the build script's `OUT_DIR`, one `.rs` a
`.dil`, under `target\`; find the one you want by name:

```powershell
$f = Get-ChildItem target -Recurse -Filter library_edit_dialog.rs | Sort-Object LastWriteTime | Select-Object -Last 1
Select-String -Path $f.FullName -Pattern 'n_sv\).h_off'
```

(`rdilc --emit-rust out.rs <file>.dil` writes one file's Rust without a build.)

Before the fix, the ScrollView's height read the dialog like this:

```rust
let dil_v = ((((((cx.tree.implicit_size(self.n_dlg_root, c).h / c.scale) as f64)
    - self.n_dlg.read(cx).map(|k| k.implicit_header_height()).unwrap_or_default())
    - ...) * (c.scale as f64)) as f32;
if set_changed(&mut cx.tree.n(self.n_sv).h_off, dil_v) {
    cx.tree.relayout(self.n_sv);
}
```

How to read it:

- `n_dlg` is the element with `id: dlg` (an instance of the Dialog component;
  `n_dlg_root` its root item); `n_sv` is `id: sv`, the ScrollView. An element
  with no id is `n3`, `n4`, ... in the order they appear.
- `h_off` / `w_off` hold a written height / width, in **pixels** (`* c.scale`
  turns dp into px; `/ c.scale` back).
- `cx.tree.frame(item)` is where layout actually put the item (px).
- `cx.tree.implicit_size(item, c)` is what the item's **content** measures to.

So the app's `height: Math.min(Screen.height - 32, 680)` went into the dialog's
`h_off` correctly, but the ScrollView's `dlg.height` was read as
`implicit_size(...).h`, the dialog's content height. That content includes the
ScrollView, so the ScrollView's height fed on itself.

Two more things in the generated file help:

- the `<file>_g` module at the top numbers every reactive slot
  (`S_dlgHeight`, `B12_n_sv_height`, `S_poll15_n_addLibrary_implicitHeaderHeight_`)
  and gives each a mask of what it dirties, with a comment naming the source
  (`// display scale`, `// property dlgHeight`);
- `self.dirty.test(<file>_g::B12_n_sv_height)` shows when a binding is
  re-evaluated: `B12` is the binding, `n_sv_height` what it writes.

---

## 6. Find the rdilc code that wrote it

Search the compiler for the text you saw generated:

```bash
grep -n "implicit_size({it}, c)" rdilc/src/emit/*.rs
# rdilc/src/emit/mod.rs:1679:  format!("((cx.tree.implicit_size({it}, c).{axis} / c.scale) as f64)")
```

That is the emitter's `Ref::Implicit` arm. The emitter writes whatever "Ref" the
semantic pass chose; find who chooses it:

```bash
grep -rn "Ref::Implicit\|Ref::BoundSize" rdilc/src/sema/
```

That leads to `size_as_property()` in `rdilc/src/sema/elements.rs`, which decides
how `x.width` / `x.height` is read, following the rules: `'b'` = the value of
its own binding, `'i'` = its implicit size, `0` = what layout made of it. The
first lines were:

```rust
// a popup is as big as it says it is, open or not
if el.overlay {
    return if el.instance_of.is_some() { b'i' } else { 0 };
}
```

Every popup instance (Dialog, Menu, Popup) answered with its implicit size,
**even when the app gave it a height**. A popup's `height` is the one
it was given.

---

## 7. Fix rdilc and rebuild

The fix (in `size_as_property`): a popup instance with a written width/height
answers `'b'`, the written value. A Window keeps its old answer, because the
user can resize a Window and then neither value is right:

```rust
// a popup is as big as it says it is, open or not
if el.overlay {
    if el.instance_of.is_none() {
        return 0;
    }
    // not a Window: the person resizes that one
    let a = if el.kind == "Window" { None } else { find_assignment(el, side) };
    if let Some(v) = a.and_then(|a| a.value.as_deref())
        && !is_size_keyword(v, &["content", "fill"])
        && v.unit != Unit::Percent
    {
        return b'b';
    }
    return b'i';
}
```

Then a second case showed up on the phone: with the keyboard open, the popup is
**fitted** to the room above the keyboard, which is smaller than the written
height. `dialog.height` is the fitted height then. So the emitter reads a
popup's laid-out frame once it has one, and the written value until then
(`rdilc/src/emit/mod.rs`, the `Ref::BoundSize` arm). The binding is also told to
re-run when that frame changes (the geometry reads in `sema`).

Nothing to rebuild by hand: an app's build script, the preview's and every test
suite's call rdilc as a library (`rdilc::build::app`), so cargo rebuilds rdilc
with the next build of any of them. The command-line rdilc (for `--emit-rust`,
`--lint`, the editor) is `cargo build -p rdilc --release`, in
`target\release\rdilc.exe`.

Run the preview again (2.3) and look at the generated line:

```rust
let dil_v = ((((((({ let dil_f = cx.tree.frame(self.n_dlg_root).h;
                     if dil_f > 0.0 { dil_f } else { cx.tree.n(self.n_dlg_root).h_off } } / c.scale) as f64)
    - self.n_dlg.read(cx).map(|k| k.implicit_header_height()).unwrap_or_default())
    - ...) * (c.scale as f64)) as f32;
```

Shoot it again (2.3): the fields now stop above the buttons, with a scroll bar.

---

## 8. Check what else the fix changes

A rdilc change can change every app. Three nets, from the cheapest:

- **The same Rust for screens it should not touch.** Keep the output of the
  screens you care about before the change, and compare after:

  ```bash
  mkdir -p target/emit-probe/before
  for s in blocks1 blocks2; do
      target/release/rdilc.exe --emit-rust target/emit-probe/before/$s.rs --native-cxx tools/screen-parity/screens/$s.dil
  done
  # ... change rdilc, cargo build -p rdilc --release, then:
  tools/rdilc-dev/same_output.sh blocks1 blocks2
  ```

- **The samples, against DIL's pictures.** `tests\samples\shots.ps1` builds each
  sample, shoots it, and compares the shot with DIL's (`-Only <name>` for one).
- **The suites** of step 11.

Open each difference and make sure it is the change you meant. That is how the
Window case was found: a resizable Window's size changed meaning, so Windows were
left out of the fix, and the comparison run again until only the intended
screens differed.

---

## 9. Write a regression test that fails without the fix

A test that passes both before and after the fix proves nothing. The test here
is a small `.dil` that mimics the app, plus a Rust test driving it with
`rdil_test::screen::Screen`. Both live in `tests/controls/`:

- `screens/dialog-size-probe.dil`: a Dialog `height: root.dlgHeight`, its
  `contentItem` a ScrollView sized from `addLibrary.height` less the title and
  buttons, holding 12 rows;
- `dialog_size_test.rs`: opens it and checks the ScrollView's height.

```rust
rdil_test!(DialogSize, scroll_view_sized_from_the_dialog_height, {
    let mut s = screen(300.0);
    let h = s.rect("#sv").h;
    // 300 less the title, the buttons and the paddings -- nowhere near the 12 rows (~670)
    // it holds.
    let want = room(&mut s, 300.0);
    verify2!(want > 50.0, format!("the dialog leaves its content some room ({want})"));
    expect2!((h - want).abs() < 0.5, format!("the ScrollView is the room the dialog leaves it (h {h}, want {want})"));
    s.frames(10);
    let again = s.rect("#sv").h;
    expect2!((again - h).abs() < 0.5, format!("and stays so (h {again})"));
});
```

A screen goes into the suite by its line in `tests/controls/build.rs`
(`SCREENS`), a test by its `[[test]]` in `Cargo.toml`. Run it:

```powershell
cargo test -p rdil-test-controls --test dialog_size_test
```

```
PASS   : DialogSize::scroll_view_sized_from_the_dialog_height()
PASS   : DialogSize::fitted_dialog_keeps_the_buttons_clear()
Totals: 2 passed, 0 failed, 0 skipped, 3ms
```

Then run the **same test without the fix**. rdilc is built with the test, so
switch the fix off in the source for one run, and put it back after. Keep the
switch as narrow as the test: `controls/common/date_picker_dialog.dil` depends on
the same rule (without it, it does not compile: *binding cycle: Label.width ->
picker.width -> Label.width*), so the switch names only the probe's dialog:

```rust
// rdilc/src/sema/elements.rs, size_as_property(), for one run only
let a = if el.kind == "Window" || el.id == "addLibrary" { None } else { find_assignment(el, side) };
```

```
FAIL!  : DialogSize::scroll_view_sized_from_the_dialog_height() ... (the ScrollView is the room the dialog leaves it (h 760.53577, want 135.9107))
FAIL!  : DialogSize::fitted_dialog_keeps_the_buttons_clear() ... (the ScrollView ends above the buttons (bottom 848.62506, buttons at 324))
```

(That is why the probe's dialog is `addLibrary` and not `dlg`: the
DatePickerDialog has a `dlg` of its own.)

DIL's first version of this test only checked "the height is between 50 and 300"
and **passed with the old compiler too**: in the small probe the wrong value
happened to land in range. So the check was made exact (the dialog's height
less its header, footer and paddings), and then it failed without the fix and
passed with it. For the keyboard case the second test gives the dialog more height
than the screen has and checks the ScrollView ends above the buttons. To show that
test depends on the frame read, the popup branch of the emitter's `Ref::BoundSize`
was switched off for one run (`if false && re.overlay ...`): the first case passed,
the second failed (`bottom 524, buttons at 324`), and it was restored.

Useful things in a test (`rdil_test::screen`):

| call | does |
|---|---|
| `Screen::<X>::with(opts)` | builds component `X` on a fake screen |
| `s.call_with(\|k, cx, c\| k.set_prop(cx, c, v))` | the component's setters |
| `s.call_with(\|k, cx, c\| k.fn_show(cx, c, &mut NoUp))` | calls a `.dil` function |
| `s.frames(n)`, `s.settle(cap)` | run frames |
| `s.advance(ms)` | run the clock forward (animations) |
| `s.rect("#id")` | an element's laid-out box, in px |
| `s.prop("#id", "name")` | an element's property, as text (lengths in dp) |
| `s.grab()`, `s.grab_of("#id")` | pixels, as a Bitmap (`--features grab`) |

[Testing](../TESTING.md) has the rest.

---

## 10. Back to the device

Rebuild and install the test copy (1.1), and walk the same steps (1.2). On the
phone this also showed the keyboard case from step 7, which the desktop
preview cannot show:

```bash
adb -s <serial> shell input tap 1200 336    # focus Name: the keyboard opens
adb -s <serial> exec-out screencap -p > rl-wiz5.png
```

Finally do the real job end to end: a read-only calibre server on the PC
(no `--enable-local-write`, no accounts: calibre serves it read-only),

```bash
"/c/Program Files/Calibre2/calibre-server.exe" --port 8080 /path/to/library
```

then Name, Address `192.0.2.10`, Next, Save, Sync: 287 books, library
page, a book's detail page. Stop the server afterwards.

---

## 11. Run the suites the change touches

Not the full sweep, only what the change can reach:

```powershell
cargo test -p rdilc                              # the compiler's own cases
cargo test -p rdil-test-controls                 # every control, with the probes of step 9
cargo test --manifest-path <app>\tests\Cargo.toml --target-dir target   # the app's suites
```

and the probes written in step 9.

---

## 12. A second example: memory, with a profiler

Earlier the same day an app (DIL) was killed on the phone about 2 s after
starting: memory went from 150 MB to 3.4 GB. That kind of bug is found
differently.

**Watch it grow.** Sample memory as it starts:

```bash
A="adb -s <serial>"; P=org.example.app
$A shell am force-stop $P
$A shell monkey -p $P -c android.intent.category.LAUNCHER 1
for i in $(seq 1 12); do sleep 0.5; pid=$($A shell pidof $P); [ -z "$pid" ] && break
  $A shell "grep VmRSS /proc/$pid/status"; done
$A logcat -d | grep "lowmemorykiller: Kill '$P'"      # who killed it, and how big it was
```

**Profile it.** A release APK can't be profiled. Build a debuggable one; it
installs over the release one and keeps the app's data:

```powershell
.\build.ps1 -Project <app> -Debug
adb -s <serial> install -r out\<app>-debug.apk
```

Start the app, and while memory climbs record 4 s of CPU samples with call
stacks. rdil's Android build does not keep frame pointers, so ask simpleperf to
unwind from DWARF:

```bash
adb -s <serial> shell "simpleperf record --app org.example.app --call-graph dwarf --duration 4 -f 1000 -o /data/local/tmp/pr.data"
MSYS_NO_PATHCONV=1 adb -s <serial> pull /data/local/tmp/pr.data build/phone/pr.data
```

(`MSYS_NO_PATHCONV=1` stops Git Bash rewriting `/data/...` into a Windows
path.)

Symbolize on the PC with the NDK's simpleperf. It wants the library at the
same path it had on the phone (the report's warning prints it), so copy the
unstripped `libmain.so` from `out\<app>-debug-symbols\` there:

```bash
cd build/phone
D="symfs/data/app/<the path in the warning>/lib/arm64"; mkdir -p "$D"
cp ../../out/<app>-debug-symbols/arm64-v8a/libmain.so "$D/"
SP="$LOCALAPPDATA/Android/Sdk/ndk/27.0.12077973/simpleperf/bin/windows/x86_64/simpleperf.exe"
"$SP" report -i pr.data --symfs symfs --sort tid,comm                 # which thread is busy
"$SP" report -i pr.data --symfs symfs --tids <tid> --sort symbol --children --percent-limit 3
```

In DIL the answer was on one line: 99 % of the UI thread in the paint cache's
`note_watch_list`, inside a vector insert. Each paint-cache recording copied its
list of watched items into **every** recording still open around it, and those had
noted each item themselves as well: twice per level of nesting, 2^depth entries.
The fix: note only into the innermost recording and hand the list outwards when it
ends. rdil-ui's `paint.rs` does the same (`note_watch`, `note_watch_list`), and has
a second guard DIL did not: a recording is not made in the frame a recording under
it was, so recordings grow one level a frame. The regression test
(`tests/controls/screens/watch-probe.dil` + `paint_watch_test.rs`) nests 16 cached
containers over one TextInput and checks `paint_cache_counters().watch_max`: 32768
with DIL's old code, 1 with the fix. (In rdil the second guard alone keeps it at
1, so that case guards the outcome rather than the one change.)

---

## 13. Cheat sheet

| I want to... | command |
|---|---|
| install a test copy | `.\build.ps1 -Project <app> -Variant <v> -Install -Serial <serial>` |
| install an app | `.\build.ps1 -Project <app> -Install -Serial <serial>` |
| a Windows build | `.\build.ps1 -Project <app> -Platform windows` |
| a debuggable APK | `.\build.ps1 -Project <app> -Debug` (symbols in `out\<app>-debug-symbols\`) |
| tap / type on the phone | `adb shell input tap X Y` / `input text "..."` |
| phone screenshot | `adb exec-out screencap -p > shot.png` |
| phone memory | `adb shell "grep VmRSS /proc/<pid>/status"` |
| build and run the preview | `.\tools\preview.ps1 -App <app>` |
| list components, devices | `.\tools\preview.ps1 -App <app> --list` |
| reproduce in the preview | `... Main --device 1 --landscape --tap x,y --wait ms --frames n --shot f.bmp` |
| element boxes | `-Accessibility ... --dump-a11y boxes.txt` (add `Accessible.role/name` to see one) |
| rule out the cache | `... --no-paint-cache` / `--check-paint` / `--check-layout` |
| generated Rust | `Get-ChildItem target -Recurse -Filter <file>.rs`, or `rdilc --emit-rust out.rs <file>.dil` |
| rebuild rdilc | nothing: the next build rebuilds it; the CLI is `cargo build -p rdilc --release` |
| what a rdilc change changes | `tools/rdilc-dev/same_output.sh <screens>`, `tests\samples\shots.ps1` |
| a regression test | a screen in `tests/controls/screens` + a `*_test.rs`; `cargo test -p rdil-test-controls --test <name>` |
| the same test, without the fix | switch the fix off in rdilc's source for one run, then restore it |
| CPU profile on the phone | `simpleperf record --app <id> --call-graph dwarf ...` (debuggable APK) |
