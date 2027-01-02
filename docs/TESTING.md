# Testing a rdil app

This guide takes one small app and grows its tests step by step: a first
assertion on a Rust function, then fakes for what the app talks to, the
database, the screen driven like a finger would drive it, picture checks,
tests written in rdil itself, scripted runs of the desktop preview, the phone,
and CI. Each step adds one idea and builds on the one before, so it reads
best in order; the [cheat sheet](#cheat-sheet) at the end is for later.

Everything here is real: the app is `samples/testingguide`, its tests are
`samples/testingguide/tests`, and every snippet below comes from those files,
which build and pass (59 tests, five executables, also shuffled and repeated).
This guide goes into how to test a rdil app.

The framework itself is specified in the reference,
[`REFERENCE.md` → Testing](REFERENCE.md#testing), and its headers under
`rdil-test` are commented in full. When this guide and `rdil-test` disagree,
the code wins, so please fix the guide.

---

## Contents

0. [The app under test](#0-the-app-under-test)
1. [A first test](#1-a-first-test)
2. [More checks: rows, fixtures, messages, benchmarks](#2-more-checks-rows-fixtures-messages-benchmarks)
3. [Things the app talks to: fakes and waiting](#3-things-the-app-talks-to-fakes-and-waiting)
4. [The database](#4-the-database)
5. [The screen, driven headless](#5-the-screen-driven-headless)
6. [Pictures: golden screenshots](#6-pictures-golden-screenshots)
7. [Tests written in rdil: `TestCase`](#7-tests-written-in-rdil-testcase)
8. [Routes, requests and other declared files](#8-routes-requests-and-other-declared-files)
9. [Scripting the desktop preview](#9-scripting-the-desktop-preview)
10. [Running everything](#10-running-everything)
11. [On the phone](#11-on-the-phone)
12. [CI](#12-ci)
13. [When a test fails](#13-when-a-test-fails)
14. [Cheat sheet](#cheat-sheet)

---

## 0. The app under test

**Splitter** splits a bill. You type the amount, pick how many people pay and
the tip, and it shows what each person owes; **Save** stores the bill in a
SQLite database.

| empty | filled in (10.00, 3 people, 15 %) | dark |
| --- | --- | --- |
| ![Splitter, empty](images/testing/splitter_empty.png) | ![Splitter, filled in](images/testing/splitter_filled.png) | ![Splitter, dark](images/testing/splitter_dark.png) |

(These three pictures are the suite's own goldens from step 6. The tests
make them headless, with no window and no phone.)

```
samples/testingguide/
├── Cargo.toml            the app, as any rdil app
├── build.rs              splitter.dil and bills.qry, compiled by rdilc
├── main.rs               where the database goes, then app.run::<Splitter>()
├── splitter.dil          the screen
├── bills.qry             every SQL statement the app runs
├── split.rs              the arithmetic: parse, compute, format
├── rates.rs              currency conversion through a trait (step 3)
├── app.rs                the saved bills: opens the database, runs bills.qry
└── tests/
    ├── Cargo.toml        the tests: a crate of its own, a program per suite
    ├── build.rs          the screen (with hooks) and bills.qry, as the app has them
    ├── lib.rs            the app's modules again, for the test programs
    ├── split_test.rs     steps 1–2
    ├── rates_test.rs     step 3
    ├── history_test.rs   step 4
    ├── screen_test.rs    steps 5–6
    ├── splitter.test.dil step 7 (splitter_dil_test.rs runs it)
    └── golden/           the pictures step 6 compares with
```

The way the app is cut up is what makes it testable, so it's worth a look
before any test. The screen holds no arithmetic of its own: it calls Rust for
the share and for saving.

```dil fragment
// splitter.dil (abridged)
Splitter : Item {
    id: app

    property string amount: ""
    property int    people: 2
    property int    tip:    10
    property int    saved:  0
    property string status: ""

    // What each person pays, or "" while the amount is not one.
    property string share: app.shareText(app.amount, app.people, app.tip)

    signal billSaved(count: int)

    function shareText(amount: string, people: int, tip: int) -> string reads() native {
        return crate::split::share_text(&amount, people, tip);
    }

    function openDatabase() native {
        if !crate::app::ensure_open() {
            self.set_status(crate::app::last_error());
        } else {
            self.set_saved(crate::app::bill_count());
        }
    }

    function saveBill() native {
        let n = crate::app::save_bill(self.amount(), self.people(), self.tip());
        if n < 0 {
            self.set_status(crate::app::last_error());
            return;
        }
        self.set_status(String::new());
        self.set_saved(n);
        self.emit_bill_saved(n);
    }

    Component.onCompleted: { app.openDatabase() }

    ApplicationWindow {
        ...
            TextField { id: amountField; placeholderText: dTr("Bill amount"); text <=> app.amount }
            SpinBox   { id: peopleBox; from: 1; to: 20; value <=> app.people }
            SpinBox   { id: tipBox; from: 0; to: 30; stepSize: 5; value <=> app.tip }
            Label     { id: shareLabel; text: app.share == "" ? dTr("Enter the bill") : app.share }
            Button    { id: saveButton; text: dTr("Save"); enabled: app.share != ""
                        onClicked: { app.saveBill() } }
            Label     { id: savedLabel; text: app.saved == 0 ? "" : dTr("%1 bill(s) saved").arg(app.saved) }
            Label     { id: statusLabel; text: app.status }
        ...
    }
}
```

That split gives three layers, and each one has its own kind of test:

| layer | what's in it | how it's tested | step |
| --- | --- | --- | --- |
| plain Rust (`split`, `rates`) | rules, arithmetic, protocols | `rdil_test!`, no rdil runtime at all | 1–3 |
| storage (`app`, `bills.qry`) | what's saved and read back | `rdil_test!` on `:memory:` | 4 |
| the screen (`splitter.dil`) | what the user sees and does | `Screen<Splitter>` from Rust, or a `TestCase` in rdil | 5–7 |

Most of the tests go in the first row. They're the fastest (the 27 in
`split_test` run in about 0.2 s), they don't break when the layout changes,
and when one fails it points at one function. Test the screen for what only
the screen does: the bindings, the two-way links, what's enabled when, what a
tap does. Use pictures for what only pixels show.

> **The rule this comes from.** In rdil, a binding can only call a native
> function that declares what it `reads(...)`, and that function cannot write.
> Moving logic into a Rust function the screen calls is therefore the normal
> rdil style, not just something you do for tests. Write it that way from the
> start and the tests follow.

---

## 1. A first test

### The test project

Tests are a **separate crate** next to the app (`tests/`, a workspace of its own). They're
never part of the APK; an app links none of `rdil-test`.

```toml
# samples/testingguide/tests/Cargo.toml (abridged)
[package]
name = "testingguide-tests"
version = "0.0.0"
edition = "2024"
publish = false

[workspace]

[lib]
path = "lib.rs"

[dependencies]
rdil-ui = "1"
rdil-core = "1"
rdil-sql = "1"
rdil-test = { version = "1", features = ["screen"] }

[build-dependencies]
rdilc = "1"

[[test]]
name = "split_test"
path = "split_test.rs"
harness = false
```

```rust
// tests/lib.rs: the app's own modules, compiled again for the tests
#[path = "../split.rs"]
pub mod split;
```

Each `[[test]]` with `harness = false` is one program: rdil-test is its runner, and
`rdil_test_main!()` (or `rdil_test::main()`) is its `main`. A test of plain Rust depends on
`rdil-test` alone (its `screen` feature brings the UI runtime, `grab` the renderer for
pictures). Cargo runs each with the **test crate's folder** as its working directory, and
`env!("CARGO_MANIFEST_DIR")` names it; step 6 depends on that.

What the test crate's `build.rs` passes to `rdilc::build::app`:

| `Options` | what for |
| --- | --- |
| the files | `.dil` files: screens to drive (step 5) and `TestCase` files (step 7) |
| `hooks: true` | the tables a `Screen` finds elements and spies on signals through |
| `style` | as the app's (`material` by default) |
| `accessibility: true` | keep `Accessible.*`, for `role:` and `name:` selectors |
| `queries`, `requests` | the app's `.qry` / `.req` files (step 4) |
| `routes`, `links` | a `.nav` file and its link prefixes (step 8) |
| `out_sub` | a second compile beside the first (the TestCase program, step 7) |

### The test

```rust
// tests/split_test.rs
use rdil_test::{compare, rdil_test, rdil_test_main};
use testingguide_tests::split::{self, Bill};

rdil_test!(Split, even_split, {
    let s = split::compute(&Bill { cents: 1200, people: 2, tip_percent: 10 }); // 12.00, two people, 10 %
    compare!(s.tip_cents, 120);
    compare!(s.total_cents, 1320);
    compare!(s.shares.len(), 2);
    compare!(s.shares[0], 660);
    compare!(s.shares[1], 660);
});

rdil_test_main!();
```

`rdil_test!(Suite, name, { .. })` registers a test; there's no list to keep. `compare!`
prints both values when they differ and stops the test.

### Building and running it

```powershell
cargo test --manifest-path samples/testingguide/tests/Cargo.toml --target-dir target --test split_test
```

…or, for every suite of rdil's workspace at once (or some), `tests/rdil-test.ps1`
([step 10](#10-running-everything)), which runs the test crates rdil's workspace holds.

Each executable is a complete runner, so you can run it directly as well:

```text
> build\testingguide-tests\Release\split_test.exe Split/even_split
********* Start testing of split_test *********
Config: Using DIL Test 1.0
PASS   : Split::even_split()
Totals: 1 passed, 0 failed, 0 skipped, 0ms
********* Finished testing of split_test *********
```

The arguments are filters (globs) and options; `-help` lists them all:

| | |
| --- | --- |
| `Suite/name`, `Suite/*`, `name` | run what matches; `Suite/name:tag` runs one data row; `-Suite/name` excludes |
| `-functions`, `-datatags` | list the tests (with their rows) instead of running them |
| `-silent`, `-v1`, `-v2` | failures only; also each test's start; also every passing check |
| `-o file,format` | results to a file (`-` is stdout) as `txt`, `junit`, `tap` or `json`; repeat for several |
| `-repeat n`, `-shuffle`, `-seed n` | run n times; in random order; in that order again |
| `-maxwarnings n` | how many log lines to print (2000; 0 for no limit) |
| `-update-goldens` | write picture checks' grabs as the new goldens (step 6) |
| `-layout-check` | check every incremental layout pass against a full one (step 13) |
| `-iterations`, `-median`, `-minimumtotal` | benchmark tuning (step 2) |

The exit code is the number of failed tests (127 at most), so a script or CI
only has to look at it.

---

## 2. More checks: rows, fixtures, messages, benchmarks

### Stop, or carry on

```rust
rdil_test!(Split, uneven_split_hands_out_the_odd_cents, {
    let s = split::compute(&Bill { cents: 1000, people: 3, tip_percent: 10 }); // 11.00 between three
    compare!(s.total_cents, 1100);
    // A Vec compares element by element, and prints whole when it fails.
    compare!(s.shares, vec![367i64, 367, 366]);
});

rdil_test!(Split, shares_always_add_up, {
    for people in 1..=12 {
        for tip in (0..=30).step_by(5) {
            let s = split::compute(&Bill { cents: 9999, people, tip_percent: tip });
            let sum: i64 = s.shares.iter().sum();
            // expect_ carries on, so one run reports every combination that is off.
            expect_compare!(sum, s.total_cents);
            expect_le!(s.shares[0] - s.shares[s.shares.len() - 1], 1);
        }
    }
});
```

| stops the test (`return`) | reports and carries on |
| --- | --- |
| `verify!(cond)`, `verify2!(cond, msg)` | `expect!(cond)`, `expect2!(cond, msg)` |
| `compare!(actual, expected)` | `expect_compare!(actual, expected)` |
| `compare_near!(a, b, eps)` | `expect_near!(a, b, eps)` |
| `compare_lt!/le!/gt!/ge!/ne!(a, b)` | `expect_lt!/le!/gt!/ge!/ne!(a, b)` |
| `try_verify!(cond)`, `try_compare!(a, b)` (step 3) | |
| `skip!(why)`, `fail!(msg)` | `expect_fail!(row, why)`: the next check is a known failure |
| | `expect_log!(level, regex)`, `expect_log_text!(level, text)`: a log line must come |

The stopping checks `return`, so they work in the test's body (a closure returning `()`).
A helper that checks something can be followed by `if rdil_test::failed() { return; }`.

`COMPARE` compares what it's given sensibly: strings by content (a
`const char*` against a `std::string` too), integers across signedness,
floating point **fuzzily** (as is usual), and containers element
by element. That's why `COMPARE(s.shares.size(), 2u)` and
`COMPARE(split::format_cents(x), "12.00")` need no casts.

### Data rows

The same test over a table of inputs: each row is a braced initialiser of a
struct with a `tag`, and the body sees it as `row`.

```rust
struct ParseRow {
    tag: &'static str,
    text: &'static str,
    ok: bool,
    cents: i64,
}

const fn p(tag: &'static str, text: &'static str, ok: bool, cents: i64) -> ParseRow {
    ParseRow { tag, text, ok, cents }
}

rdil_test_rows!(
    Split,
    parse_amount,
    ParseRow,
    [
        p("whole", "12", true, 1200),
        p("one decimal", "12.5", true, 1250),
        p("two decimals", "12.50", true, 1250),
        p("comma", "12,50", true, 1250),
        p("spaces", "  7.05 ", true, 705),
        p("cents only", ".99", true, 99),
        p("empty", "", false, 0),
        p("blank", "   ", false, 0),
        p("three decimals", "1.234", false, 0),
        p("two separators", "1.2.3", false, 0),
        p("negative", "-5", false, 0),
        p("letters", "12abc", false, 0),
        p("separator only", ".", false, 0),
    ],
    |row| {
        let mut cents = -1i64;
        compare!(split::parse_amount(row.text, &mut cents), row.ok);
        if row.ok {
            compare!(cents, row.cents);
        }
    }
);
```

Each row is reported and filtered on its own (`split_test "Split/parse_amount:comma"`),
and `-datatags` lists them:

```text
Split/parse_amount:whole
Split/parse_amount:one decimal
Split/parse_amount:two decimals
Split/parse_amount:comma
```

### Fixtures

When several tests start from the same state, implement `rdil_test::Fixture` for a
`Default` type. `init()` runs before each test and `cleanup()` after it, even after a
failure; `init_suite()`/`cleanup_suite()` run once around the whole group.

```rust
/// State every test of a group starts from; init() runs before each test and cleanup()
/// after it, even after a failure.
#[derive(Default)]
struct BigBill {
    bill: Bill,
}

impl Fixture for BigBill {
    fn init(&mut self) {
        self.bill = Bill { cents: 123456, people: 7, tip_percent: 15 };
    }
}

rdil_test_f!(BigBill, tip_rounds_half_up, |f| {
    // 1234.56 * 15 % = 185.184 -> 185.18
    compare!(split::compute(&f.bill).tip_cents, 18518);
});
```

A check that fails inside `init()` skips the body: the test is reported as
failed and `cleanup()` still runs. Step 4 relies on that to stop on a database
that didn't open. Plain `rdil_test!`s can get the same hooks with
`rdil_suite_hooks!(Suite, init_suite, cleanup_suite, init, cleanup)`.

### Saying what a value was

A failing check prints its values through `rdil_test::show::Show`. It already handles
numbers, strings, `Option`s, tuples, `Vec`s, `Color`, `Rect`, and anything `Debug`. For a
type of your own, implement `Show`, or format it yourself in the message, as here:

```rust
/// What a failing compare! prints for a Split (DIL's dil_show): rdil-test's `Show`.
fn show(s: &Split) -> String {
    format!("Split{{tip {}, total {}, shares {:?}}}", split::format_cents(s.tip_cents), split::format_cents(s.total_cents), s.shares)
}

rdil_test!(Split, a_message_that_says_what_it_was, {
    let s = split::compute(&Bill { cents: 999, people: 2, tip_percent: 0 });
    verify2!(s.shares[0] - s.shares[s.shares.len() - 1] <= 1, format!("uneven: {}", show(&s)));
    compare!(show(&s), "Split{tip 0.00, total 9.99, shares [500, 499]}".to_string());
});
```

A real failure (this one is from step 7, before its expectation was fixed)
reads:

```text
FAIL!  : SplitterTest::test_typing() Compared values are not the same
   Actual   (sp.share)                : "5.50 for 1, 5.49 for 1"
   Expected ("5.49 for 1, 5.48 for 1"): "5.49 for 1, 5.48 for 1"
   Loc: [splitter.test.dil(62)]
```

### Benchmarks

`rdil_bench!` is a test whose `bench_loop!` body is repeated until the
timing is stable:

```rust
rdil_bench!(Split, compute_many, {
    let mut sink = 0i64;
    bench_loop!({
        for i in 1..=100i64 {
            sink += split::compute(&Bill { cents: 1000 + i, people: (i % 9 + 1) as i32, tip_percent: 10 }).total_cents;
        }
    });
    verify!(sink > 0);
});
```

```text
RESULT : Split::compute_many():
     6517 ns per iteration (total: 23,499,600 ns, iterations: 3,606, samples: 5)
PASS   : Split::compute_many()
```

A benchmark passes unless one of its checks fails; it's there to give you a
number to compare, not to set a limit.

---

## 3. Things the app talks to: fakes and waiting

Sooner or later the code you test waits on something: a server, a
Bluetooth device, a worker thread. There are two things to get right: how
to **replace** the something, and how to **wait** for its answer.

### Put an interface where the outside world is

Splitter converts a total into another currency. The `Converter` holds the
logic worth testing (a cache, error text, rounding), and the server is
behind an interface of the app's own:

```rust
// rates.rs
pub trait Source {
    /// Asks for how many units of `code` one unit of the bill's currency buys. `done` is
    /// called later, on the frame thread, exactly once.
    fn fetch(&mut self, cx: &mut Cx, code: &str, done: Box<dyn FnOnce(&mut Cx, bool, f64)>);
}

#[derive(Default)]
struct State {
    cache: BTreeMap<String, f64>,
    busy: bool,
    fetches: i32,
    text: String,
}

pub struct Converter {
    source: Rc<RefCell<dyn Source>>,
    state: Rc<RefCell<State>>,
    /// "12.34 EUR" or an error text, once a conversion is done
    pub on_done: Rc<RefCell<Signal<Cx, String>>>,
}
```

In the app, `Source` would be a few lines over a `.req` request. In the test
it's a fake that answers later, the way a server does, through `rdil_core::timer::after`:

```rust
// tests/rates_test.rs
/// The fake: a table of rates, an answer after `delay_ms`, and a record of what it was
/// asked. Nothing here knows about HTTP.
struct FakeSource {
    table: BTreeMap<String, f64>,
    delay_ms: f64,
    asked: Vec<String>,
}

impl Default for FakeSource {
    fn default() -> FakeSource {
        FakeSource { table: [("EUR".to_string(), 0.9), ("JPY".to_string(), 150.0)].into(), delay_ms: 20.0, asked: Vec::new() }
    }
}

impl Source for FakeSource {
    fn fetch(&mut self, cx: &mut Cx, code: &str, done: Box<dyn FnOnce(&mut Cx, bool, f64)>) {
        self.asked.push(code.to_string());
        let rate = self.table.get(code).copied();
        let mut done = Some(done);
        rdil_core::timer::after(cx, self.delay_ms, move |cx| {
            if let Some(d) = done.take() {
                d(cx, rate.is_some(), rate.unwrap_or(0.0));
            }
        });
    }
}
```

It's the same pattern as an app's tests, which put a fake `ApiClient` in
front of the online service and a fake `sendLineWithAck` in front of the
device. A fake
written this way does more than avoid the network. It can fail on purpose,
answer slowly, and record what it was asked; the server can't do any of that
on demand.

### Waiting: `TRY_COMPARE` and `wait_until`

```rust
rdil_test!(Rates, converts_once_the_answer_arrives, {
    start();
    let (source, conv) = converter();
    with_cx(|cx| conv.convert(cx, 1000, "EUR"));

    verify!(conv.busy()); // asked, not answered: the answer is 20 ms away
    compare!(conv.text(), String::new());
    try_compare!(conv.text(), "9.00 EUR".to_string()); // pumps the timers until it holds (5 s cap)
    verify!(!conv.busy());
    compare!(source.borrow().asked, vec!["EUR".to_string()]);
});

rdil_test!(Rates, a_second_conversion_uses_the_cache, {
    start();
    let (_source, conv) = converter();
    with_cx(|cx| conv.convert(cx, 1000, "JPY"));
    verify!(rdil_test::wait_until(|| !conv.busy(), 1000));
    with_cx(|cx| conv.convert(cx, 200, "JPY"));
    compare!(conv.text(), "300.00 JPY".to_string()); // at once: no fetch, no wait
    compare!(conv.fetches(), 1);
});
```

The test's loop is the one it sets with `rdil_test::set_pump(Some(pump))`: a function that
turns the context's loop once -- posted work, the frame tasks (`rdil_net` completions among
them) and the timers that are due. rdil's timers are a context's, so the test keeps one
context (`Cx::manual()`) and its pump moves that context's clock on (virtual time):

| | |
| --- | --- |
| `pump()` (the test's own) | one turn |
| `rdil_test::wait_until(cond, ms)` | turns until `cond()` or the time is up; returns which |
| `try_verify!(cond)`, `try_compare!(a, b)` | `wait_until`, then the plain check (5 s) |
| `rdil_test::host_loop::wait_until(cx, cond, ms)` | the same over a context a host runs (real time) |

Don't use `std::thread::sleep` in a test: nothing gets pumped while it sleeps, so the
answer never comes and the test fails late and for the wrong reason.

### Spying on a Rust signal

`rdil_test::Spy` is a signal spy for Rust. It connects to an `rdil_core::signal::Signal`
and records each emission's argument:

```rust
rdil_test!(Rates, on_done_fires_once_per_conversion, {
    start();
    let (_source, conv) = converter();
    let spy = Spy::new(&mut *conv.on_done.borrow_mut());
    with_cx(|cx| conv.convert(cx, 500, "EUR"));
    compare!(spy.count(), 0);
    verify!(spy.wait(1000)); // pumps until the next emission
    compare!(spy.count(), 1);
    compare!(spy.at(0), "4.50 EUR".to_string());
});
```

`count()`, `at(i)`, `first()`, `last()`, `take_first()`, `clear()` and `wait(ms)` are all
there.

### The fakes rdil ships

| module | fake | how |
| --- | --- | --- |
| Bluetooth | `rdil_bt::fake` | `rdil_bt::fake::use_fake(cx)` instead of the real radio; a scriptable in-process `Peripheral` that advertises, accepts connections, notifies, records writes, fails on demand. Worked example: `samples/btguide/tests/pulse_link_test.rs`. See [BLUETOOTH.md](BLUETOOTH.md) and the reference's *A fake peripheral for tests* |
| network, as the app sees it | none needed | a trait of your own, as above |
| network, `rdil_net` itself | `rdil_net::fake` | a backend that is not a network: `/ok`, `/slow/<ms>`, `/flaky/<n>`, `/status/<code>`, `/redirect/<n>`, `/json/<name>`, auth… The fake that `rdil_net`'s and `.req`'s own suites use. You'd only need it to test a `.req` client's behaviour (retries, redirects) rather than your code above it |
| SQL | SQLite's own `:memory:` | step 4 |
| time | the screen's virtual clock | step 5 |

> **Why a trait of your own rather than the network fake?** The trait keeps the decision in
> the app, where it belongs, and the test then says exactly what the server answers.

---

## 4. The database

rdilc checked `bills.qry` when it built it: every column, type and statement
was prepared against a real SQLite, so a misspelt column never reaches a
test. What's left to test is **behaviour**: the `require` lines, the numbers
that come back, and your layer above them. SQLite's `:memory:` database makes
that cheap. It's fresh for every test, and nothing is left on disk.

```rust
// tests/history_test.rs
/// The app's own layer (app.rs), opened on ":memory:" before every test.
#[derive(Default)]
struct Bills;

impl Fixture for Bills {
    fn init(&mut self) {
        // verify! stops a test; in a fixture's init() a failure is reported the same way
        // and the test body does not run.
        verify2!(app::open(":memory:"), app::last_error());
    }
    fn cleanup(&mut self) {
        app::close();
    }
}

rdil_test_f!(Bills, saving_counts_and_sums, |f| {
    compare!(app::save_bill("12.50", 2, 10), 1);
    compare!(app::save_bill("7", 1, 0), 2);
    compare!(app::bill_count(), 2);
    compare!(app::total_cents(), 1950);
});

rdil_test_f!(Bills, the_qry_require_is_what_refuses_zero, |f| {
    // "0" parses, so this reaches bills.qry, whose `require cents > 0` says no.
    compare!(app::save_bill("0", 2, 10), -1);
    compare!(app::last_error(), "require: a bill needs an amount".to_string());
});
```

`app::open(path)` is the app's own function, the one `main.rs` calls with
a file under `rdil_ui::screen::platform::files_dir(cx)`. Taking the path as an argument is
the whole trick: the test gives it `":memory:"`.

The generated types can also be tested on their own, against an
`rdil_sql::Database` the test owns:

```rust
rdil_test!(BillsQry, generated_statements_on_their_own, {
    let mut db = rdil_sql::Database::default();
    verify2!(db.open(":memory:", rdil_sql::Options::default()), db.error().to_string());
    let migrated = qry::bills::migrate(&mut db);
    verify2!(migrated.success, migrated.summary());

    let added = qry::Bills::AddBill::new().set_cents(300).set_people(3).run(&mut db); // tip defaults to 0
    verify2!(added.success, added.summary());
    compare!(added.last_rowid, 1);

    let refused = qry::Bills::AddBill::new().set_cents(300).set_people(0).run(&mut db);
    verify!(!refused.success);
    verify!(refused.failure == Failure::Require);
    compare!(refused.message, "a bill needs someone to pay it".to_string());

    let missing = qry::Bills::AddBill::new().set_people(2).run(&mut db); // no cents at all
    verify!(missing.failure == Failure::MissingField);

    let count = qry::Bills::CountBills::new().run(&mut db);
    verify!(count.scalar.is_some());
    compare!(count.scalar, Some(1));
});
```

`summary()` makes a good `VERIFY2` message: `ok, 1 row, rowid 7, 412 us`, or
`require: a note needs a title`. The `Failure` values are listed in
[docs/qry/08](qry/08-cpp-api.md).

**Building it.** `dil_add_queries(<target> <file.qry>)` compiles the `.qry`
into the test, the same way it does into an app:

```rust
// tests/build.rs: bills.qry as the app compiles it
let opt = rdilc::build::Options { queries: vec!["../bills.qry".to_string()], hooks: true, ..Default::default() };
rdilc::build::app(&["../splitter.dil"], &opt);
```

The test crate's `build.rs` compiles `bills.qry` as the app's does (`queries`), and the
test links `rdil-sql` and SQLite; a test with no screen needs no UI runtime at all.

**Where `:memory:` doesn't reach.** Every connection to `:memory:` is a
database of its own, so anything that runs on the database **worker** (a
`.qry`'s `run_async()`, a `connection: per_thread` Database, the `Query`
element) can't see it and fails with `NotOpen`. For those, use a real file per
test under the temp directory, and delete it in `cleanup()` after
`rdil_sql::qry::worker::release_connections(Some(path))`. The `.qry`'s own suites (`tests/qry-core`) cover
the async paths in depth. [docs/qry/12](qry/12-tooling-and-debugging.md)
lists them, and `rdilc --dump-qry` shows what rdilc made of a file.

---

## 5. The screen, driven headless

`rdil_test::screen::Screen<T>` builds one of your components and drives it the way
the phone's host does: frames on a **virtual clock**, input through the same
input session a real touch goes through, and no window. It needs the component compiled
with `hooks: true` in the test crate's `build.rs`; the hooks are the same tables the
preview's inspector reads.

```rust
// tests/build.rs: the screen with its hooks (hooks: true), and bills.qry
let opt = rdilc::build::Options { queries: vec!["../bills.qry".to_string()], hooks: true, ..Default::default() };
rdilc::build::app(&["../splitter.dil"], &opt);
```

### Reading, tapping, typing

```rust
// tests/screen_test.rs
use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{Fixture, compare, compare_near, rdil_test_f, verify, verify2};
use rdil_ui::reflect::{Reflect, Value};
use std::cell::Cell;
use std::rc::Rc;
use testingguide_tests::app;
use testingguide_tests::splitter::Splitter;
use testingguide_tests::theme::Theme;

/// A screen, light, its database already open.
fn screen_with(opts: ScreenOptions, dark: bool) -> Screen<Splitter> {
    Screen::with_setup(opts, move |cx| Theme::set_dark(cx, dark))
}

fn screen() -> Screen<Splitter> {
    screen_with(ScreenOptions::default(), false)
}

/// Every screen test gets a fresh in-memory database before the screen is made, so the
/// screen's own Component.onCompleted (ensure_open) keeps it instead of opening the file
/// the app uses.
#[derive(Default)]
struct SplitterScreen;

impl Fixture for SplitterScreen {
    fn init(&mut self) {
        verify2!(app::open(":memory:"), app::last_error());
    }
    fn cleanup(&mut self) {
        app::close();
    }
}

/// Writes properties the way a binding or a handler would, inside a frame of the screen.
fn set(s: &mut Screen<Splitter>, f: impl FnOnce(&mut Splitter, &mut rdil_ui::Cx, &rdil_ui::Ctx)) {
    s.call_with(f);
}

rdil_test_f!(SplitterScreen, starts_asking_for_the_bill, |f| {
    let mut s = screen();
    s.settle(2000);
    compare!(s.share().to_string(), String::new()); // a DIL property reads as a method
    let hint = s.find("text:'Enter the bill'");
    verify!(hint.visible(&s.cx().tree));
    let save = s.find("#saveButton");
    verify!(!save.enabled(&s.cx().tree)); // nothing to save yet
});

rdil_test_f!(SplitterScreen, typing_the_amount_shows_the_share, |f| {
    let mut s = screen();
    s.settle(2000);
    s.tap("#amountField"); // focus, as a finger would
    s.type_text("12"); // one key event per character, as an IME sends them
    compare!(s.amount().to_string(), "12".to_string());
    compare!(s.share().to_string(), "6.60 each".to_string());
    let label = s.find("text:'6.60 each'");
    verify!(label.visible(&s.cx().tree));
    let save = s.find("#saveButton");
    verify!(save.enabled(&s.cx().tree));
});
```

A few things to note in these two tests:

- The fixture opens `:memory:` **before** the screen is made. The screen's
  `Component.onCompleted` calls `app::ensure_open()`, which keeps a database
  that's already open, so the test never touches the app's real file. A
  screen that does work on start needs that seam.
- `s->` is the generated class itself: `s->amount()` reads a property,
  `s->set_amount(v)` writes one, and both are typed.
- `s.tap("#amountField")` then `s.type(...)` is how text gets in: the field
  has to have focus, as on the phone.

### The clock

| | |
| --- | --- |
| `Screen<T> s;` / `Screen<T> s(opts);` | builds `T` and lays it out once |
| `s.frame()` / `s.frames(n)` | one / n frames of `opts.dt` (1/60 s) |
| `s.advance(ms)` | frames until the virtual clock has moved `ms` |
| `s.settle(cap = 2000)` | one frame, then frames until nothing wants another: no animation, flick, Timer or Behavior running. Fails the test at `cap` |
| `s.idle(ms)` | time passes with no frame drawn; the next frame's dt covers it |
| `s.now()` | the virtual clock, in seconds |

Animations, `Timer`s, `Behavior`s, transitions and scroll inertia all run on
this clock, so a test of a 300 ms animation takes microseconds and comes out
the same every time -- and so do the `rdil_core::timer::after`/`every` timers your Rust
starts on the screen's context (`s.cx()`): rdil's timers are a context's, and run on its
clock. (DIL's run on the real clock, which is why its guide waits for them.) A timer on a
context of the test's own (step 3) runs when that context's loop is pumped.

> **Write, then frame.** A property written from the test (`k.set_amount(cx, c, ..)`)
> is recomputed into everything that reads it **at the next frame**. A write
> made from outside a frame asks for no frame by itself, so read what depends
> on it only after one has run: `s.frame()`, `s.advance(ms)`, or `s.settle()`
> (which always runs one frame before it looks for idle):
>
> ```rust
> rdil_test_f!(SplitterScreen, writing_a_property_from_the_test, |f| {
>     let mut s = screen();
>     set(&mut s, |k, cx, c| {
>         k.set_amount(cx, c, "10".to_string()); // what a binding or a handler would write
>         k.set_people(cx, c, 3);
>     });
>     s.frame(); // ...and the frame that recomputes what reads them
>     compare!(s.share().to_string(), "3.67 for 2, 3.66 for 1".to_string());
>     compare!(s.prop("#peopleBox", "value"), "3".to_string()); // the two-way binding wrote the SpinBox
> });
> ```
>
> Actions (`tap`, `type`, `key`, …) run their own frames, so this only
> matters for direct writes.

A control that never goes idle, such as a running `BusyIndicator` or an
indeterminate `ProgressBar`, makes `settle()` spin to its cap and fail. Use
`s.frames(n)` there. It's still deterministic, because the animation runs on
the virtual clock. (One that is running where nothing of it can be seen --
scrolled out of a clipping view, on a `SwipeView` page not shown -- is idle.)

**A host draws fewer frames than a test.** The actions above run a few frames
each, and `advance()` one every 60th of a second. A real host draws one frame
when something arrives (a touch, a key) and after that only the frames rdil
asks for: the next one, or one at a time to come (`cx.tree.take_frame_wants()`'s
`next` and `at`). Something that needs a frame and asks for none works in such
a test and waits for the next touch on a device. To check for that, drive the
screen as a host does: one `s.frame()` per event, then after every frame

```rust
// a host's loop over the screen's context: what settle() and advance() do for you
let (next, at) = s.cx().tree.take_frame_wants();
if next {
    s.frame();
} else if let Some(at) = at {
    s.idle(((at - s.now()) * 1000.0).max(0.0) as u32); // the frame clock, in seconds
    s.frame();
} // else asleep until the next event
```

and compare what the screen holds and shows with the same script played with a
frame every 60th of a second. DIL's `Host` in
`tests/regress/framework-1115b/framework_1115b_dtest.cpp` is that driver, with
the comparison (state and pixels) over random histories.

### Finding things: selectors

`s.find(selector)` returns a `Found` (one match or none), and
`s.find_all(selector)` returns all of them. The grammar is the same
everywhere a selector is taken: here, in a `TestCase`'s actions, and in
SignalSpy targets.

| selector | matches |
| --- | --- |
| `#saveButton` | the element with that id (a named, non-repeated one) |
| `#card/save` | `save` inside the instance `card`, and so on down |
| `Button` | an item of that type **or one built on it** (`TallButton : Button` too); your own components by name |
| `*` | any item |
| `Button{text='Save'}`, `{a='x', b=2}` | …whose properties read so (compared as text: `3`, `0.5`, `true`, `#RRGGBB`, an enum value's name) |
| `Label:nth(1)` | the second of what that part matched, in tree order |
| `A > B` / `A B` | a B that is a child / any descendant of an A |
| `text:'6.60 each'` | a Text whose visible text is exactly this |
| `role:Button`, `name:'Save'` | by `Accessible.role` / `Accessible.name` (needs `accessibility: true`) |

Everything except `#id` walks the live tree and skips what's invisible.
`rdil_test::find::selector_ok(sel)` tells you whether a selector parses (`Err(why)` if not).

What a `Found` gives you:

| | |
| --- | --- |
| `valid()` | whether anything matched |
| `visible(&tree)`, `enabled(&tree)` | as the item is now |
| `rect(&tree)` | where it is, in **screen px** |
| `text(&tree)` | a Text's own text, or the one Text a control holds (`""` for anything else) |
| `prop(..)`; `s.prop(sel, "name")` | a property by name, as text: a component's declared ones, an element's own (lengths in dp) |
| `item()` | the item's id in the tree |

A `Found` that matched nothing doesn't crash. Its first use fails the test
and names the selector.

> **Prefer ids and texts to positions.** `#saveButton` and `text:'Save'` keep
> working when the layout changes; `Column > Button:nth(2)` and coordinates
> don't. Give the things a test touches an `id`. It costs nothing in the app,
> since ids are compiled away.

### Acting

| | |
| --- | --- |
| `tap(sel)`, `tap_found(found)`, `tap_at(x, y)` | a finger down and up at the middle of the target, or at x, y in **dp** |
| `long_press(sel, ms = 900)`, `double_tap(sel)` | |
| `swipe(sel, dx, dy, ms = 250)`, `swipe_at(x, y, dx, dy, ms)` | a drag over ms, a move every frame; distances in dp |
| `type_text("text")` | one key event per character, carrying the text |
| `key(code, mods, text)`, `key_down`, `key_up` | `rdil_ui::keys::Key_Backspace`, `Key_Tab`, …; modifiers held |
| `back()` | the Back button through the whole back chain; returns whether something took it |
| `wheel(x, y, dx, dy)`, `mouse_drag(x0, y0, x1, y1)` | a mouse, which selects text where a finger scrolls |
| `press/pointer_move/release(id, x, y)`, `cancel_input()` | raw pointers, for multi-touch and gestures |

`rect()` is in screen px and `tap(x, y)` takes dp, so divide by the scale
when you aim inside a control:

```rust
rdil_test_f!(SplitterScreen, the_spin_box_buttons_change_people, |f| {
    let mut s = screen();
    set(&mut s, |k, cx, c| k.set_amount(cx, c, "12".to_string()));
    s.settle(2000);
    // The SpinBox's + is its right end: tap 12 dp in from that edge, its middle height. A
    // rect is screen px; tap_at(x, y) takes dp, so divide by the scale.
    let r = s.rect("#peopleBox");
    let scale = 2.625; // ScreenOptions' default
    s.tap_at((r.x + r.w) / scale - 12.0, (r.y + r.h * 0.5) / scale);
    compare!(s.people(), 3);
    compare!(s.share().to_string(), "4.40 each".to_string());
});

rdil_test_f!(SplitterScreen, backspace_edits_the_amount, |f| {
    let mut s = screen();
    s.settle(2000);
    s.tap("#amountField");
    s.type_text("125");
    s.key(rdil_ui::keys::Key_Backspace, 0, "");
    compare!(s.amount().to_string(), "12".to_string());
});
```

### Signals, both ways

`s.spy("signal")` spies on the screen's own signal, and
`s.spy("#card", "picked")` on one inside it. The screen's own handlers still
run.

```rust
rdil_test_f!(SplitterScreen, saving_writes_the_database_and_emits, |f| {
    let mut s = screen();
    s.settle(2000);
    let saved = s.spy("billSaved"); // the screen's own signal
    verify!(saved.valid());

    set(&mut s, |k, cx, c| k.set_amount(cx, c, "12.50".to_string()));
    s.frame();
    s.tap("#saveButton");

    compare!(saved.count(), 1);
    compare!(saved.value(0, 0).map(|v| v.as_int()), Some(1)); // emission 0, argument 0: the count
    compare!(app::bill_count(), 1); // and it really is in the database
    compare!(app::total_cents(), 1250);
    let label = s.find("text:'1 bill(s) saved'");
    verify!(label.visible(&s.cx().tree));
});
```

`s.wait(*spy, ms)` runs frames until the spy hears one more emission
(`wait` on the virtual clock).

To check what your app's **Rust** hears from a rdil signal, attach to the component, as a
host does:

```rust
rdil_test_f!(SplitterScreen, the_signal_reaches_rust, |f| {
    // What an app's own Rust does to hear a DIL signal: attach to the component.
    let mut s = screen();
    let heard = Rc::new(Cell::new(0));
    let h = heard.clone();
    s.attach(Rc::new(move |signal: &str, args: &[Value]| {
        if signal == "billSaved" {
            h.set(args.first().map_or(0, |v| v.as_int()));
        }
    }));
    set(&mut s, |k, cx, c| k.set_amount(cx, c, "5".to_string()));
    s.frame();
    s.tap("#saveButton");
    compare!(heard.get(), 1);
});
```

### Calling the screen's functions

A rdil `function` becomes `fn_<name>(cx, c, up, …)` on the generated component. It needs a
real frame's context, so call it through the screen:

```rust
rdil_test_f!(SplitterScreen, calling_the_screens_functions, |f| {
    let mut s = screen();
    set(&mut s, |k, cx, c| k.set_amount(cx, c, "8".to_string()));
    s.frame();
    // A function with no arguments, run inside a real frame with the Ctx a handler would
    // get, then a few frames more.
    s.call_with(|k, cx, c| k.fn_save_bill(cx, c, &mut rdil_ui::generated::NoUp));
    compare!(s.saved(), 1);

    // One that takes arguments or answers something.
    let mut text = String::new();
    s.call_with(|k, cx, c| text = k.fn_share_text(cx, c, "100".to_string(), 4, 0));
    compare!(text, "25.00 each".to_string());
});
```

`call_with` is also how a test reaches anything that has to happen "inside a
handler": the navigation tests in step 8 open routes this way.

### Other phones

`ScreenOptions` sets the size in dp, the density (`scale` = dpi / 160) and
the frame time. The defaults are 400 × 800 dp at 2.625, the test phone's
density. `start` is what the host's clock reads when the screen comes up, in
seconds (0 by default): a real host's counts from when the machine was
switched on, so `opts.start = 40.0 * 86400.0` is a phone that has been up for
forty days -- for a test of anything that keeps a time.

```rust
rdil_test_f!(SplitterScreen, a_wider_screen, |f| {
    // ScreenOptions: the size in dp and the density, as on another phone.
    let mut s = screen_with(ScreenOptions { width: 600.0, height: 900.0, scale: 2.0, ..ScreenOptions::default() }, false);
    s.settle(2000);
    let r = s.rect("#amountField");
    compare_near!(r.w, (600.0 - 32.0) * 2.0, 1.0); // fill, less 16 dp padding each side
});
```

---

## 6. Pictures: golden screenshots

Some things only show in the pixels: a colour, a clipped corner, text that
overflows, a dark theme that forgot a surface. `s.grab()` renders the last
frame offscreen through the same renderer the phone uses, and `matches()`
compares it with a stored PNG:

```rust
#[cfg(feature = "grab")]
const PICTURES: rdil_test::grab::MatchOptions = rdil_test::grab::MatchOptions { tolerance: 0.02, max_px: 0 };

rdil_test_f!(SplitterScreen, picture_filled, |f| {
    let mut s = screen();
    set(&mut s, |k, cx, c| {
        k.set_amount(cx, c, "10".to_string());
        k.set_people(cx, c, 3);
        k.set_tip(cx, c, 15);
    });
    s.settle(2000);
    verify!(s.grab().matches(&golden("splitter_filled.png"), PICTURES));
    // Just one item's rect, cropped out of the same frame.
    verify!(s.grab_of("#shareLabel").matches(&golden("splitter_share.png"), PICTURES));
});

rdil_test_f!(SplitterScreen, picture_dark, |f| {
    let mut s = screen_with(ScreenOptions::default(), true);
    set(&mut s, |k, cx, c| k.set_amount(cx, c, "12".to_string()));
    s.settle(2000);
    verify!(s.grab().matches(&golden("splitter_dark.png"), PICTURES));
});
```

`grab("#shareLabel")` crops one item out of the same full-screen grab, so it
includes anything drawn over it, just as the user would see it:

![the share label, cropped](../samples/testingguide/tests/golden/splitter_share.png)

### The workflow

1. Write the test. The first run fails with *no golden there*.
2. Run it with `-update-goldens`. It writes the grab as the golden instead
   of comparing:
   ```powershell
   cd samples\testingguide\tests     # golden paths are relative to here
   ..\..\..\build\testingguide-tests\Release\screen_test.exe "SplitterScreen/picture*" -update-goldens
   ```
3. **Look at the PNG** before you commit it. The golden is now the
   definition of right.
4. Later, a mismatch writes `<name>.actual.png` and `<name>.diff.png` (red
   over a faded golden) beside the golden and logs their paths.
5. If the change was meant, run `-update-goldens` again and review the new
   PNGs in the diff like any other change.

### What every screen gets that an app gets from its host

A test process has no host, so `Screen<T>` (and a `TestCase`) sets up three
things before its first frame. You don't write any of this; it's here so a
surprising picture can be explained:

1. **A font.** The repository's Roboto Flex (Regular, Medium, Bold), which
   rdil-test embeds in the test program, installed as the default
   `sans-serif` family at 16 dp, as a phone's host does. A face from the
   repository rather than the system keeps goldens the same on every machine.
   A suite that sets a default face itself before its first
   screen keeps its own face; `rdil_test::screen::use_default_font(false)` turns the
   bundled one off.
2. **The graphics context.** Made before the first frame, quietly (a machine
   without GL hears about it at its first `grab()`). Text and images get
   their textures from the very first frame, so the first picture of a
   process has its text like every other.
3. **An empty glyph atlas.** Every screen starts from one, so where a glyph
   lands, and with it a golden's edge pixels, doesn't depend on which tests
   ran before. That is why `PICTURES` above allows no pixel past the
   tolerance, and why `-shuffle` and `-repeat` give the same pictures.

`MatchOptions { tolerance, max_px }` is the per-pixel colour distance 0..1
(0.02 by default) and how many pixels may exceed it (0 by default). Raise
`max_px` only for a golden that has to match on more than one machine or
renderer.

### Goldens and globals

- `Theme` is a global of the context, and each `Screen` has its own context: set it in the
  screen's setup (`Screen::with_setup(opts, |cx| Theme::set_dark(cx, true))`), as
  `screen_with()` above does.
- Goldens are per platform and renderer: a picture from Windows' GL won't
  match one from the phone pixel for pixel. Keep a `golden/` per platform if
  you run pictures in more than one place (`rdil-test`'s own rule).
- A missing `golden/` directory is made: the first `-update-goldens` of a
  suite, and the `.actual.png` a missing golden leaves, both land.
- Keep pictures few and meaningful: a screen's main states, light and dark.
  Every golden is something a person has to re-approve when the design
  changes on purpose, so assertions should do most of the work.

---

## 7. Tests written in rdil: `TestCase`

The same screen can be tested from rdil. This is a `TestCase`:
a component that holds what it tests as ordinary children, reads and writes
their properties by name, and acts through the same selector engine.

```dil fragment
// tests/splitter.test.dil
import "../splitter.dil"

SplitterTest : TestCase {
    id: tc

    function resetDatabase() native {
        crate::app::open(":memory:");
    }

    Splitter { id: sp; width: 400; height: 800 }

    SignalSpy { id: saved; target: sp; signalName: "billSaved" }

    // One instance serves every test, so init() puts
    // back what a test may have changed.
    function init() {
        tc.resetDatabase()
        sp.amount = ""
        sp.people = 2
        sp.tip = 10
        sp.saved = 0
        sp.status = ""
        saved.clear()
        wait(0)
    }

    function test_share_follows_the_inputs() {
        sp.amount = "12"
        wait(0)
        compare(sp.share, "6.60 each")
        sp.people = 3
        wait(0)
        compare(sp.share, "4.40 each")
    }    ...
}
```

```rust
// tests/build.rs: the TestCase is a program of its own, compiled once more under tc/
rdilc::build::app(&["../splitter.dil", "splitter.test.dil"], &rdilc::build::Options { out_sub: "tc".to_string(), ..opt });
```

```rust
// tests/splitter_dil_test.rs: rdilc registers the TestCase with the component; the
// program only holds it and runs
include!(concat!(env!("OUT_DIR"), "/tc/dil_app.rs"));

#[path = "../app.rs"]
mod app;
#[path = "../split.rs"]
mod split;

fn main() {
    std::process::exit(rdil_test::main());
}
```

There's no Rust test body. rdilc writes the registration with the component; the
program holds the app's modules the screen calls into, and runs.

### How a TestCase runs

- **One instance for the whole file.** `initTestCase()` runs once, then
  `init()` / `test_*` / `cleanup()` for each test, then `cleanupTestCase()`.
  State carries over from one test to the next unless `init()` resets it,
  as above.
- **A write needs a frame**, the same rule as step 5: `wait(0)` after
  writing a property, before reading what depends on it. Actions (`tap`,
  `type`, …) run their own frames.
- A `native` function in the TestCase reaches the app's Rust, here to give
  each test a fresh database.

### Rows

`rows` is `_data()` done declaratively: each row's fields become the test
function's arguments.

```dil fragment
    rows test_tip {
        row "none"    { tip: 0;  want: "6.00 each" }
        row "ten"     { tip: 10; want: "6.60 each" }
        row "fifteen" { tip: 15; want: "6.90 each" }
        row "uneven"  { tip: 5;  want: "6.30 each" }
    }
    function test_tip(tip: int, want: string) {
        sp.amount = "12"
        sp.tip = tip
        wait(0)
        compare(sp.share, want)
    }
```

### Acting on elements

An action takes a selector string **or an element**. rdilc turns `sp.saveButton`
into the selector of its id path, `#sp/saveButton`:

```dil fragment
    function test_typing() {
        tap(sp.amountField)
        type("9.99")
        compare(sp.amount, "9.99")
        compare(sp.share, "5.50 for 1, 5.49 for 1")   // 9.99 + 1.00 tip, between two
    }

    function test_save_emits_with_the_count() {
        sp.amount = "20"
        wait(0)
        tap("#sp/saveButton")
        compare(saved.count, 1)
        compare(saved.signalArguments[0][0], 1)
        compare(sp.saved, 1)
        tap(sp.saveButton)
        compare(saved.count, 2)
        compare(sp.saved, 2)
    }

    function test_nothing_to_save() {
        compare(sp.share, "")      // so Save is disabled
        tap(sp.saveButton)
        compare(saved.count, 0)
        verify(!saved.wait(100))   // virtual time: returns at once, false
    }

    function test_a_selector_by_type_and_text() {
        sp.amount = "12"
        wait(0)
        tap(`Button{text='Save'}`)
        compare(saved.count, 1)
    }
```

> **An inner id is a target, and its properties can be read.** `tap(sp.saveButton)`
> and `SignalSpy { target: sp.saveButton }` work, and in a test function
> (since 2026-10-19) so does reading through it: `verify(sp.saveButton.enabled)`,
> `compare(sp.saveButton.text, dTr("Save"))`. What can be read is what the inner
> element's component declares (`text`, `checked`, ...) plus `enabled`, `visible`
> and `opacity` -- the element's own flags, not the inherited "effective"
> `enabled`. A binding cannot read inside an instance ("a binding cannot read
> inside an instance"), and neither can a test reach an element inside a
> repeated block this way (use a selector, as in `"Label:nth(2)"`). Reading what
> the component *exposes* (`sp.share` here) is still the sturdier test: it does
> not break when the screen is rearranged.

A selector with `{ }` is written as a template literal (backquotes), because
`{ }` in a string literal is interpolation.

### What a TestCase has

| | |
| --- | --- |
| checks | `verify(c)`, `compare(a, b)`, `fuzzyCompare(a, b, delta)`, `tryVerify(c [, ms])`, `tryCompare(a, b [, ms])`, `skip("why")`, `fail("msg")`, `ignoreWarning("text")` |
| time | `wait(ms)`: frames on the virtual clock |
| actions | `tap`, `swipe`, `keyClick`, `type`, `back`, by selector or element |
| Test action names | `mouseClick`, `mousePress`, `mouseRelease`, `mouseMove`, `mouseDoubleClickSequence`, `mouseWheel`, `keyClick`, `keyPress`, `keyRelease`, `keySequence("Ctrl+A")`, `touchEvent(item).press(…).move(…).release(…).commit()` |
| `SignalSpy` | `count`, `valid`, `signalName`, `signalArguments[i][j]`, `clear()`, `wait(ms)` |
| benchmarks | a `benchmark_*` function, or a `benchmark { }` block |

Two differences from other frameworks:

- **`tryCompare(a, b, ms)` takes two values**, not
  `tryCompare(obj, "prop", value)`. While it waits it runs the TestCase's
  frames, as events are processed: an animation, a `Timer` or a binding moves
  on the virtual clock, and a thread's answer is pumped in real time. It gives
  up once both clocks have passed `ms` (5000 by default). `tryVerify` is the
  same for a condition.
- A TestCase always runs at the default 400 × 800 dp, scale 2.625. For
  another size, test from Rust with `ScreenOptions` (step 5).

DIL's `dil/test/proof/g1/spy.test.dil` (rdil's `tests/proof`) uses every one of these
and is a good second example.

### Rust or rdil?

Both drive the same engine, so pick whichever reads better for the test.

| from Rust (`Screen<T>`) | in rdil (`TestCase`) |
| --- | --- |
| reaching Rust state (`app::bill_count()`) is direct | a `native` function is needed for that |
| fixtures, rows, picture checks, another screen size | rows, `SignalSpy`, test action names |
| each test gets a fresh screen | one instance; `init()` resets |
| the screen's inner ids by selector only | `tap(sp.saveButton)`, `sp.saveButton.enabled` read naturally |

---

## 8. Routes, requests and other declared files

rdil's declared files (`.qry`, `.req`, `.nav`) are checked by rdilc at build
time. That doesn't make their behaviour correct, though, so here's how each
one is tested.

**`.qry`**: step 4.

**`.nav` (routes).** Give the test crate's `build.rs` the routes and link prefixes the app
declares, and open routes from inside a frame, as a handler does:

```rust
// build.rs of a test crate with routes and links
rdilc::build::app(&["pages.dil", "shell.dil"], &rdilc::build::Options {
    hooks: true,
    routes: vec!["routes.nav".to_string()],
    links: vec!["myapp:".to_string(), "https://example.com/app".to_string()],
    ..Default::default()
});
```

```rust
// A route called from a handler: inside a frame, so it is served at once.
fn in_handler<T: Component>(s: &mut Screen<T>, f: impl FnOnce(&mut Cx)) {
    s.call_with(|_k, cx, _c| f(cx));
}

rdil_test!(Nav, opens_a_held_page_with_its_argument, {
    let mut s: Screen<Shell> = Screen::new();
    in_handler(&mut s, |cx| Nav::fn_book(cx, 42));
    s.advance(700); // past the slide
    verify!(Nav::current(s.cx()) == NavRoute::book);
    compare!(Nav::depth(s.cx()), 1);
    verify!(s.find("text:'book 42'").visible(&s.cx().tree));
});
```

`tests/controls-nav/navtest.rs` covers the whole of it: Back, two
stacks, `Nav.open(url)`, links, and the back stack persisted and replayed.

**`.req` (requests).** Test your code against the interface you put in front
of the request (step 3). A `.req`'s own behaviour (mapping, retries,
redirects, auth) is what `tests/net-req` tests against the
fake backend. A `.req` that fails to compile shows up in the build, and
DIL's `tests/net-req/req-error-test.ps1` is the pattern for testing what rdilc
**refuses**: a list of bad files and the message each one must get.

**Whether a `.dil` compiles at all** is the build's job. Compiler-diagnostic
suites are how rdil itself tests rdilc. An app doesn't need them.

---

## 9. Scripting the desktop preview

The preview (`tools\preview.ps1`) runs the app's own screens on Windows with
the device's metrics. Every command-line option is meant for scripting: put
the screen in a state, act on it, take a screenshot, and exit, all without
anyone touching it. It's not a test runner (nothing passes or fails), but
it's the quickest way to *see* a state, and to check one by measuring
pixels.

```powershell
.\tools\preview.ps1 -App samples\testingguide  # builds the preview and runs it
```

| option | does |
| --- | --- |
| `--set prop=value` | writes a property of the screen through reflection, as the panel does (repeat it) |
| `--set-delay s` | …after this long |
| `--tap x,y` | a touch at device px (quote it in PowerShell: `'372,429'`) |
| `--swipe x0,y0,x1,y1[,ms]` | a straight drag, a move per frame |
| `--wait ms` | rest between two gestures |
| `--key K` | a key: a character or a `Key_` name without the prefix, `Ctrl+`/`Shift+`/… in front |
| `--hover x,y`, `--wheel x,y,n` | a mouse |
| `--frame-time 16ms` | every frame claims exactly this, so animations land at the same moment each run |
| `--frames n` / `--shot-frames n` | how many frames before the shot |
| `--shot file.bmp` | writes the device's screen and exits |
| `--shot-delay s` | waits s seconds instead (to let a hot reload land) |
| `--dump-inspect file` | writes the inspector's tables: slots, every frame that did work, frame counts |
| `--device n`, `--zoom z`, `--list`, a component name | which phone, how big, which screen |

The Splitter in a filled-in state, shot without a click (left), and a tap
on **Save** with the clock pinned, so the result is the same every run
(right):

```powershell
.\tools\preview.ps1 -App samples\testingguide -NoBuild --zoom 0.5 --set amount=10 --set people=3 --set tip=15 --frames 30 --shot filled.bmp
.\tools\preview.ps1 -App samples\testingguide -NoBuild --zoom 0.5 --frame-time 16ms --set amount=10 --tap '609,1062' --frames 30 --shot saved.bmp
```

| `--set` × 3 | `--set amount=10 --tap` on Save |
| --- | --- |
| ![preview, filled in](images/testing/preview_filled.png) | ![preview, after Save](images/testing/preview_saved.png) |

`--tap` takes **device** px, not the shot's: the preview prints the zoom it
actually used (`zoom 0.371` here, because 0.5 didn't fit the window; it says so
as it starts, "zoom 0.500 does not fit the 1920x1030 work area", and again when it
lowers it for the shot, and the title bar reads "(asked 0.50, did not fit)"), so a
point at (226, 394) in the shot is (226 / 0.371, 394 / 0.371) ≈ (609, 1062)
on the device. The same app logic runs as on the phone, so this tap
really wrote a row to the preview's database (under `%TEMP%`, where
`app::dir` points on the desktop), and it reads "1 bill(s) saved".
DIL's `tools/docs-guides/testing/bmp_to_png.py` turns a shot into a PNG.

Keys and swipes go the same way:

```powershell
.\tools\preview.ps1 -NoBuild --set page=3 --key Tab --key Right --key Space --frames 80 --shot keys.bmp
.\tools\preview.ps1 -NoBuild --set page=3 --swipe '586,1698,586,1347,400' --frames 140 --shot inner.bmp
```

### Measuring a shot

DIL's `tools/probe-screenshot.ps1` finds a solid colour's bounding box in a shot
and reports it in px and in dp. That's how to check "the button is 48 dp
tall" against what's actually drawn, in the preview or on the phone:

```powershell
.\tools\preview.ps1 -NoBuild --zoom 0.5 --shot shot.bmp
python tools\macos\bmpdiff.py shot.bmp other.bmp     # rdil's picture comparer
```

`-Scale` is device px per dp: `dpi / 160 × zoom` (2.8125 × 0.5 for the
moto g86 at half size). `-Region x0,y0,x1,y1` narrows the search when a
colour is used in more than one place.

### What a frame costs

`--dump-inspect` writes the slot table, each frame that did work with the
slots it evaluated, and one character per frame (`.` not needed, `d` needed
by a deadline or input, `n` asking for the next). For the tap above (`--dump-inspect inspect.txt` added to that command line):

```text
component Splitter
elements 16
slots 38

# slot table: index, level, element, geometry, name
slot   2  level 0  -                      amount
slot   7  level 0  -                      share
...
frame   0.056s  layout 6  flush 2  measure 23752  arrange 18516  ...  [scale, bounds, amount, ...]
...
need dnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnn
```

Take it before and after a change and diff the two. A screen left alone should show only `.`s; an `n`
streak means something keeps asking for frames and burns battery.
[docs/debugging/DEBUGGING_A_LAYOUT_BUG.md](debugging/DEBUGGING_A_LAYOUT_BUG.md)
walks through using it.

---

## 10. Running everything

`tests/rdil-test.ps1` finds every test program of rdil's workspace that runs on rdil-test
(a `[[test]]` with `harness = false`), builds them all in one cargo build, runs each as its
own process, side by side, and prints one table. A sample's test crate (a workspace of its
own, as `samples/testingguide/tests`) runs with `cargo test --manifest-path` instead.

```powershell
.\tests\rdil-test.ps1                                     # every suite of the workspace
.\tests\rdil-test.ps1 -Filter testingguide                # the suites whose name contains "testingguide"
.\tests\rdil-test.ps1 -Suites testingguide-tests/screen_test -Test calling   # ...only its tests matching "calling"
.\tests\rdil-test.ps1 -Jobs 4 -Verbose                    # 4 at a time; re-run failures alone
```

- `-Filter x` picks the suites whose name (`<crate>/<test>`) contains `x`; `-Test x` is
  passed to each suite's runner and picks its tests. A suite
  in which nothing ran -- a `-Test` that matches none of its tests -- is
  reported as failed ("no tests ran"), not as a pass.
- `-Jobs n` caps how many suites run at once (one per core by default, at most 8).
- Each suite's output goes to `target\rt-logs\<suite>.log`. The console gets
  one line per suite, plus the end of the log when a suite fails.
- `-Verbose` re-runs each failed suite **alone**. If it passes alone but
  failed beside the others, the suites clash (a fixed port, a shared file);
  it's not a bug in the code under test.
- `tests\rdil-test-device.ps1` runs suites on the phone (step 11).

Two runner options to use regularly:

- **`-shuffle -repeat 3`** catches tests that depend on each other: global
  state left behind, an order-dependent picture. This guide's step 6 traps
  were found exactly this way. The seed is printed, and `-seed n` replays an
  order.
- **`-layout-check`** lays out
  the whole tree again after each incremental layout pass and fails the test
  on any item the two place differently. Turn it on for UI suites now and
  then.

---

## 11. On the phone

The desktop runs the same generated Rust and the same runtime, but the
phone's compiler, libc, GPU and platform glue are different. A suite that
passes on both is worth more than one that passes twice on the desktop.

**A suite with no JNI and no `grab()`** (the core, JSON, SQL, a `Screen<T>`
without pictures) is an ordinary executable:

```powershell
.\tests\rdil-test-device.ps1 -Package rdil-text -Tests text_strings,text_layout
```

It cross-builds for arm64, pushes to `/data/local/tmp` and runs over `adb
shell`, with no install, so the install problems some phones have don't
apply.

**A suite that needs JNI or a GL surface** (`rdil_bt`, Android's network
backend, the IME, `FileProvider`, `grab()`) needs an activity: an APK whose screen is the
runner (`tests\android-device` is one), built `-Debug` and read through logcat:

```powershell
.\tests\rdil-test-device.ps1 -Apk path\to\that\test
```

Supply the test's own `AndroidManifest.xml`; only the test knows which
permissions it needs. DIL's `dil/test/android/AndroidManifest.example.xml` is a
starting point.

Pictures taken on the phone get goldens of their own (step 6). And what a
headless test can't feel (a real finger, the keyboard, scrolling inertia,
TalkBack) still needs a person with the phone. Keep a short written checklist
for that and run it before a release.

---

## 12. CI

What a CI job runs is what you run locally, minus the window:

```powershell
# build + run, results as JUnit for the CI's test tab
$failed = $false
foreach ($t in 'split_test','rates_test','history_test','screen_test','splitter_dil_test') {
    cargo test --manifest-path samples/testingguide/tests/Cargo.toml --target-dir target --test $t -- -silent -o "target\ci\$t.xml,junit" -o "-,txt"
    if ($LASTEXITCODE) { $failed = $true }
}
if ($failed) { exit 1 }
```

or simply `cargo test --manifest-path samples/testingguide/tests/Cargo.toml`.

- **The exit code is the verdict**: each executable returns how many tests
  failed.
- **Keep the pictures' leftovers.** Upload `golden/*.actual.png` and
  `*.diff.png` as job artifacts; they're how a reviewer sees what changed.
- **Never run `-update-goldens` in CI.** Goldens are changed by a person and
  reviewed in the pull request.
- Run the picture suites on the platform their goldens come from (Windows
  GL here). A Linux runner needs goldens of its own.
- A nightly `-shuffle -repeat 3 -layout-check` costs little and finds the
  order-dependent failures before they turn into flaky builds.
- The phone (`rdil-test-device.ps1`) needs a device attached to the runner;
  most teams run it on a machine with one plugged in, not in hosted CI.

---

## 13. When a test fails

**Read the message first.** A `COMPARE` prints both values and where; a
failure inside an EXPECT block lists every value that was off; a picture
names its `.actual.png` and `.diff.png`; a `Found` that matched nothing
names the selector.

**Run it alone, from its directory:**

```powershell
cd samples\testingguide\tests
..\..\..\build\testingguide-tests\Release\screen_test.exe "SplitterScreen/a_refused*" -v2
```

`-v2` prints every check, passing ones included, so you can see the last
thing that went right. Run from the tests' directory: golden paths, and any
other relative path, resolve from there, as they do under cargo.

**Under a debugger**, set the working directory to the tests' directory as
well. In Visual Studio that's the target's *Debugging → Working Directory*.
Add the filter as the command argument to stop on just one test.

**Common causes, and what they look like**

| symptom | usually |
| --- | --- |
| a binding still has its old value after `s->set_x(...)` | no frame since the write: `s.frame()` or `s.settle()` (step 5) |
| a TestCase reads an old value after a write | `wait(0)` after writing |
| passes alone, fails in the suite, or under `-shuffle` | global state: `Theme`, statics, a database or file left open, a picture's first-grab context (step 6) |
| `settle(): still wanting a frame after 2000 of them` | something animates forever (a BusyIndicator, a Timer with `repeat`); use `frames(n)` or stop it |
| a picture has no text | the suite turned the bundled font off (`use_default_font(false)`), or its own `set_default()` face failed to load (step 6) |
| a picture differs by a few edge pixels on another machine or renderer | GPU antialiasing; give `MatchOptions` a small `max_px`, or keep goldens per platform |
| a timer callback never runs | the test advanced a screen's clock where the timer is on another context, or nothing pumps it (`set_pump`, `try_compare!`) |
| `no signal "x"` | the signal name, or the id path, is wrong: `s.spy("#card", "picked")` |
| `a TestCase reads an inner element's declared properties, enabled, visible and opacity` | reading something else through an inner id, `sp.okButton.width` (step 7) |
| a TestCase fails only after another test | the one instance kept state: reset it in `init()` |
| `cargo test` passes, running the exe by hand fails | the working directory: cargo uses the test crate's folder |
| a warning makes the suite fail | `rdil_fail_on_warning!(Suite)` is on for it, or an `expect_log!` wasn't met |
| link errors naming `kGiven_Accessible_…` | the controls and the app were generated with different `--accessibility` settings; an ad-hoc runner must pass the same flags to both (the CMake build does) |

**Log lines.** What the code under test logs (`rdil_core::log`) is printed with
the test it happened in, so read the lines above the `FAIL!`.
`expect_log!(Level::Warning, "regex")` (`ignoreWarning` in a TestCase) states that a
log line is expected and swallows it. `rdil_fail_on_warning!(Suite)` makes any
unexpected warning a failure, which suits a suite that should be quiet.

**Layout.** If an item's place is wrong in a test, run with
`-layout-check`. When the incremental layout and a full one disagree, that
names the item. Then see
[docs/debugging/DEBUGGING_A_LAYOUT_BUG.md](debugging/DEBUGGING_A_LAYOUT_BUG.md).

---

## Cheat sheet

```rust
use rdil_test::{compare, rdil_test, rdil_test_main, verify, expect_compare, try_compare};
use rdil_test::screen::{Screen, ScreenOptions};   // the `screen` feature

rdil_test!(Suite, name, { verify!(c); compare!(a, b); expect_compare!(a, b); });
rdil_test_rows!(Suite, name, Row, [row(...), ...], |row| { use_it(row); });
#[derive(Default)] struct F; impl rdil_test::Fixture for F { fn init(&mut self) {} fn cleanup(&mut self) {} }
rdil_test_f!(F, name, |f| { ... });
rdil_bench!(Suite, name, { bench_loop!({ work(); }); });
try_compare!(conv.text(), "9.00 EUR".to_string());      // pumps until it holds

let mut s: Screen<X> = Screen::new();      // or Screen::with(opts): width, height (dp), scale, dt
s.settle(2000); s.frame(); s.advance(300); // virtual clock
s.prop_x(); s.call_with(|k, cx, c| k.set_x(cx, c, v));   // the generated component
s.tap("#id"); s.type_text("12"); s.key(rdil_ui::keys::Key_Tab, 0, ""); s.swipe("#list", 0.0, -300.0, 300); s.back();
s.find("text:'Save'").visible(&s.cx().tree); s.prop("#box", "value");
let spy = s.spy("signal"); spy.count(); spy.value(0, 0);
s.call_with(|k, cx, c| k.fn_save(cx, c, &mut NoUp));
verify!(s.grab().matches("golden/x.png", MatchOptions { tolerance: 0.02, max_px: 0 }));   // -update-goldens to (re)write
rdil_test_main!();
```

```dil fragment
XTest : TestCase {
    X { id: x }
    SignalSpy { id: spy; target: x; signalName: "done" }
    function init() { x.value = 0; spy.clear(); wait(0) }
    function test_tap() { tap(x.button); compare(spy.count, 1) }
    rows test_add { row "one" { a: 1; want: 2 } }
    function test_add(a: int, want: int) { x.value = a + 1; wait(0); compare(x.value, want) }
}
```

```toml
# tests/Cargo.toml: a program per suite, `harness = false`
[[test]]
name = "logic_test"
path = "logic_test.rs"
harness = false
```

```rust
// tests/build.rs: the screens under test (with hooks), a .qry as in the app, a TestCase
rdilc::build::app(&["../ui/x.dil", "x.test.dil"], &rdilc::build::Options { hooks: true, queries: vec!["../app.qry".to_string()], ..Default::default() });
```

```powershell
cargo test --manifest-path myapp\tests\Cargo.toml                 # build + run, one table each
cargo test ... --test logic_test -- "Suite/*" -v2 | -functions | -shuffle -repeat 3 | -update-goldens | -layout-check | -o r.xml,junit
.\tests\rdil-test-device.ps1 -Package <crate> -Tests logic_test   # on the phone, no install
.\tools\preview.ps1 -NoBuild --set p=1 --tap '100,200' --frame-time 16ms --frames 60 --shot s.bmp
```
