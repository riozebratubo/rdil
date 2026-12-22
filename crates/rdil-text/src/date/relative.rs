//! "3 days ago", "tomorrow", "1:02:03": relative time and durations in the active
//! language (DIL's dil_date_relative.cpp).
//!
//! The phrases are CLDR's (what Intl.RelativeTimeFormat says with numeric "auto"): a
//! registered locale's when there is one for the language, else those of the six built-in
//! languages (tables::relative_builtin); English for any other.

use super::{Date, lang, native_digits, now, num, pad_to};
use crate::tables::relative_builtin::BUILTIN;

const SECOND: usize = 0;
const MINUTE: usize = 1;
const HOUR: usize = 2;
const DAY: usize = 3;
const WEEK: usize = 4;
const MONTH: usize = 5;
const YEAR: usize = 6;

struct Table {
    relative: &'static [Option<&'static str>; 84],
    words: &'static [Option<&'static str>; 35],
    plural: fn(i64) -> u8,
    group: &'static str,
    primary: usize,
    secondary: usize,
    min_grouping: usize,
}

fn table() -> Table {
    let l = lang();
    if let Some(d) = l.loc {
        return Table {
            relative: d.relative,
            words: d.relative_words,
            plural: d.plural,
            group: d.group,
            primary: d.group_primary as usize,
            secondary: d.group_secondary as usize,
            min_grouping: d.min_grouping as usize,
        };
    }
    let b = BUILTIN.iter().rev().find(|r| l.code.len() >= 2 && l.code[..2] == r.tag[..2]).unwrap_or(&BUILTIN[0]);
    Table {
        relative: b.relative,
        words: b.relative_words,
        plural: b.plural,
        group: b.group,
        primary: 3,
        secondary: 3,
        min_grouping: b.min_grouping as usize,
    }
}

fn unit_of(u: &str) -> Option<usize> {
    const NAMES: [&str; 7] = ["second", "minute", "hour", "day", "week", "month", "year"];
    NAMES.iter().position(|n| u == *n || u.strip_suffix('s') == Some(n))
}

/// A count as the language writes it in a sentence: CLDR's grouping (Spanish and Italian
/// group only from five digits, French with a narrow no-break space, Hindi in twos after
/// the first three) and its digits.
fn count_text(t: &Table, count: i64) -> String {
    let ascii = num(count);
    let len = ascii.len();
    let mut out = String::new();
    if t.primary == 0 || t.group.is_empty() || len < t.primary + t.min_grouping.max(1) {
        out = ascii;
    } else {
        // where each group starts, from the right: `primary` digits, then `secondary`
        let step = if t.secondary > 0 { t.secondary } else { t.primary };
        let mut cuts = Vec::new();
        let mut at = len as isize - t.primary as isize;
        while at > 0 {
            cuts.push(at as usize);
            at -= step as isize;
        }
        for (i, c) in ascii.chars().enumerate() {
            if cuts.last() == Some(&i) {
                out += t.group;
                cuts.pop();
            }
            out.push(c);
        }
    }
    native_digits(&out)
}

fn phrase(unit: usize, value: i64) -> String {
    let t = table();
    // -2..2 where the language has a word for it: "yesterday", "next week"
    if (-2..=2).contains(&value)
        && let Some(w) = t.words[unit * 5 + (2 + value) as usize]
    {
        return w.into();
    }
    let count = value.abs();
    let cat = (t.plural)(count.min(2_000_000_000)) as usize;
    let row = &t.relative[unit * 12 + if value < 0 { 6 } else { 0 }..];
    let Some(p) = row[cat].or(row[5]) else { return String::new() };
    p.replacen("{0}", &count_text(&t, count), 1)
}

/// Intl.RelativeTimeFormat: "in 3 days", "yesterday", in the active language. `unit` is
/// second, minute, hour, day, week, month or year (or the plural); "" for any other.
pub fn format_relative(value: i32, unit: &str) -> String {
    unit_of(unit).map_or_else(String::new, |u| phrase(u, value as i64))
}

/// "3 days ago" / "in 2 hours" / "now": `d` against now.
pub fn relative(d: &Date) -> String {
    relative_to(d, &now())
}

/// ...against `base`: seconds under a minute are "now"; then minutes, hours (the same
/// day, or under six hours), days (under a week), weeks (the same month), months (under
/// a year) and years.
pub fn relative_to(d: &Date, base: &Date) -> String {
    if !d.valid() || !base.valid() {
        return String::new();
    }
    let ms = base.ms_to(d); // positive: d is later
    let abs = ms.abs();
    let on = base.to_zone(d.zone);
    let days = on.days_to(d);
    let sign = if ms < 0 { -1 } else { 1 };
    if abs < 60_000 {
        return phrase(SECOND, 0); // "now"
    }
    if abs < 45 * 60_000 {
        return phrase(MINUTE, sign * (abs / 60_000));
    }
    if days == 0 || abs < 6 * 3_600_000 {
        return phrase(HOUR, sign * (abs / 3_600_000).max(1));
    }
    if days.abs() < 7 {
        return phrase(DAY, days as i64);
    }
    let months = on.months_to(d);
    if months == 0 {
        return phrase(WEEK, (days / 7) as i64);
    }
    if months > -12 && months < 12 {
        return phrase(MONTH, months as i64);
    }
    phrase(YEAR, (months / 12) as i64)
}

/// "4:05", "1:02:03": a duration in whole seconds, hours only when there are any.
pub fn format_duration(ms: i64) -> String {
    let neg = ms < 0;
    let a = (ms / 1000).abs(); // whole seconds
    let (h, m, s) = (a / 3600, a / 60 % 60, a % 60);
    let mut text = String::with_capacity(12);
    if neg && (h > 0 || a > 0) {
        text.push('-');
    }
    if h > 0 {
        text += &num(h);
        text.push(':');
        pad_to(&mut text, m, 2);
    } else {
        text += &num(m);
    }
    text.push(':');
    pad_to(&mut text, s, 2);
    native_digits(&text)
}
