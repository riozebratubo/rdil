//! Days and streaks: the arithmetic the app is about, with no database, no clock it cannot
//! be handed and no UI (DIL's src/days.h/.cpp). Everything here but today() is a pure
//! function, so tests/days_test.rs checks it without opening anything.

/// A calendar day in the phone's own time zone, as a count of days since 1970-01-01. Only
/// differences and order matter: today() - 1 is yesterday.
pub type Day = i32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Civil {
    pub y: i32,
    /// 1..12
    pub m: i32,
    /// 1..31
    pub d: i32,
}

// Howard Hinnant's days_from_civil and civil_from_days.

pub fn days_from_civil(y: i32, m: i32, d: i32) -> Day {
    let y = y - (m <= 2) as i32;
    let era = (if y >= 0 { y } else { y - 399 }) / 400;
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

pub fn civil(z: Day) -> Civil {
    let z = z + 719468;
    let era = (if z >= 0 { z } else { z - 146096 }) / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    Civil { y: yoe + era * 400 + (m <= 2) as i32, m, d }
}

/// "2026-10-19"
pub fn iso_date(day: Day) -> String {
    let c = civil(day);
    format!("{:04}-{:02}-{:02}", c.y, c.m, c.d)
}

/// 0 Sunday .. 6 Saturday
pub fn weekday(day: Day) -> i32 {
    ((day % 7) + 7 + 4) % 7 // day 0, 1970-01-01, was a Thursday
}

/// Today, by the phone's clock and time zone.
pub fn today() -> Day {
    let now = rdil_text::date::now();
    days_from_civil(now.year(), now.month() + 1, now.day())
}

/// How many days in a row it has been done, up to `today`. A streak that reached yesterday
/// is still alive until today is over. `done` is ascending, with no repeats.
pub fn streak(done: &[Day], today: Day) -> i32 {
    let Some(&last) = done.last() else { return 0 };
    let mut expect = if last == today { today } else { today - 1 };
    let mut n = 0;
    for &d in done.iter().rev() {
        if d != expect {
            break;
        }
        n += 1;
        expect -= 1;
    }
    n
}

/// The longest run there has ever been.
pub fn best_streak(done: &[Day]) -> i32 {
    let (mut best, mut run) = (0, 0);
    for i in 0..done.len() {
        run = if i > 0 && done[i] == done[i - 1] + 1 { run + 1 } else { 1 };
        best = best.max(run);
    }
    best
}
