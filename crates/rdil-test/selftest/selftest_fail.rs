// rdil Test's own suite, the failing half (DIL's selftest_fail.cpp): every check
// failing, in a known way. tests/selftest.rs runs it and compares what it prints (and
// its JUnit, TAP and JSON) with tests/expected/, and its exit code with the number of
// tests that must fail. Adding a line above a check moves its Loc: rewrite the expected
// files with RDIL_UPDATE_EXPECTED=1 and review the diff.

// The checks are tested on deliberately trivial and failing expressions.
#![allow(clippy::eq_op, clippy::bool_comparison, clippy::bool_assert_comparison, clippy::approx_constant, clippy::nonminimal_bool, clippy::overly_complex_bool_expr, clippy::diverging_sub_expression, unreachable_code)]

use rdil_core::log;
use rdil_test::*;
use std::sync::atomic::{AtomicI32, Ordering};

#[derive(PartialEq)]
struct Opaque(i32);

fn helper_that_fails() {
    expect_compare!(1, 2);
}

rdil_test!(Fail, verify, {
    verify!(1 + 1 == 3);
    verify!(false); // never reached
});

rdil_test!(Fail, verify2, {
    verify2!(false, "the message says why");
});

rdil_test!(Fail, compare_ints, {
    compare!(2 + 2, 5);
});

rdil_test!(Fail, compare_strings, {
    let got = String::from("line\none \"quoted\"");
    compare!(got, "line\ntwo");
});

rdil_test!(Fail, compare_doubles, {
    compare!(0.1 + 0.2, 0.30001);
});

rdil_test!(Fail, compare_vectors, {
    compare!(vec![1, 2, 3], vec![1, 2]);
});

rdil_test!(Fail, compare_without_printer, {
    compare!(Opaque(1), Opaque(2));
});

rdil_test!(Fail, compare_near, {
    compare_near!(1.0, 1.5, 0.25);
});

rdil_test!(Fail, compare_lt, {
    compare_lt!(2, 1);
});

rdil_test!(Fail, compare_ne, {
    compare_ne!(String::from("same"), "same");
});

rdil_test!(Fail, expect_carries_on, {
    expect!(false);
    expect_compare!(1, 2);
    expect_ge!(1, 2);
    expect_near!(0.0, 1.0, 0.5);
    compare!(3, 3); // still reached
    fail!("and then an explicit failure");
});

rdil_test!(Fail, helper_then_failed, {
    helper_that_fails();
    if rdil_test::failed() {
        return;
    }
    fail!("not reached: failed() said so");
});

rdil_test!(Fail, xpass, {
    expect_fail!("", "expected to fail, but it passes");
    compare!(1, 1);
});

rdil_test!(Fail, xfail_abort_stops_without_failing, {
    expect_fail_abort!("", "known; the rest is not run");
    verify!(false);
    fail!("not reached");
});

rdil_test!(Fail, try_compare_times_out, {
    let never = 0;
    try_compare!(never, 1, 20);
});

rdil_test!(Fail, unexpected_panic, {
    panic!("boom");
});

rdil_test!(Fail, expect_log_never_logged, {
    expect_log!(Warning, "never said");
    log::warning("app", "said something else"); // printed, not failing
});

rdil_test!(Fail, skip, {
    skip!("skipped on purpose");
});

// -------------------------------------------------------------------------------

struct Row {
    tag: &'static str,
    v: i32,
}

rdil_test_rows!(FailRows, one_row_fails, Row, [
    Row { tag: "good", v: 1 },
    Row { tag: "bad", v: 2 },
    Row { tag: "good2", v: 1 },
], |row| {
    compare!(row.v, 1);
});

rdil_test!(FailRows, looped_rows, {
    for i in 0..3 {
        set_row(&format!("row{i}"));
        compare!(i < 2, true);
    }
});

// -------------------------------------------------------------------------------

rdil_fail_on_warning!(FailStrict);

rdil_test!(FailStrict, warning_fails, {
    log::warning("app", "a warning nobody expected");
});

rdil_test!(FailStrict, error_fails, {
    log::error("app", "an error nobody expected");
});

// -------------------------------------------------------------------------------

static CLEANUPS: AtomicI32 = AtomicI32::new(0);

#[derive(Default)]
struct InitFails;
impl Fixture for InitFails {
    fn init(&mut self) {
        rdil_test::runner::fail("init() failed", Loc { file: file!(), line: line!() });
    }
    fn cleanup(&mut self) {
        CLEANUPS.fetch_add(1, Ordering::SeqCst);
    }
}

rdil_test_f!(InitFails, body_not_run, |f| {
    fail!("the body ran");
});

fn suite_init_fails() {
    fail!("initTestCase failed");
}
fn cleanup_fails() {
    fail!("cleanup() failed");
}
fn suite_init_skips() {
    skip!("the whole suite is skipped");
}

rdil_suite_hooks!(FailSuiteInit, Some(suite_init_fails), None, None, None);
rdil_test!(FailSuiteInit, not_run_a, {
    fail!("ran");
});
rdil_test!(FailSuiteInit, not_run_b, {
    fail!("ran");
});

rdil_suite_hooks!(SkipSuite, Some(suite_init_skips), None, None, None);
rdil_test!(SkipSuite, not_run_a, {
    fail!("ran");
});
rdil_test!(SkipSuite, not_run_b, {
    fail!("ran");
});

rdil_suite_hooks!(FailCleanup, None, None, None, Some(cleanup_fails));
rdil_test!(FailCleanup, passes_but_cleanup_fails, {
    verify!(true);
});

rdil_test!(Pass, one_that_passes, {
    verify!(true);
    log::info("app", "an info line, printed");
});

rdil_test_main!();
