//! Steps 1 and 2 of docs/TESTING.md: the business layer on its own (DIL's split_test.cpp).
//! No screen, no database, no runtime: this program links split.rs and rdil-test, and
//! starts in a few milliseconds.

use rdil_test::{Fixture, bench_loop, compare, compare_ge, compare_le, expect_compare, expect_le, rdil_bench, rdil_test, rdil_test_f, rdil_test_main, rdil_test_rows, verify, verify2};
use testingguide_tests::split::{self, Bill, Split};

// ---- step 1: one test ------------------------------------------------------------

rdil_test!(Split, even_split, {
    let s = split::compute(&Bill { cents: 1200, people: 2, tip_percent: 10 }); // 12.00, two people, 10 %
    compare!(s.tip_cents, 120);
    compare!(s.total_cents, 1320);
    compare!(s.shares.len(), 2);
    compare!(s.shares[0], 660);
    compare!(s.shares[1], 660);
});

// ---- step 2: more checks, rows, a helper -------------------------------------------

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

rdil_test!(Split, zero_people_counts_as_one, {
    let s = split::compute(&Bill { cents: 500, people: 0, tip_percent: 0 });
    compare!(s.shares.len(), 1);
    compare!(s.shares[0], 500);
});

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

struct FormatRow {
    tag: &'static str,
    cents: i64,
    want: &'static str,
}

const fn f(tag: &'static str, cents: i64, want: &'static str) -> FormatRow {
    FormatRow { tag, cents, want }
}

rdil_test_rows!(
    Split,
    format_cents,
    FormatRow,
    [f("zero", 0, "0.00"), f("cents", 5, "0.05"), f("dimes", 50, "0.50"), f("whole", 1200, "12.00"), f("negative", -705, "-7.05")],
    |row| {
        compare!(split::format_cents(row.cents), row.want.to_string());
    }
);

rdil_test!(Split, share_text, {
    compare!(split::share_text("12", 2, 10), "6.60 each".to_string());
    compare!(split::share_text("10", 3, 10), "3.67 for 2, 3.66 for 1".to_string());
    compare!(split::share_text("abc", 2, 10), String::new());
    compare!(split::share_text("12", 0, 10), String::new());
});

// ---- printing a type of the app's own -------------------------------------------

/// What a failing compare! prints for a Split (DIL's dil_show): rdil-test's `Show`.
fn show(s: &Split) -> String {
    format!("Split{{tip {}, total {}, shares {:?}}}", split::format_cents(s.tip_cents), split::format_cents(s.total_cents), s.shares)
}

rdil_test!(Split, a_message_that_says_what_it_was, {
    let s = split::compute(&Bill { cents: 999, people: 2, tip_percent: 0 });
    verify2!(s.shares[0] - s.shares[s.shares.len() - 1] <= 1, format!("uneven: {}", show(&s)));
    compare!(show(&s), "Split{tip 0.00, total 9.99, shares [500, 499]}".to_string());
});

// ---- a fixture ----------------------------------------------------------------------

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

rdil_test_f!(BigBill, every_share_is_within_a_cent, |f| {
    let s = split::compute(&f.bill);
    compare_le!(s.shares[0] - s.shares[s.shares.len() - 1], 1);
    compare_ge!(s.shares[s.shares.len() - 1], s.total_cents / 7);
});

// ---- a benchmark ----------------------------------------------------------------------

rdil_bench!(Split, compute_many, {
    let mut sink = 0i64;
    bench_loop!({
        for i in 1..=100i64 {
            sink += split::compute(&Bill { cents: 1000 + i, people: (i % 9 + 1) as i32, tip_percent: 10 }).total_cents;
        }
    });
    verify!(sink > 0);
});

rdil_test_main!();
