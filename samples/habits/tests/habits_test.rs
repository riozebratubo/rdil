//! Habits' tests (DIL's tst_days.cpp, tst_habit_row.cpp and habit_row.test.dil, one
//! program as DIL's habits_tests): the calendar arithmetic and the streaks as plain
//! functions, and ui/habit_row.dil driven headless -- from Rust through
//! rdil_test::screen::Screen, for a test that wants Rust state set up first, and from the
//! TestCase beside it, which rdilc registers with the component.

#![allow(warnings, clippy::all)]

include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));

#[path = "../src/days.rs"]
mod days;

use days::*;
use habit_row::HabitRow;
use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, rdil_test, rdil_test_main, verify};

// ---- src/days: the calendar arithmetic and the streaks (tst_days.cpp) ----

rdil_test!(Days, civil_round_trip, {
    compare!(days_from_civil(1970, 1, 1), 0);
    compare!(iso_date(days_from_civil(2026, 10, 19)), "2026-10-19");
    compare!(iso_date(days_from_civil(2024, 2, 29) + 1), "2024-03-01"); // a leap year
    compare!(iso_date(days_from_civil(2025, 12, 31) + 1), "2026-01-01");
});

rdil_test!(Days, weekday, {
    compare!(weekday(0), 4); // 1970-01-01, a Thursday
    compare!(weekday(days_from_civil(2026, 10, 19)), 1); // a Monday
    compare!(weekday(-1), 3); // before 1970 too
});

rdil_test!(Streaks, empty_is_zero, {
    compare!(streak(&[], 100), 0);
    compare!(best_streak(&[]), 0);
});

rdil_test!(Streaks, counts_back_from_today, {
    let done = [95, 97, 98, 99, 100];
    compare!(streak(&done, 100), 4);
});

rdil_test!(Streaks, yesterday_keeps_it_alive, {
    // Not done yet today: the streak that reached yesterday still counts...
    let done = [98, 99];
    compare!(streak(&done, 100), 2);
    // ...but one that stopped the day before is broken.
    compare!(streak(&done, 101), 0);
});

rdil_test!(Streaks, best_is_the_longest_run, {
    compare!(best_streak(&[1, 2, 3, 10, 11, 20, 21, 22, 23]), 4);
    compare!(best_streak(&[5]), 1);
});

// ---- ui/habit_row.dil from Rust (tst_habit_row.cpp) ----

rdil_test!(HabitRowScreen, check_box_says_check, {
    let opts = ScreenOptions { width: 360.0, height: 120.0, ..ScreenOptions::default() };
    let mut s: Screen<HabitRow> = Screen::with(opts);
    s.call_with(|k, cx, c| k.set_name(cx, c, "Walk".to_string()));
    s.settle(2000); // frames until nothing moves
    let checks = s.spy("check"); // the component's own callback
    let opens = s.spy("open");
    s.tap("CheckBox");
    compare!(checks.count(), 1);
    compare!(opens.count(), 0);
});

rdil_test!(HabitRowScreen, streak_line_follows_the_streak, {
    let mut s: Screen<HabitRow> = Screen::with(ScreenOptions::default());
    s.call_with(|k, cx, c| k.set_name(cx, c, "Read".to_string()));
    s.settle(2000);
    compare!(s.text("Label:nth(1)"), "No streak yet");
    s.call_with(|k, cx, c| k.set_streak(cx, c, 12));
    s.settle(2000); // one frame recomputes what reads it
    compare!(s.text("Label:nth(1)"), "12 day(s) in a row");
});

rdil_test_main!();
