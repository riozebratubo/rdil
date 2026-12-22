// rdil's dates against recorded answers: the port of DIL's
// an app's suite. Every month and weekday name, the long and short
// formats, the first day of the week, DayOfWeekRow's entries and MonthGrid's cells for en
// pt_BR es fr de it, read from tests/data/date/dates.txt (an earlier capture
// captures it), plus the calendar arithmetic.
//
//   cargo test -p rdil-text --test date_basic

use rdil_test::*;
use rdil_text::date::{self, Date, format};
use rdil_text::i18n;

/// A check with DIL's label.
macro_rules! ck {
    ($what:expr, $got:expr, $want:expr) => {{
        let g: String = ($got).to_string();
        let w: String = ($want).to_string();
        expect2!(g == w, format!("{}: got \"{}\", wanted \"{}\"", $what, g, w));
    }};
}

fn ymd(y: i32, m: i32, d: i32) -> Date {
    date::from_ymd(y, m, d, 0, 0, 0, 0)
}

/// 2026-09-21 14:05:09
fn when() -> Date {
    date::from_ymd(2026, 8, 21, 14, 5, 9, 0)
}

/// "|a|b|c|" -> ["a", "b", "c"]
fn fields(s: &str) -> Vec<String> {
    let s = s.strip_prefix('|').unwrap_or(s);
    let s = s.strip_suffix('|').unwrap_or(s);
    s.split('|').map(String::from).collect()
}

fn after_bar(rest: &str) -> Vec<String> {
    fields(&rest[rest.find('|').unwrap_or(0)..])
}

fn num(s: &str) -> i32 {
    let d: String = s.chars().take_while(|c| c.is_ascii_digit() || *c == '-').collect();
    d.parse().unwrap_or(0)
}

rdil_test!(DateRecords, names_formats_and_grids, {
    let path = std::env::var("RDIL_DATE_DATA").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/date").into())
        + "/dates.txt";
    let text = std::fs::read_to_string(&path);
    verify2!(text.is_ok(), format!("cannot read {path}"));
    let text = text.unwrap();
    let mut lines = 0;
    for line in text.lines() {
        let line = line.trim_end_matches('\r').trim_start_matches('\u{FEFF}');
        let Some((code, rest)) = line.split_once(' ') else { continue };
        lines += 1;
        i18n::set_language(code);
        let tag = format!("{code} ");
        if rest.starts_with("name=") {
            let f = rest.find("first=").map_or(0, |i| num(&rest[i + 6..]));
            ck!(format!("{tag}first day"), date::first_day_of_week(), f);
        } else if let Some(r) = rest.strip_prefix("month ") {
            let m = num(r);
            let v = after_bar(rest);
            // standalone names are what month_name gives; the ones inside a date are what
            // MMMM and MMM write
            let d = ymd(2026, m, 15);
            ck!(format!("{tag}month {m} long"), date::month_name(m, format::LONG), v[3]);
            ck!(format!("{tag}month {m} short"), date::month_name(m, format::SHORT), v[4]);
            ck!(format!("{tag}month {m} narrow"), date::month_name(m, format::NARROW), v[5]);
            ck!(format!("{tag}month {m} MMMM"), d.format_pattern("MMMM"), v[0]);
            ck!(format!("{tag}month {m} MMM"), d.format_pattern("MMM"), v[1]);
        } else if let Some(r) = rest.strip_prefix("day ") {
            let wd = num(r);
            let v = after_bar(rest);
            let d = ymd(2026, 8, 20 + wd); // 2026-09-20 is a Sunday
            ck!(format!("{tag}weekday of {wd}"), d.weekday(), wd);
            ck!(format!("{tag}day {wd} long"), date::day_name(wd, format::LONG), v[3]);
            ck!(format!("{tag}day {wd} short"), date::day_name(wd, format::SHORT), v[4]);
            ck!(format!("{tag}day {wd} narrow"), date::day_name(wd, format::NARROW), v[5]);
            ck!(format!("{tag}day {wd} dddd"), d.format_pattern("dddd"), v[0]);
            ck!(format!("{tag}day {wd} ddd"), d.format_pattern("ddd"), v[1]);
        } else if rest.starts_with("long ") || rest.starts_with("short ") || rest.starts_with("narrow ") {
            let f = match rest.as_bytes()[0] {
                b'l' => format::LONG,
                b'n' => format::NARROW,
                _ => format::SHORT,
            };
            let pattern = &after_bar(rest)[0];
            ck!(format!("{tag}{} format", &rest[..rest.find(' ').unwrap_or(0)]), when().format(f), when().format_pattern(pattern));
        } else if rest.starts_with("custom ") {
            ck!(format!("{tag}custom"), when().format_pattern("d dd ddd dddd M MM MMM MMMM yy yyyy"), after_bar(rest)[0]);
        } else if let Some(r) = rest.strip_prefix("dayofweekrow ") {
            let got: Vec<String> = date::calendar_weekdays()
                .iter()
                .map(|w| format!("{}/{}/{}/{}", w.short_name, w.narrow_name, w.long_name, w.day))
                .collect();
            ck!(format!("{tag}DayOfWeekRow"), got.join(" "), r);
        } else if rest.starts_with("monthgrid ") {
            // month=1 cells=42 first=25:0:2026:false:4 index-of-1st=7 last=7:2:2026:false:10
            let parts: Vec<&str> = rest.split(' ').collect();
            let month = num(&parts[1][6..]);
            let cells = date::calendar_days(2026, month);
            ck!(format!("{tag}grid {month} cells"), cells.len(), 42);
            if cells.len() != 42 {
                continue;
            }
            let cell_text = |c: &date::CalendarDay| format!("{}:{}:{}:{}", c.day, c.month, c.year, c.week_number);
            // The record has the today flag in the fourth place; it varies with the day of
            // the capture and of the run, so it is left out of both
            let drop_today = |t: &str| {
                let mut p: Vec<&str> = t.split(':').collect();
                if p.len() == 5 {
                    p.remove(3);
                }
                p.join(":")
            };
            let first_of_month = cells.iter().position(|c| c.day == 1 && c.month == month).map_or(-1, |i| i as i32);
            ck!(format!("{tag}grid {month} first"), cell_text(&cells[0]), drop_today(&parts[3][6..]));
            ck!(format!("{tag}grid {month} index of 1st"), first_of_month, num(&parts[4][13..]));
            ck!(format!("{tag}grid {month} last"), cell_text(&cells[41]), drop_today(&parts[5][5..]));
        }
    }
    i18n::set_language("en");
    note!(format!("{lines} lines of recorded answers"));
    verify!(lines > 100);
});

rdil_test!(Date, arithmetic, {
    i18n::set_language("en");
    let p = |d: Date, pat: &str| d.format_pattern(pat);

    // JavaScript's normalisation
    ck!("ymd 12 -> next January", p(ymd(2026, 12, 1), "yyyy-MM-dd"), "2027-01-01");
    ck!("ymd day 0", p(ymd(2026, 8, 0), "yyyy-MM-dd"), "2026-08-31");
    ck!("ymd month -1", p(ymd(2026, -1, 15), "yyyy-MM-dd"), "2025-12-15");
    ck!("ymd hour overflow", p(date::from_ymd(2026, 0, 1, 25, 61, 61, 0), "yyyy-MM-dd HH:mm:ss"), "2026-01-02 02:02:01");
    ck!("ymd negative time", p(date::from_ymd(2026, 0, 1, 0, 0, -1, 0), "yyyy-MM-dd HH:mm:ss"), "2025-12-31 23:59:59");

    // leap years
    ck!("days in Feb 2024", date::days_in_month(2024, 1), 29);
    ck!("days in Feb 2100", date::days_in_month(2100, 1), 28);
    ck!("days in Feb 2000", date::days_in_month(2000, 1), 29);
    ck!("days in Feb 2026", date::days_in_month(2026, 1), 28);
    ck!("days in Dec + 1", date::days_in_month(2026, 12), 31); // January of 2027
    ck!("2024-02-29", p(ymd(2024, 1, 29), "yyyy-MM-dd"), "2024-02-29");

    // before the epoch, and far after it
    let old = ymd(1969, 11, 31);
    ck!("1969-12-31 is day -1", old.days, -1);
    ck!("1969-12-31 was a Wednesday", old.weekday(), 3);
    ck!("1970-01-01 was a Thursday", ymd(1970, 0, 1).weekday(), 4);
    ck!("year of 1900-03-01", ymd(1900, 2, 1).year(), 1900);
    ck!("month of 1900-03-01", ymd(1900, 2, 1).month(), 2);
    ck!("2100-01-01 was a Friday", ymd(2100, 0, 1).weekday(), 5);

    // add_months clamps; add_days carries
    ck!("Jan 31 + 1 month", p(ymd(2026, 0, 31).add_months(1), "yyyy-MM-dd"), "2026-02-28");
    ck!("Jan 31 + 1 month (leap)", p(ymd(2024, 0, 31).add_months(1), "yyyy-MM-dd"), "2024-02-29");
    ck!("Mar 31 - 1 month", p(ymd(2026, 2, 31).add_months(-1), "yyyy-MM-dd"), "2026-02-28");
    ck!("Dec 15 + 2 months", p(ymd(2026, 11, 15).add_months(2), "yyyy-MM-dd"), "2027-02-15");
    ck!("Jan 15 - 13 months", p(ymd(2026, 0, 15).add_months(-13), "yyyy-MM-dd"), "2024-12-15");
    ck!("Feb 28 + 1 day (leap)", p(ymd(2024, 1, 28).add_days(1), "yyyy-MM-dd"), "2024-02-29");
    ck!("Dec 31 + 1 day", p(ymd(2026, 11, 31).add_days(1), "yyyy-MM-dd"), "2027-01-01");
    ck!("days to", ymd(2026, 0, 1).days_to(&ymd(2027, 0, 1)), 365);
    ck!("days to (backwards)", ymd(2027, 0, 1).days_to(&ymd(2026, 0, 1)), -365);

    // ordering, and the invalid date
    let (a, b) = (date::from_ymd(2026, 8, 21, 9, 0, 0, 0), date::from_ymd(2026, 8, 21, 17, 0, 0, 0));
    ck!("a < b", a < b, true);
    ck!("b < a", b < a, false);
    let same = a;
    ck!("a <= a", a <= same, true);
    ck!("b >= a", b >= a, true);
    ck!("same day", a.same_day(&b), true);
    ck!("start of day", b.start_of_day() == ymd(2026, 8, 21), true);
    let none = Date::default();
    ck!("default date is invalid", !none.valid(), true);
    ck!("invalid sorts first", none < old, true);
    ck!("invalid formats as nothing", none.format_pattern("yyyy"), "");
    ck!("invalid stays invalid", none.add_days(3).valid(), false);
    ck!("invalid year is 0", none.year(), 0);
    ck!("invalid is not the same day as itself", none.same_day(&none), false);

    // ISO weeks, at the edges of the year
    ck!("ISO week 2026-01-01 (Thu)", ymd(2026, 0, 1).iso_week(), 1);
    ck!("ISO week 2025-12-29 (Mon)", ymd(2025, 11, 29).iso_week(), 1);
    ck!("ISO week 2027-01-01 (Fri)", ymd(2027, 0, 1).iso_week(), 53);
    ck!("ISO week 2021-01-03 (Sun)", ymd(2021, 0, 3).iso_week(), 53);
    ck!("ISO week 2024-12-30 (Mon)", ymd(2024, 11, 30).iso_week(), 1);
    ck!("ISO week 2026-09-21", ymd(2026, 8, 21).iso_week(), 39);

    // the clock, through the machine's time zone, both ways
    let noon = date::from_ymd(2026, 5, 15, 12, 30, 45, 123);
    ck!("epoch round trip", date::from_epoch_ms(noon.to_epoch_ms()) == noon, true);
    let now = date::now();
    ck!("now is valid", now.valid(), true);
    ck!("now is this century", now.year() >= 2026, true);
    ck!("now converts back", date::from_epoch_ms(now.to_epoch_ms()) == now, true);

    // patterns
    ck!("time", p(when(), "HH:mm:ss.zzz"), "14:05:09.000");
    ck!("12-hour", p(when(), "h:mm AP"), "2:05 PM");
    ck!("12-hour midnight", p(date::from_ymd(2026, 0, 1, 0, 5, 0, 0), "h:mm ap"), "12:05 am");
    ck!("no marker is 24-hour", p(when(), "h:mm"), "14:05");
    ck!("quoted", p(when(), "d 'of' MMMM 'yyyy' yyyy"), "21 of September yyyy 2026");
    ck!("apostrophe", p(when(), "d''M"), "21'9");
    ck!("literal text", p(when(), "d/M"), "21/9");
    ck!("short year", p(ymd(2005, 0, 1), "yy"), "05");
    ck!("month names outside the range", date::month_name(12, format::LONG), "");
    ck!("day names outside the range", date::day_name(-1, format::LONG), "");

    // a language none of the six is English
    i18n::set_language("ja");
    ck!("unknown language", date::month_name(0, format::LONG), "January");
    ck!("unknown language starts on Sunday", date::first_day_of_week(), 0);
    i18n::set_language("");
    ck!("no language", when().format(format::LONG), "Monday, September 21, 2026");

    // the month grid: always six rows, the 1st never in the first row's first cell
    i18n::set_language("en");
    let feb = date::calendar_days(2026, 1); // Feb 2026 starts on a Sunday
    ck!("Feb 2026 opens a week earlier", feb[0].day, 25);
    let t = date::now();
    ck!("today is flagged once in the month it is in", date::calendar_days(t.year(), t.month()).iter().filter(|c| c.today).count(), 1);
    let big = date::calendar_days(2026, 26); // overflowing months work
    ck!("month 26 is March of the year after", big[10].month == 2 || big[10].month == 1, true);
    ck!("a cell's date is midnight", feb[5].date.ms, 0);
});

rdil_test_main!();
