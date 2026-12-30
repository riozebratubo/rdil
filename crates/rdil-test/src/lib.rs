//! rdil Test, the core: test registration, checks, data rows, fixtures, benchmarks, log
//! checks and signal spies, for Rust tests of rdil and of rdil apps (DIL Test's
//! counterpart, `dil/test/dil_test.h`). The screen-driving part is behind the `screen`
//! feature: [`find`] (selectors), [`screen`] (`Screen<T>`, taps, spies), [`case`] (`TestCase`
//! written in `.dil`); pictures and goldens are behind `grab`.
//!
//! ```text
//! use rdil_test::*;
//!
//! rdil_test!(Json, parses_int64, {
//!     let v = parse("9007199254740993");
//!     verify!(v.is_int());
//!     compare!(v.as_int64(), 9007199254740993i64);   // fails the test and stops it
//!     expect_compare!(v.dump(), "9007199254740993");  // fails the test, carries on
//! });
//!
//! #[derive(Default)] struct Db { conn: Option<Conn> }
//! impl Fixture for Db { fn init(&mut self) { ... } fn cleanup(&mut self) { ... } }
//! rdil_test_f!(Db, inserts, |db| { ... });
//!
//! struct NumberRow { tag: &'static str, input: f64, want: &'static str }
//! rdil_test_rows!(Format, number, NumberRow, [
//!     NumberRow { tag: "zero", input: 0.0, want: "0" },
//!     NumberRow { tag: "neg", input: -1.5, want: "-1.5" },
//! ], |row| { compare!(format(row.input), row.want); });
//!
//! rdil_bench!(Layout, thousand_rows, { bench_loop!({ layout(); }); });
//!
//! fn main() { std::process::exit(rdil_test::main()) }   // a [[test]] with harness = false
//! ```
//!
//! The stopping checks (`verify!`, `compare!`, ...) end the test with `return`, so they
//! belong in the test body or in a helper returning `()`; the `expect_` ones go anywhere.
//! A helper that checks can be followed by `if rdil_test::failed() { return; }`.
//!
//! Output, options and exit code are DIL Test's: `-help` lists them.

#[cfg(feature = "screen-any")]
pub mod case;
#[cfg(feature = "screen-any")]
pub mod find;
#[cfg(feature = "grab-any")]
pub mod grab;
pub mod host_loop;
pub mod registry;
pub mod runner;
#[cfg(feature = "screen-any")]
pub mod screen;
pub mod show;
mod spy;

pub use rdil_core::log::Level;
pub use runner::{BenchLoop, Loc, fail_on_warning, failed, layout_check_requested, set_row, update_goldens};
pub use spy::Spy;

/// What `rdil_test_f!` makes for each test (and each row): `init`, the body, `cleanup`
/// (which runs after a failure too). The suite is the fixture's name; `init_suite` and
/// `cleanup_suite` run once around all of its tests.
pub trait Fixture: Default {
    fn init(&mut self) {}
    fn cleanup(&mut self) {}
    fn init_suite() {}
    fn cleanup_suite() {}
}

#[doc(hidden)]
pub fn run_fixture<F: Fixture>(body: fn(&mut F)) {
    let mut f = F::default();
    f.init();
    // a failure or a skip! in init() stops the body, as in DIL Test
    if !failed() && !runner::skipped() {
        body(&mut f);
    }
    f.cleanup();
}

/// Runs the tests the command line selects; returns the number that failed (at most
/// 127). A test program's `main` is `std::process::exit(rdil_test::main())`.
pub fn main() -> i32 {
    let args: Vec<String> = std::env::args().collect();
    runner::run(&args)
}

type Pump = fn();
static PUMP: std::sync::Mutex<Option<Pump>> = std::sync::Mutex::new(None);

/// What `wait_until` turns each round: the headless host installs its frame here (R6).
/// With none, a round is a 5 ms sleep.
pub fn set_pump(p: Option<Pump>) {
    *PUMP.lock().unwrap_or_else(|e| e.into_inner()) = p;
}

/// Turns the loop (or sleeps) until `done()` holds or `timeout_ms` passes; whether it
/// holds. What the `try_` checks use.
pub fn wait_until(mut done: impl FnMut() -> bool, timeout_ms: u64) -> bool {
    let start = std::time::Instant::now();
    loop {
        if done() {
            return true;
        }
        if start.elapsed().as_millis() as u64 >= timeout_ms {
            return done();
        }
        let p = *PUMP.lock().unwrap_or_else(|e| e.into_inner());
        match p {
            Some(p) => p(),
            None => std::thread::sleep(std::time::Duration::from_millis(5)),
        }
    }
}

// ---- registration ----------------------------------------------------------------

#[doc(hidden)]
#[macro_export]
macro_rules! __rdil_register {
    ($suite:expr, $name:expr, $kind:expr) => {
        static __RDIL_DESC: $crate::registry::TestDesc =
            $crate::registry::TestDesc { suite: $suite, name: $name, file: file!(), line: line!(), kind: $kind };
        #[used]
        #[cfg_attr(windows, unsafe(link_section = "rdtst$m"))]
        #[cfg_attr(all(unix, not(target_vendor = "apple")), unsafe(link_section = "rdil_tests"))]
        #[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__rdil_tests"))]
        static __RDIL_ENTRY: $crate::registry::Entry = $crate::registry::Entry(&__RDIL_DESC);
    };
}

/// A test: `rdil_test!(Suite, name, { body });`
#[macro_export]
macro_rules! rdil_test {
    ($suite:ident, $name:ident, $body:block) => {
        const _: () = {
            fn __rdil_body() $body
            $crate::__rdil_register!(stringify!($suite), stringify!($name), $crate::registry::TestKind::Plain(__rdil_body));
        };
    };
}

/// A benchmark: its body runs `bench_loop!({ ... })`.
#[macro_export]
macro_rules! rdil_bench {
    ($suite:ident, $name:ident, $body:block) => {
        const _: () = {
            fn __rdil_body() $body
            $crate::__rdil_register!(stringify!($suite), stringify!($name), $crate::registry::TestKind::Bench(__rdil_body));
        };
    };
}

/// A test per data row. The row type needs a `tag` field (`&str` or `String`).
#[macro_export]
macro_rules! rdil_test_rows {
    ($suite:ident, $name:ident, $Row:ty, [$($row:expr),* $(,)?], |$r:ident| $body:block) => {
        const _: () = {
            fn __rdil_rows() -> Vec<$Row> { vec![$($row),*] }
            fn __rdil_tags() -> Vec<String> { __rdil_rows().iter().map(|r| r.tag.to_string()).collect() }
            #[allow(unused_variables)]
            fn __rdil_body($r: &$Row) $body
            fn __rdil_run(i: usize) { let rows = __rdil_rows(); __rdil_body(&rows[i]) }
            $crate::__rdil_register!(
                stringify!($suite), stringify!($name),
                $crate::registry::TestKind::Rows { tags: __rdil_tags, run: __rdil_run });
        };
    };
}

/// A test on a fixture (`impl Fixture for F`): `rdil_test_f!(F, name, |f| { ... });`
#[macro_export]
macro_rules! rdil_test_f {
    ($F:ident, $name:ident, |$f:ident| $body:block) => {
        const _: () = {
            #[allow(unused_variables)]
            fn __rdil_body($f: &mut $F) $body
            fn __rdil_run() { $crate::run_fixture::<$F>(__rdil_body) }
            fn __rdil_init_suite() { <$F as $crate::Fixture>::init_suite() }
            fn __rdil_cleanup_suite() { <$F as $crate::Fixture>::cleanup_suite() }
            $crate::__rdil_register!(
                stringify!($F), stringify!($name),
                $crate::registry::TestKind::Fixture {
                    run: __rdil_run, init_suite: __rdil_init_suite, cleanup_suite: __rdil_cleanup_suite });
        };
    };
}

/// Hooks for a suite of plain tests, each an `Option<fn()>`:
/// `rdil_suite_hooks!(Suite, Some(open_db), None, Some(reset), None);`
#[macro_export]
macro_rules! rdil_suite_hooks {
    ($suite:ident, $init_suite:expr, $cleanup_suite:expr, $init:expr, $cleanup:expr) => {
        const _: () = {
            $crate::__rdil_register!(
                stringify!($suite), "",
                $crate::registry::TestKind::Hooks {
                    init_suite: $init_suite, cleanup_suite: $cleanup_suite, init: $init, cleanup: $cleanup });
        };
    };
}

/// Makes a warning or error logged by the suite fail its test, from the start.
#[macro_export]
macro_rules! rdil_fail_on_warning {
    ($suite:ident) => {
        const _: () = {
            $crate::__rdil_register!(stringify!($suite), "", $crate::registry::TestKind::FailOnWarning);
        };
    };
}

/// A test program's `main`, for a `[[test]]` with `harness = false`.
#[macro_export]
macro_rules! rdil_test_main {
    () => {
        fn main() {
            std::process::exit($crate::main())
        }
    };
}

// ---- the checks ---------------------------------------------------------------------

#[doc(hidden)]
#[macro_export]
macro_rules! __rdil_loc {
    () => {
        $crate::Loc { file: file!(), line: line!() }
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __rdil_compare {
    ($a:expr, $b:expr) => {{
        #[allow(unused_imports)]
        use $crate::show::{EqFuzzy as _, EqPlain as _, ShowDebug as _, ShowExact as _, ShowNone as _};
        let (__a, __b) = (&$a, &$b);
        let __ok = (&&$crate::show::Pair(__a, __b)).eq_it();
        if __ok && $crate::runner::quiet_pass() {
            true
        } else {
            $crate::runner::compared(
                __ok,
                stringify!($a),
                stringify!($b),
                &(&&&$crate::show::Probe(__a)).show_it(),
                &(&&&$crate::show::Probe(__b)).show_it(),
                $crate::__rdil_loc!(),
            )
        }
    }};
}

#[doc(hidden)]
#[macro_export]
macro_rules! __rdil_near {
    ($a:expr, $b:expr, $eps:expr) => {{
        #[allow(unused_imports)]
        use $crate::show::{ShowDebug as _, ShowExact as _, ShowNone as _};
        let (__a, __b) = (&$a, &$b);
        let __ok = ((*__a as f64) - (*__b as f64)).abs() <= ($eps as f64);
        if __ok && $crate::runner::quiet_pass() {
            true
        } else {
            $crate::runner::compared_near(
                __ok,
                stringify!($a),
                stringify!($b),
                &(&&&$crate::show::Probe(__a)).show_it(),
                &(&&&$crate::show::Probe(__b)).show_it(),
                $eps as f64,
                $crate::__rdil_loc!(),
            )
        }
    }};
}

#[doc(hidden)]
#[macro_export]
macro_rules! __rdil_order {
    ($op:tt, $words:expr, $a:expr, $b:expr) => {{
        #[allow(unused_imports)]
        use $crate::show::{ShowDebug as _, ShowExact as _, ShowNone as _};
        let (__a, __b) = (&$a, &$b);
        let __ok = *__a $op *__b;
        if __ok && $crate::runner::quiet_pass() {
            true
        } else {
            $crate::runner::ordered(
                __ok,
                $words,
                stringify!($a),
                stringify!($b),
                &(&&&$crate::show::Probe(__a)).show_it(),
                &(&&&$crate::show::Probe(__b)).show_it(),
                $crate::__rdil_loc!(),
            )
        }
    }};
}

/// Fails the test and stops it unless `cond` holds.
#[macro_export]
macro_rules! verify {
    ($cond:expr) => {
        if !$crate::runner::verify($cond, stringify!($cond), None, $crate::__rdil_loc!()) {
            return;
        }
    };
}

/// `verify!` with a message.
#[macro_export]
macro_rules! verify2 {
    ($cond:expr, $msg:expr) => {
        if !$crate::runner::verify($cond, stringify!($cond), Some(AsRef::<str>::as_ref(&$msg)), $crate::__rdil_loc!()) {
            return;
        }
    };
}

/// Fails the test and stops it unless `actual == expected` (floats fuzzily).
#[macro_export]
macro_rules! compare {
    ($a:expr, $b:expr) => {
        if !$crate::__rdil_compare!($a, $b) {
            return;
        }
    };
}

#[macro_export]
macro_rules! compare_near {
    ($a:expr, $b:expr, $eps:expr) => {
        if !$crate::__rdil_near!($a, $b, $eps) {
            return;
        }
    };
}

#[macro_export]
macro_rules! compare_lt {
    ($a:expr, $b:expr) => {
        if !$crate::__rdil_order!(<, "less than", $a, $b) {
            return;
        }
    };
}
#[macro_export]
macro_rules! compare_le {
    ($a:expr, $b:expr) => {
        if !$crate::__rdil_order!(<=, "less than or equal to", $a, $b) {
            return;
        }
    };
}
#[macro_export]
macro_rules! compare_gt {
    ($a:expr, $b:expr) => {
        if !$crate::__rdil_order!(>, "greater than", $a, $b) {
            return;
        }
    };
}
#[macro_export]
macro_rules! compare_ge {
    ($a:expr, $b:expr) => {
        if !$crate::__rdil_order!(>=, "greater than or equal to", $a, $b) {
            return;
        }
    };
}
#[macro_export]
macro_rules! compare_ne {
    ($a:expr, $b:expr) => {
        if !$crate::__rdil_order!(!=, "different from", $a, $b) {
            return;
        }
    };
}

/// Reports a failure unless `cond` holds, and carries on.
#[macro_export]
macro_rules! expect {
    ($cond:expr) => {
        let _ = $crate::runner::verify($cond, stringify!($cond), None, $crate::__rdil_loc!());
    };
}
#[macro_export]
macro_rules! expect2 {
    ($cond:expr, $msg:expr) => {
        let _ = $crate::runner::verify($cond, stringify!($cond), Some(AsRef::<str>::as_ref(&$msg)), $crate::__rdil_loc!());
    };
}
#[macro_export]
macro_rules! expect_compare {
    ($a:expr, $b:expr) => {
        let _ = $crate::__rdil_compare!($a, $b);
    };
}
#[macro_export]
macro_rules! expect_near {
    ($a:expr, $b:expr, $eps:expr) => {
        let _ = $crate::__rdil_near!($a, $b, $eps);
    };
}
#[macro_export]
macro_rules! expect_lt {
    ($a:expr, $b:expr) => {
        let _ = $crate::__rdil_order!(<, "less than", $a, $b);
    };
}
#[macro_export]
macro_rules! expect_le {
    ($a:expr, $b:expr) => {
        let _ = $crate::__rdil_order!(<=, "less than or equal to", $a, $b);
    };
}
#[macro_export]
macro_rules! expect_gt {
    ($a:expr, $b:expr) => {
        let _ = $crate::__rdil_order!(>, "greater than", $a, $b);
    };
}
#[macro_export]
macro_rules! expect_ge {
    ($a:expr, $b:expr) => {
        let _ = $crate::__rdil_order!(>=, "greater than or equal to", $a, $b);
    };
}
#[macro_export]
macro_rules! expect_ne {
    ($a:expr, $b:expr) => {
        let _ = $crate::__rdil_order!(!=, "different from", $a, $b);
    };
}

/// Keeps the loop turning until `cond` holds or the time is up (5 s, or `ms`), then
/// checks it once more as `verify!` does.
#[macro_export]
macro_rules! try_verify {
    ($cond:expr) => {
        $crate::try_verify!($cond, 5000)
    };
    ($cond:expr, $ms:expr) => {
        $crate::wait_until(|| $cond, $ms);
        $crate::verify!($cond);
    };
}

#[macro_export]
macro_rules! try_compare {
    ($a:expr, $b:expr) => {
        $crate::try_compare!($a, $b, 5000)
    };
    ($a:expr, $b:expr, $ms:expr) => {
        $crate::wait_until(
            || {
                #[allow(unused_imports)]
                use $crate::show::{EqFuzzy as _, EqPlain as _};
                (&&$crate::show::Pair(&$a, &$b)).eq_it()
            },
            $ms,
        );
        $crate::compare!($a, $b);
    };
}

/// The next check is a known failure in row `row` ("" for every row): XFAIL when it
/// fails, XPASS (a failure) when it passes. The test goes on.
#[macro_export]
macro_rules! expect_fail {
    ($row:expr, $why:expr) => {
        $crate::runner::expect_fail($row, $why, false, $crate::__rdil_loc!())
    };
}

/// ...and the test stops after the known failure.
#[macro_export]
macro_rules! expect_fail_abort {
    ($row:expr, $why:expr) => {
        $crate::runner::expect_fail($row, $why, true, $crate::__rdil_loc!())
    };
}

/// Skips the rest of the test.
#[macro_export]
macro_rules! skip {
    ($why:expr) => {{
        $crate::runner::skip(&$why, $crate::__rdil_loc!());
        return;
    }};
}

/// Fails the test and stops it.
#[macro_export]
macro_rules! fail {
    ($msg:expr) => {{
        $crate::runner::fail(&$msg, $crate::__rdil_loc!());
        return;
    }};
}

/// An INFO line in the current test.
#[macro_export]
macro_rules! note {
    ($text:expr) => {
        $crate::runner::note(&$text, $crate::__rdil_loc!())
    };
}

/// The test fails unless a line at `level` matching `pattern` (anywhere in it) is logged
/// before it ends. The line matched is swallowed, not printed.
#[macro_export]
macro_rules! expect_log {
    ($level:ident, $pattern:expr) => {
        $crate::runner::expect_log($crate::Level::$level, &$pattern, true, $crate::__rdil_loc!())
    };
}

/// ...the whole text given exactly.
#[macro_export]
macro_rules! expect_log_text {
    ($level:ident, $text:expr) => {
        $crate::runner::expect_log($crate::Level::$level, &$text, false, $crate::__rdil_loc!())
    };
}

/// Repeats `body` until the timing is stable; in an `rdil_bench!`.
#[macro_export]
macro_rules! bench_loop {
    ($body:block) => {{
        let mut __rdil_bench = $crate::BenchLoop::new($crate::__rdil_loc!());
        while __rdil_bench.step() $body
    }};
}
