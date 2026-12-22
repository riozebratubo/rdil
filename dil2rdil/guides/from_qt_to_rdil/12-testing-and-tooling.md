# 12. Testing and tooling

## `rdil-test` — QtTest and Qt Quick Test in one

`rdil-test` is a crate an app's tests depend on and the app itself never links. It
mirrors the two Qt frameworks you know.

### Plain Rust tests (QtTest / GoogleTest)

```rust
use rdil_test::{compare, rdil_test, rdil_test_main, verify};

rdil_test!(Json, parses_int64, {
    let v = rdil_json::parse("42").unwrap();
    verify!(v.is_int());
    compare!(v.to_int(0), 42);          // fails the test and stops it
});

rdil_test_main!();
```

| QtTest | `rdil-test` |
| --- | --- |
| `QVERIFY`, `QCOMPARE` (return on failure) | `verify!`, `compare!` (stop the test) |
| (none / `QVERIFY2`) | `expect!`, `expect_compare!` (report and carry on); `verify2!` |
| `QTEST_MAIN`, `void testFoo()` slots | `rdil_test!(Suite, name, { .. })`, `rdil_test_main!()` |
| `initTestCase()` / `init()` | a fixture: `impl rdil_test::Fixture for F`, `rdil_test_f!(F, name, \|f\| { .. })` |
| data-driven `_data()` functions | `rdil_test_rows!`, and rows in a `TestCase` |
| `QBENCHMARK` | `rdil_bench!` |
| `QSignalSpy` | `SignalSpy { target: c; signalName: "bumped" }` in a `TestCase` (`count`, `signalArguments`, `wait(ms)` on the virtual clock) |
| `qFuzzyCompare` | `fuzzyCompare(a, b, delta)`; `ignoreWarning(...)` too, inside a `TestCase` |

A test program is a Cargo test target with `harness = false`. `compare!` prints a failing
value through `rdil_test::show::Show` (numbers, strings, `Vec`s, `Color`, `Rect`, ...);
implement it for your own type.

### Driving a screen headless (Qt Quick Test's `TestCase`, from Rust)

With `rdil-test`'s `screen` feature:

```rust
use rdil_test::screen::{Screen, ScreenOptions};

rdil_test!(Counter, tap_increments, {
    let opts = ScreenOptions { width: 400.0, height: 800.0, ..Default::default() };
    let mut s: Screen<counter::Counter> = Screen::with(opts);
    s.settle(2000);                 // frames until nothing moves
    s.tap("#incButton");            // rdilc's id table
    s.advance(300);                 // a virtual clock, in ms
    compare!(s.count(), 1);         // the generated component, typed
});
```

- Selectors: `#id`, `role:`, `name:`, `text:`, and by type + property
  (`Button{text='OK'}`) or combinators (`#list > Label:nth(3)`). Actions: `tap`,
  `swipe`, `key`, `type_text`, `back` — delivered exactly as rdil's input delivers a
  real touch. Inside a `TestCase`, typed element handles are targets too
  (`tap(c.incButton)`), and Qt Quick Test's names (`mouseClick`, `keyPress`,
  `touchEvent`, `keySequence`) work.
- The full app-author guide is [`docs/TESTING.md`](../../../docs/TESTING.md).
- `grab()` renders the screen offscreen (the `grab` feature of `rdil-test`) and compares
  it with a stored PNG:

```rust
verify!(s.grab().matches("golden/counter_1.png", Default::default()));
```

A mismatch writes `<name>.actual.png` and `<name>.diff.png` beside the golden and
names them. The runner's `-update-goldens` rewrites goldens for a change that is
meant to change the picture — review the new file like any other diff.

### In rdil: `TestCase`

Qt Quick Test's `TestCase` has a direct counterpart:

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

`verify`, `compare`, `tryCompare`, `wait`, `skip`, `fail` and the actions (`tap`,
`swipe`, `keyClick`, `type`, `back`, by selector string) are ordinary names built
into the `TestCase` component. `init()`/`cleanup()` run around each `test_*`;
`initTestCase()`/`cleanupTestCase()` once per file, on the **one instance a
TestCase keeps for its life** (Qt Quick Test's own rule, not a fresh fixture per
test). `rows` replaces `_data()` functions.

## Building and running

A test crate beside the app (`<app>/tests/Cargo.toml`) depends on the app's modules,
`rdil-test`, and builds the screens it tests with `rdilc` in its own `build.rs`:

```toml
[[test]]
name = "counter_test"
path = "counter_test.rs"
harness = false
```

```rust
// build.rs: the screens under test and the TestCase files
fn main() {
    rdilc::build::app(&["../counter.dil", "counter.test.dil"], &rdilc::build::Options {
        hooks: true, // what a TestCase and a Screen reach into
        ..Default::default()
    });
}
```

- `cargo test --manifest-path <app>/tests/Cargo.toml` runs them; so does
  `.\tests\rdil-test.ps1`, which finds every `harness = false` test program in the
  workspace, builds them in one cargo build, runs each, and prints one summary table.
- **On the phone:** a suite with no JNI and no `grab()` is a plain program:
  `.\tests\rdil-test-device.ps1 -Package <crate> -Tests counter_test` cross-builds
  for arm64 (and 32-bit ARM), pushes to `/data/local/tmp`, runs via `adb shell` (no
  install). A suite needing JNI (`rdil_bt`, the Android net backend, IME, FileProvider)
  or a GL surface (`grab()`) runs in an APK whose screen is the runner
  (`-Apk <folder>`; `tests\android-device` is one).
- Known gaps: running a `TestCase` visibly inside the preview window is planned,
  not built (a suite runs headless today).
- `-repeat` / `-shuffle` work for most suites; a few have disclosed limits
  (global state such as the image cache).

The samples `testingguide`, `btguide`, `habits` and `animationguide` have suites to copy.

## The desktop preview as a development tool

(See chapter 2 for the basics.)

| Task | How |
| --- | --- |
| run a screen | `.\tools\preview.ps1 -App samples\notes` |
| pick a component / list | `--list`, then the component's name |
| a device preset, orientation, zoom | `--device 1 --landscape --zoom 0.4` |
| dark, font scale | `--dark`, `--font-scale 1.3` |
| keep `persist` values | `--settings file` |
| screenshot | `--shot out.bmp` (and `--shot-delay secs`) |
| scripted input | `--tap x,y`, `--swipe x1,y1,x2,y2,ms`, `--key`, `--wheel` |
| inspector dump | `--dump-inspect` |
| no panel (see just the screen) | `--no-panel` |
| hot reload | save the `.dil` |
| arrange a screen by hand | `--edit-layout` |

Coordinates for `--tap` are **true device pixels** — larger than the `--shot`
bitmap; divide by the zoom.

Hot reload keeps every settable property (by name and type; enums by name,
structs field by field) and each `ScrollView`'s offset (if it has an `id`).
Derived properties are recomputed. Compile errors show over the last good screen.

Traps noted in practice:

- A tap right after a `StackView` push can be lost during the slide; put a
  `--swipe` spacer before it.
- The phone dozes quickly on some devices — wake it (`KEYCODE_WAKEUP`) before
  `adb` taps and screenshots.
- Some phone ROMs (MIUI) restrict installs; `adb install -r out\<app>.apk` may
  work where `build.ps1 -Install` doesn't.

## Compiler diagnostics

`rdilc` reports with `file:line:col`, uses **did-you-mean** for names, and checks:
binding cycles, anchor cycles, layout-pass counts, types, `reads()` correctness,
duplicate assignments, reserved names, and unsupported SVG constructs. Warnings for
ignored properties (e.g. `width` overridden by anchors). An imported file's errors are
reported with the real file's line/column. Rust errors in native code point at the
`.dil` line too.

Handy flags: `--check` (no output, just the diagnostics), `--emit-rust file` (see the
generated Rust), `--format`, `--lint`, `--lsp`, `--compile-catalog`, `--requests`,
`--queries`, `--dump-req`, `--dump-qry`.

## Size and cost

Release builds are optimised for size, with `panic = "abort"` (a panic's message only
with the `panic_messages` feature) and link-time optimisation. `tools\size-report.ps1`
breaks the bill down by crate and module; [SIZES.md](../../../docs/SIZES.md) has the numbers. Each
module (`sql`, `pdfium`, net, JSON) is opt-in.

## Versioning

rdil's version is the crates' version (`1.x`), and the installed versions sit side by
side under the rdil-install home. See "Versions and the generated API" in the
reference for what a program may rely on from one rdil to the next.
