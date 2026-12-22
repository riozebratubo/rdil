# 27. Testing: rdil-test

**Module:** `rdil-test` — a test framework for your Rust, your screens and
their pictures, in the spirit of the usual test frameworks. Tests run on your computer, with no
phone and no window. **Switch it on:** a test crate beside the app (below).

Tests are small programs that check your app still does what it should. You
run them after every change; when one fails, you know at once what broke.

## Three kinds of test

| | checks | written in |
| --- | --- | --- |
| a plain test | Rust logic: a parser, a calculation | Rust |
| a screen test | a screen: tap this, then that text should say 1 | Rust |
| a `TestCase` | the same, from inside rdil | `.dil` |

## A plain test

```rust
#[path = "../prices.rs"]   // the app's own file, compiled again for the test
mod prices;
use prices::with_tax;
use rdil_test::{compare, rdil_test, verify};

rdil_test!(Prices, adds_tax, {
    compare!(with_tax(100, 23), 123);      // stops the test if it differs
    verify!(with_tax(0, 23) == 0);         // stops the test if false
});
```

`COMPARE(actual, expected)` and `VERIFY(condition)` stop the test on failure
and print what they saw. `EXPECT` and `EXPECT_COMPARE` report and carry on.

## A screen test

Take the counter from [the first guide](01-your-first-app.md). The test
builds the screen without a window, taps the button, and checks the count:

```rust
use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, rdil_test};

rdil_test!(Hello, tap_counts, {
    let opts = ScreenOptions { width: 400.0, height: 800.0, ..ScreenOptions::default() }; // dp
    let mut s: Screen<hello::Hello> = Screen::with(opts);
    s.settle(2000);                        // let it finish laying out

    s.tap("text:'Press me'");              // find by the text it shows
    s.advance(300);                        // ms
    compare!(s.taps(), 1);                 // read the screen's own property
});
```

- Find things with `#id`, `text:...`, `role:...` or a type name such as
  `Button`.
- `tap`, `swipe`, `type`, `key` and `back` act as a person would.
- Time is **virtual**: `advance(300ms)` runs 300 ms of animations and timers
  instantly.

## A picture test (golden)

```rust
let pictures = rdil_test::grab::MatchOptions { tolerance: 0.02, max_px: 0 };
verify!(s.grab().matches("golden/hello_1.png", pictures));
```

(a picture test needs rdil-test's `grab` feature: the frame is drawn through OpenGL)

draws the screen and compares it to a saved picture. When a change *should*
change the picture, run the tests with `-update-goldens` and look at the new
picture before committing it.

## A test in rdil

```dil
CounterTest : TestCase {
    property int count: 0

    function test_increment() {
        count = count + 1
        compare(count, 1)
    }
}
```

Every function whose name starts with `test_` is a test. Name its file in the tests' `build.rs`
beside the screen it tests (`&["../hello.dil", "counter.test.dil"]`): rdilc registers its
tests with the test program.

## Building and running

A `tests` folder next to your app, a crate of its own:

```toml
# tests/Cargo.toml
[package]
name = "hello-tests"
version = "0.0.0"
edition = "2024"
publish = false

[workspace]

[dependencies]
rdil-ui = "1"
rdil-core = "1"
rdil-render = "1"
rdil-test = { version = "1", features = ["screen"] }

[build-dependencies]
rdilc = "1"

[[test]]
name = "hello_test"
path = "hello_test.rs"
harness = false
```

```rust
// tests/build.rs: the screen under test, compiled with reflection so a test finds its
// elements and reads its properties
fn main() {
    rdilc::build::app(&["../hello.dil"], &rdilc::build::Options { hooks: true, ..Default::default() });
}
```

```rust
// tests/hello_test.rs, first and last lines
include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));   // the screen, as module hello

// ... the tests above ...

rdil_test::rdil_test_main!();
```

Run it with `cargo test --manifest-path tests\Cargo.toml` (in this repository, add
`--target-dir target` to share the build). `.\tests\rdil-test.ps1` runs rdil's own suites.

## Going further

- [Testing guide](../TESTING.md) — the whole story: selectors, goldens,
  scripting the preview, device runs, CI
- [Testing reference](../REFERENCE.md#testing)

## Next

[28. Debugging](28-debugging.md)
