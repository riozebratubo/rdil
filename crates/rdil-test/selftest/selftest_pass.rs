// rdil Test's own suite, the passing half (DIL's dil/test/selftest/selftest_pass.cpp):
// every check, in every form, passing; rows, fixtures, suite hooks, benchmarks, Spy,
// wait_until, the log checks and show()/equal(). It must exit 0. selftest_fail.rs is
// the other half. tests/selftest.rs runs both.

// The checks are tested on deliberately trivial and failing expressions.
#![allow(clippy::eq_op, clippy::bool_comparison, clippy::bool_assert_comparison, clippy::approx_constant, clippy::nonminimal_bool, clippy::overly_complex_bool_expr, clippy::diverging_sub_expression, unreachable_code)]

use rdil_core::log;
use rdil_core::signal::Signal;
use rdil_test::show::{Show, fuzzy_f32, fuzzy_f64, show_f64};
use rdil_test::*;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

#[derive(PartialEq, Debug, Clone)]
struct Point {
    x: i32,
    y: i32,
}
impl Show for Point {
    fn show(&self) -> String {
        format!("Point({}, {})", self.x, self.y)
    }
}

#[derive(PartialEq, Debug)]
struct OnlyDebug(i32);

#[derive(PartialEq)]
struct Opaque(i32);

#[derive(PartialEq, Debug, Clone, Copy)]
enum Mode {
    A = 3,
}

// -------------------------------------------------------------------------------

rdil_test!(Checks, verify_forms, {
    verify!(1 + 1 == 2);
    verify2!(true, "never shown");
    verify2!(true, String::from("never shown either"));
    expect!(true);
    expect2!(true, "no");
    verify!(!rdil_test::failed());
});

rdil_test!(Checks, compare_forms, {
    compare!(2 + 2, 4);
    compare!(String::from("a"), "a");
    compare!("a", String::from("a"));
    compare!(3u32, 3);
    compare!(-1i64, -1);
    compare!(0.1 + 0.2, 0.3); // fuzzy
    compare!(1.0f32 / 3.0, 0.3333333f32);
    compare!(0.0, 1e-13); // zero within 1e-12
    compare!(f64::NAN, f64::NAN);
    compare!(vec![1, 2], vec![1, 2]);
    compare!(vec![0.1 + 0.2], vec![0.3]);
    compare!(vec![String::from("a")], vec!["a"]);
    compare!(Point { x: 1, y: 2 }, Point { x: 1, y: 2 });
    compare!(OnlyDebug(1), OnlyDebug(1));
    compare!(Opaque(1), Opaque(1));
    compare!(Mode::A, Mode::A);
    compare!(Some(5), Some(5));
    compare_near!(1.0, 1.05, 0.1);
    compare_lt!(1, 2);
    compare_le!(2, 2);
    compare_gt!(3, 2);
    compare_ge!(3, 3);
    compare_ne!(1, 2);
    compare_ne!(String::from("a"), "b");
    expect_compare!(1, 1);
    expect_near!(1.0, 1.0, 0.0);
    expect_lt!(1, 2);
    expect_le!(1, 1);
    expect_gt!(2, 1);
    expect_ge!(1, 1);
    expect_ne!(1, 2);
});

rdil_test!(Checks, skip_after_passing_checks, {
    verify!(true);
    skip!("skipping is not failing");
});

rdil_test!(Checks, expect_fail_then_xfail, {
    expect_fail!("", "a known bug, reported as XFAIL");
    compare!(1, 2);
    compare!(1, 1); // the expectation was used up; this one is ordinary
});

// -------------------------------------------------------------------------------

struct NumberRow {
    tag: &'static str,
    input: i32,
    want: i32,
}

rdil_test_rows!(Rows, doubles, NumberRow, [
    NumberRow { tag: "zero", input: 0, want: 0 },
    NumberRow { tag: "one", input: 1, want: 2 },
    NumberRow { tag: "neg", input: -2, want: -4 },
], |row| {
    compare!(row.input * 2, row.want);
});

struct TextRow {
    tag: String,
    input: String,
}

rdil_test_rows!(Rows, string_tags, TextRow, [
    TextRow { tag: "a b".into(), input: "x".into() },
    TextRow { tag: "c".into(), input: "y".into() },
], |row| {
    compare!(row.input.len(), 1);
});

rdil_test!(Rows, expect_fail_in_one_row_only, {
    for i in 0..2 {
        set_row(if i == 1 { "second" } else { "first" });
        expect_fail!("second", "only the second row is expected to fail");
        compare!(i, 0);
    }
});

// -------------------------------------------------------------------------------

static FIXTURE_SUITE_UP: AtomicBool = AtomicBool::new(false);
static FIXTURE_INITS: AtomicI32 = AtomicI32::new(0);
static FIXTURE_CLEANUPS: AtomicI32 = AtomicI32::new(0);

#[derive(Default)]
struct Counted {
    value: i32,
}

impl Fixture for Counted {
    fn init(&mut self) {
        FIXTURE_INITS.fetch_add(1, Ordering::SeqCst);
        self.value = 42;
    }
    fn cleanup(&mut self) {
        FIXTURE_CLEANUPS.fetch_add(1, Ordering::SeqCst);
    }
    fn init_suite() {
        FIXTURE_SUITE_UP.store(true, Ordering::SeqCst);
    }
    fn cleanup_suite() {
        FIXTURE_SUITE_UP.store(false, Ordering::SeqCst);
    }
}

rdil_test_f!(Counted, init_ran, |f| {
    compare!(f.value, 42);
    verify!(FIXTURE_SUITE_UP.load(Ordering::SeqCst));
    compare!(FIXTURE_INITS.load(Ordering::SeqCst), FIXTURE_CLEANUPS.load(Ordering::SeqCst) + 1);
    f.value = 7;
});

rdil_test_f!(Counted, fresh_fixture_each_test, |f| {
    compare!(f.value, 42);
    verify!(FIXTURE_SUITE_UP.load(Ordering::SeqCst));
});

// -------------------------------------------------------------------------------

static HOOK_INIT: AtomicI32 = AtomicI32::new(0);
fn hooks_init() {
    HOOK_INIT.fetch_add(1, Ordering::SeqCst);
}

rdil_suite_hooks!(Hooks, None, None, Some(hooks_init), None);

rdil_test!(Hooks, init_before_each, {
    verify!(HOOK_INIT.load(Ordering::SeqCst) >= 1);
});

// -------------------------------------------------------------------------------

rdil_test!(Show, values, {
    compare!(1.show(), "1");
    compare!((-7i64).show(), "-7");
    compare!(true.show(), "true");
    compare!('x'.show(), "'x'");
    compare!('\n'.show(), "'\\n'");
    compare!(0.1.show(), "0.1");
    compare!((1.0f64 / 3.0).show(), "0.3333333333333333");
    compare!(0.5f32.show(), "0.5");
    compare!(String::from("a\"b").show(), "\"a\\\"b\"");
    compare!("tab\there".show(), "\"tab\\there\"");
    compare!(vec![1, 2, 3].show(), "[1, 2, 3]");
    compare!(None::<i32>.show(), "nullopt");
    compare!(Some(5).show(), "5");
    compare!((1, String::from("a")).show(), "(1, \"a\")");
    compare!((1, 2.5, false).show(), "(1, 2.5, false)");
    compare!(Point { x: 3, y: 4 }.show(), "Point(3, 4)");
    compare!(f64::INFINITY.show(), "inf");
    compare!(String::from("é").show(), "\"é\""); // UTF-8 passes through
    compare!(show_f64(1e21), "1e+21");
});

rdil_test!(Show, fuzzy_equal, {
    verify!(fuzzy_f64(1.0, 1.0 + 1e-14));
    verify!(!fuzzy_f64(1.0, 1.0 + 1e-9));
    verify!(fuzzy_f64(0.0, -0.0));
    verify!(!fuzzy_f64(0.0, 1e-9));
    verify!(!fuzzy_f64(f64::INFINITY, f64::NEG_INFINITY));
    verify!(fuzzy_f32(1.0, 1.000001));
    verify!(!fuzzy_f32(1.0, 1.001));
});

// -------------------------------------------------------------------------------

rdil_test!(Spy, records_and_disconnects, {
    let mut cx = ();
    let mut sig: Signal<(), (i32, String)> = Signal::new();
    {
        let spy = Spy::new(&mut sig);
        sig.emit(&mut cx, &(1, "one".into()));
        sig.emit(&mut cx, &(2, "two".into()));
        compare!(spy.count(), 2);
        compare!(spy.at(0).0, 1);
        compare!(spy.at(1).1, "two");
        let all = spy.take();
        compare!(all[0].1, "one");
        compare!(spy.count(), 0);
    }
    verify!(!sig.connected());
});

rdil_test!(Loop, wait_until_a_thread, {
    static DONE: AtomicBool = AtomicBool::new(false);
    let t = std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_millis(20));
        DONE.store(true, Ordering::SeqCst);
    });
    let got = wait_until(|| DONE.load(Ordering::SeqCst), 5000);
    t.join().unwrap();
    verify!(got);
    try_verify!(DONE.load(Ordering::SeqCst), 100);
    try_compare!(DONE.load(Ordering::SeqCst), true);
});

rdil_test!(Loop, wait_until_times_out, {
    let t0 = std::time::Instant::now();
    verify!(!wait_until(|| false, 30));
    compare_ge!(t0.elapsed().as_millis(), 30);
});

// -------------------------------------------------------------------------------

rdil_test!(Log, expect_log_swallows_the_line, {
    expect_log!(Warning, "disk [0-9]+ is full");
    expect_log_text!(Error, "exact text, (with) regex characters.*");
    log::warning("app", "disk 3 is full");
    log::error("app", "exact text, (with) regex characters.*");
});

rdil_test!(Log, from_another_thread, {
    expect_log!(Info, "^from a worker$");
    std::thread::spawn(|| log::info("worker", "from a worker")).join().unwrap();
});

rdil_fail_on_warning!(StrictLog);

rdil_test!(StrictLog, expected_warning_does_not_fail, {
    expect_log!(Warning, "allowed");
    log::warning("app", "this one is allowed");
    log::info("app", "info lines never fail a strict suite");
});

rdil_bench!(Bench, adds, {
    let mut n = 0u64;
    bench_loop!({
        n = std::hint::black_box(n + 1);
    });
    verify!(n > 0);
});

rdil_test_main!();
