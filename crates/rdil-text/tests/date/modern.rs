// The port of DIL's tests/runtime-date/date-modern-test.cpp, shared by two programs
// (date_modern.rs on the bundled tzdata-mini, date_modern_system.rs on the system's own
// zones), as DIL runs its one program twice. A process reads one zone source: zones
// already found keep the rules they were read with.
//
//   - every offset change of 16 zones from 1900 to 2060 against node's ICU (oracle.txt,
//     tools/date/oracle.js), read from tzdata-mini (Android's tzdata format, TZif inside)
//     or from the system's own zones (Windows' icu.dll, /usr/share/zoneinfo...);
//   - Intl.RelativeTimeFormat's phrases in ten languages, the six built in and four CLDR
//     locales registered as an app's LOCALES would;
//   - ISO/RFC/Text formats and zone tokens as recorded;
//   - ISO 8601 and pattern parsing, wall-clock vs elapsed arithmetic across DST.
//
// The data is read from tests/data/date, or the folder RDIL_DATE_DATA names (a phone).

use rdil_test::*;
use rdil_text::date::{self, Date, format, parse, relative, zone};
use rdil_text::{i18n, locale};
use std::sync::OnceLock;

/// A check with DIL's label: "label: got "x", wanted "y"" when it fails.
macro_rules! ck {
    ($what:expr, $got:expr, $want:expr) => {{
        let g: String = ($got).to_string();
        let w: String = ($want).to_string();
        expect2!(g == w, format!("{}: got \"{}\", wanted \"{}\"", $what, g, w));
    }};
}

fn data_dir() -> String {
    std::env::var("RDIL_DATE_DATA").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/date").into())
}

/// The locales DIL's test links, and the zone source; once a process.
fn setup() -> bool {
    static OK: OnceLock<bool> = OnceLock::new();
    *OK.get_or_init(|| {
        use rdil_text::tables::loc::{ar, ar_eg, ja, pl, ru};
        for d in [&ru::DATA, &ar::DATA, &ar_eg::DATA, &pl::DATA, &ja::DATA] {
            locale::register(d);
        }
        i18n::set_language("en");
        super::SYSTEM || zone::use_tzdata(&format!("{}/tzdata-mini", data_dir()))
    })
}

const ISO: &str = "yyyy-MM-dd HH:mm:ss.zzz";

fn iso(d: Date) -> String {
    if d.valid() { d.format_pattern(ISO) } else { "invalid".into() }
}

/// What a date reads as, its zone included: "2026-09-21 14:05:09.000 -03:00".
fn full(d: Date) -> String {
    if d.valid() { d.format_pattern("yyyy-MM-dd HH:mm:ss.zzz ttt") } else { "invalid".into() }
}

fn ymd(y: i32, m: i32, d: i32) -> Date {
    date::from_ymd(y, m, d, 0, 0, 0, 0)
}

fn ymdt(y: i32, m: i32, d: i32, h: i32, mi: i32, s: i32, ms: i32) -> Date {
    date::from_ymd(y, m, d, h, mi, s, ms)
}

fn at(zone: &str, y: i32, m: i32, d: i32, h: i32, mi: i32) -> Date {
    ymdt(y, m, d, h, mi, 0, 0).with_zone(zone)
}

// ---- the oracle ----------------------------------------------------------------------------

rdil_test!(DateModern, oracle, {
    verify!(setup());
    let system = super::SYSTEM;
    let path = format!("{}/oracle.txt", data_dir());
    let text = std::fs::read_to_string(&path);
    verify2!(text.is_ok(), format!("cannot read {path}"));
    let text = text.unwrap();
    let (mut zone_name, mut prev, mut handle) = (String::new(), 0i64, None::<i32>);
    let (mut zone_fail, mut rel_fail, mut transitions, mut phrases) = (0, 0, 0, 0);
    // a difference of the system's zones (another tz release than node's) is reported, and
    // only counted against the bundle
    let bad = |what: String, zf: &mut i32| {
        *zf += 1;
        if system {
            if *zf <= 20 {
                note!(format!("DIFF {what}"));
            }
        } else if *zf <= 20 {
            expect2!(false, what);
        } else {
            expect!(false);
        }
    };
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        if let Some(c) = line.strip_prefix("# ") {
            note!(format!("oracle: {c}"));
            continue;
        }
        let mut f = line.split(' ');
        match f.next() {
            Some("Z") => {
                let name = f.next().unwrap_or("");
                let t: i64 = f.next().and_then(|v| v.parse().ok()).unwrap_or(0);
                let off: i64 = f.next().and_then(|v| v.parse().ok()).unwrap_or(0);
                let first = name != zone_name;
                if first {
                    zone_name = name.into();
                    handle = zone::find(name).filter(|&h| h > 0);
                    expect2!(handle.is_some(), format!("zone {name} is not known"));
                }
                let Some(h) = handle else { continue };
                transitions += 1;
                let now = zone::offset(h, t * 1000);
                let before = zone::offset(h, (t - 1) * 1000);
                if now != off * 1000 || (!first && before != prev * 1000) {
                    bad(
                        format!(
                            "{name} at {t}: offset {} s (before {} s), node says {off} s (before {} s)",
                            now / 1000,
                            before / 1000,
                            if first { off } else { prev }
                        ),
                        &mut zone_fail,
                    );
                }
                // the wall clock of that moment reads back as it, or, in an hour that
                // happens twice, as its first time
                for probe in [t * 1000, t * 1000 - 1, t * 1000 + 3_600_000] {
                    let w = date::from_epoch_ms_in(probe, h);
                    let back = w.to_epoch_ms();
                    if back != probe && !(back < probe && date::from_epoch_ms_in(back, h) == w) {
                        bad(format!("{name}: {probe} -> {} -> {back}", full(w)), &mut zone_fail);
                    }
                }
                prev = off;
            }
            Some("R") => {
                let lang = f.next().unwrap_or("");
                let v: i32 = f.next().and_then(|v| v.parse().ok()).unwrap_or(0);
                let unit = f.next().unwrap_or("");
                let want = f.collect::<Vec<_>>().join(" ");
                i18n::set_language(lang);
                let got = relative::format_relative(v, unit);
                phrases += 1;
                if got != want {
                    rel_fail += 1;
                    expect2!(false, format!("relative {lang} {v} {unit}: got \"{got}\", node says \"{want}\""));
                }
            }
            _ => {}
        }
    }
    i18n::set_language("en");
    note!(format!("oracle: {transitions} transitions ({zone_fail} differ), {phrases} phrases ({rel_fail} differ)"));
    verify!(transitions > 100 && phrases > 100);
});

// ---- zones ---------------------------------------------------------------------------------

rdil_test!(DateModern, zones, {
    verify!(setup());
    let system = super::SYSTEM;
    let utc_h = date::utc_zone();
    ck!("UTC by name", zone::find("UTC") == Some(utc_h), true);
    ck!("Z is UTC", zone::find("Z") == Some(utc_h), true);
    ck!("+00:00 is UTC", zone::find("+00:00") == Some(utc_h), true);
    ck!("the machine's zone", zone::find("") == Some(0), true);
    ck!("a fixed offset's name", zone::id(zone::find("+0530").unwrap_or(-1)), "+05:30");
    ck!("UTC+2", zone::id(zone::find("UTC+2").unwrap_or(-1)), "+02:00");
    ck!("GMT-3", zone::id(zone::find("GMT-3").unwrap_or(-1)), "-03:00");
    ck!("one handle a name", zone::find("+05:30") == zone::find("+0530"), true);
    ck!("no such zone", zone::find("Mars/Olympus_Mons").is_none(), true);
    ck!("no way out of the directory", zone::find("../../etc/passwd").is_none(), true);
    ck!("+25:00 is no offset", zone::find("+25:00").is_none(), true);
    ck!("to an unknown zone", iso(date::now().to_zone_named("Nowhere/Land")), "invalid");

    // the same instant on two clocks, and comparisons across zones
    let sp = ymdt(2026, 8, 21, 14, 5, 9, 45).with_zone("America/Sao_Paulo");
    let utc = sp.to_utc();
    ck!("Sao Paulo to UTC", full(utc), "2026-09-21 17:05:09.045 +00:00");
    ck!("to Tokyo", full(sp.to_zone_named("Asia/Tokyo")), "2026-09-22 02:05:09.045 +09:00");
    ck!("to Kolkata", full(sp.to_zone_named("Asia/Kolkata")), "2026-09-21 22:35:09.045 +05:30");
    // Chatham is on +12:45 until its daylight time starts, on the last Sunday of September
    ck!("to Chatham", full(sp.to_zone_named("Pacific/Chatham")), "2026-09-22 05:50:09.045 +12:45");
    ck!("to Chatham in October", full(sp.add_days(14).to_zone_named("Pacific/Chatham")), "2026-10-06 06:50:09.045 +13:45");
    ck!("equal across zones", sp == utc, true);
    ck!("not less across zones", sp < utc, false);
    ck!("earlier across zones", at("Asia/Tokyo", 2026, 8, 22, 2, 0) < sp, true);
    ck!("later across zones", at("Asia/Tokyo", 2026, 8, 22, 3, 0) > sp, true);
    ck!("instant", sp.to_epoch_ms(), 1_790_010_309_045i64);
    ck!(
        "from the instant",
        full(date::from_epoch_ms_in(1_790_010_309_045, zone::find("Europe/Paris").unwrap_or(-1))),
        "2026-09-21 19:05:09.045 +02:00"
    );
    ck!("offset", sp.utc_offset(), -180);
    ck!("UTC offset", utc.utc_offset(), 0);
    ck!("daylight time in Paris in July", at("Europe/Paris", 2026, 6, 1, 12, 0).is_dst(), true);
    ck!("no daylight time in Paris in January", at("Europe/Paris", 2026, 0, 1, 12, 0).is_dst(), false);
    ck!("zone id", sp.zone_id(), "America/Sao_Paulo");
    ck!("UTC's id", utc.zone_id(), "UTC");
    ck!("same day across zones", sp.same_day(&sp.to_zone_named("Asia/Tokyo")), true);
    ck!("days to across zones", sp.days_to(&sp.to_zone_named("Asia/Tokyo")), 0);
    ck!("local and back", full(sp.to_local().to_zone_named("America/Sao_Paulo")), full(sp));

    // a wall clock a DST change skips is read with the offset before it, so it moves
    // forward by the gap; one it repeats is its first time
    ck!("New York's skipped hour", full(at("America/New_York", 2026, 2, 8, 2, 30).to_utc()), "2026-03-08 07:30:00.000 +00:00");
    ck!("New York's repeated hour", full(at("America/New_York", 2026, 10, 1, 1, 30).to_utc()), "2026-11-01 05:30:00.000 +00:00");
    ck!("Paris's skipped hour", full(at("Europe/Paris", 2026, 2, 29, 2, 30).to_utc()), "2026-03-29 01:30:00.000 +00:00");
    ck!("Lord Howe's half hour", full(at("Australia/Lord_Howe", 2026, 9, 4, 2, 15).to_utc()), "2026-10-03 15:45:00.000 +00:00");
    ck!(
        "Apia skipped December 30, 2011",
        full(at("Pacific/Apia", 2011, 11, 29, 23, 59).to_zone_named("Pacific/Apia")),
        "2011-12-29 23:59:00.000 -10:00"
    );
    ck!("...and the minute after", full(at("Pacific/Apia", 2011, 11, 29, 23, 59).add_ms(60_000)), "2011-12-31 00:00:00.000 +14:00");

    // calendar arithmetic keeps the wall clock; elapsed time goes through the instant
    let ny = at("America/New_York", 2026, 2, 7, 12, 0);
    ck!("a day later across DST", full(ny.add_days(1)), "2026-03-08 12:00:00.000 -04:00");
    ck!("24 hours later across DST", full(ny.add_ms(24 * 3_600_000)), "2026-03-08 13:00:00.000 -04:00");
    ck!("that day is 23 hours", ny.ms_to(&ny.add_days(1)), 23 * 3_600_000i64);
    ck!("2 hours through the gap", full(at("America/New_York", 2026, 2, 8, 1, 0).add_ms(2 * 3_600_000)), "2026-03-08 04:00:00.000 -04:00");

    // the zone tokens.12 writes them for Sao Paulo ("GMT-3" for a zone whose tz
    // abbreviation is a number)
    ck!("t", sp.format_pattern("t"), "GMT-3");
    ck!("tt", sp.format_pattern("tt"), "-0300");
    ck!("ttt", sp.format_pattern("ttt"), "-03:00");
    ck!("tttt", sp.format_pattern("tttt"), "America/Sao_Paulo");
    ck!("t of UTC", utc.format_pattern("t"), "UTC");
    ck!("t of +05:30", sp.to_zone_named("+05:30").format_pattern("t tttt"), "GMT+5:30 +05:30");
    ck!("ttttt", sp.format_pattern("ttttt"), "America/Sao_PauloGMT-3");
    if !system {
        ck!("t from the tz data", at("Europe/Paris", 2026, 6, 1, 0, 0).format_pattern("t"), "CEST");
    }

    // which zones there are
    let zones = zone::zones();
    let has = |z: &str| zones.iter().any(|s| s == z);
    ck!("zones has Paris", has("Europe/Paris"), true);
    ck!("zones has UTC", has("UTC"), true);
    ck!("zones leaves out legacy names", has("US/Eastern") || has("EST5EDT"), false);
    if system {
        ck!("a system has hundreds of zones", zones.len() > 300, true);
        note!(format!("the machine's zone: {}; {} zones", date::local_zone(), zones.len()));
    } else {
        ck!("the bundle's zones", zones.len(), 17);
    }
});

// ---- formats -------------------------------------------------------------------------------

rdil_test!(DateModern, formats, {
    verify!(setup());
    i18n::set_language("pt"); // fixed formats are English whatever the language
    let local = ymdt(2026, 8, 21, 14, 5, 9, 45);
    let sp = local.with_zone("America/Sao_Paulo");
    let utc = local.with_zone("UTC");
    // A local date in Sao Paulo
    ck!("ISODate", local.format_date_time(format::ISO_DATE), "2026-09-21T14:05:09");
    ck!("ISODateWithMs", local.format_date_time(format::ISO_DATE_WITH_MS), "2026-09-21T14:05:09.045");
    ck!("RFC2822Date", sp.format_date_time(format::RFC2822_DATE), "21 Sep 2026 14:05:09 -0300");
    ck!("TextDate", local.format_date_time(format::TEXT_DATE), "Mon Sep 21 14:05:09 2026");
    ck!("ISODate, the date", local.format(format::ISO_DATE), "2026-09-21");
    ck!("ISODate, the time", local.time_format(format::ISO_DATE), "14:05:09");
    ck!("RFC2822Date, the date", local.format(format::RFC2822_DATE), "21 Sep 2026");
    ck!("RFC2822Date, the time", local.time_format(format::RFC2822_DATE), "14:05:09");
    ck!("TextDate, the date", local.format(format::TEXT_DATE), "Mon Sep 21 2026");
    ck!("TextDate, the time", local.time_format(format::TEXT_DATE), "14:05:09");
    ck!("ISODate in a zone", sp.format_date_time(format::ISO_DATE), "2026-09-21T14:05:09-03:00");
    ck!("ISODate in UTC", utc.format_date_time(format::ISO_DATE), "2026-09-21T14:05:09Z");
    ck!("ISODate before year 0", ymd(-50, 0, 1).format_date_time(format::ISO_DATE), "");
    ck!("toISOString", sp.to_iso_string(), "2026-09-21T17:05:09.045Z");
    ck!("toISOString, a big year", ymd(12026, 0, 1).with_zone("UTC").to_iso_string(), "+012026-01-01T00:00:00.000Z");
    ck!("toISOString of nothing", Date::invalid().to_iso_string(), "");
    ck!(
        "a Locale format, both halves",
        local.format_date_time(format::SHORT),
        format!("{} {}", local.format(format::SHORT), local.time_format(format::SHORT))
    );
    i18n::set_language("en");
});

// ---- the calendar ----------------------------------------------------------------------------

rdil_test!(DateModern, calendar, {
    verify!(setup());
    ck!("day of year", ymd(2026, 8, 21).day_of_year(), 264);
    ck!("day of year, leap", ymd(2024, 11, 31).day_of_year(), 366);
    ck!("ISO week year", ymd(2027, 0, 1).iso_week_year(), 2026);
    ck!("ISO week year, early", ymd(2024, 11, 30).iso_week_year(), 2025);
    ck!("weeks in 2026", date::weeks_in_year(2026), 53);
    ck!("weeks in 2025", date::weeks_in_year(2025), 52);
    ck!("weeks in 2020", date::weeks_in_year(2020), 53);
    ck!("leap 2000", date::is_leap_year(2000), true);
    ck!("leap 1900", date::is_leap_year(1900), false);
    ck!("days in 2024", date::days_in_year(2024), 366);

    let d = ymdt(2026, 8, 23, 14, 5, 9, 0); // a Wednesday
    i18n::set_language("en");
    ck!("start of week (Sunday)", iso(d.start_of_week()), "2026-09-20 00:00:00.000");
    ck!("end of week (Saturday)", iso(d.end_of_week()), "2026-09-26 23:59:59.999");
    i18n::set_language("de");
    ck!("start of week (Monday)", iso(d.start_of_week()), "2026-09-21 00:00:00.000");
    i18n::set_language("en");
    ck!("start of month", iso(d.start_of_month()), "2026-09-01 00:00:00.000");
    ck!("end of month", iso(ymd(2024, 1, 10).end_of_month()), "2024-02-29 23:59:59.999");
    ck!("start of year", iso(d.start_of_year()), "2026-01-01 00:00:00.000");
    ck!("end of year", iso(d.end_of_year()), "2026-12-31 23:59:59.999");
    ck!("end of day", iso(d.end_of_day()), "2026-09-23 23:59:59.999");
    ck!("a start keeps the zone", full(at("Asia/Tokyo", 2026, 8, 21, 5, 0).start_of_month()), "2026-09-01 00:00:00.000 +09:00");

    ck!("add years from February 29", iso(ymd(2024, 1, 29).add_years(1)), "2025-02-28 00:00:00.000");
    ck!("add years back", iso(ymd(2024, 1, 29).add_years(-4)), "2020-02-29 00:00:00.000");
    ck!("with year", iso(ymd(2024, 1, 29).with_year(2026)), "2026-02-28 00:00:00.000");
    ck!("with month clamps", iso(ymd(2026, 0, 31).with_month(1)), "2026-02-28 00:00:00.000");
    ck!("with month 12", iso(ymd(2026, 0, 15).with_month(12)), "2027-01-15 00:00:00.000");
    ck!("with day 0", iso(ymd(2026, 2, 15).with_day(0)), "2026-02-28 00:00:00.000");
    ck!("with time", iso(d.with_time(9, 30, 0, 0)), "2026-09-23 09:30:00.000");
    ck!("with time running over", iso(d.with_time(25, 0, 0, 0)), "2026-09-24 01:00:00.000");
    ck!("add ms", iso(ymd(2026, 0, 1).add_ms(-1)), "2025-12-31 23:59:59.999");

    ck!("months: Jan 31 to Feb 28", ymd(2026, 0, 31).months_to(&ymd(2026, 1, 28)), 0);
    ck!("months: Jan 31 to Mar 31", ymd(2026, 0, 31).months_to(&ymd(2026, 2, 31)), 2);
    ck!("months: an hour short", ymdt(2026, 0, 15, 10, 0, 0, 0).months_to(&ymdt(2026, 1, 15, 9, 0, 0, 0)), 0);
    ck!("months: back", ymd(2026, 2, 15).months_to(&ymd(2026, 0, 16)), -1);
    ck!("months: back, whole", ymd(2026, 2, 15).months_to(&ymd(2026, 0, 15)), -2);
    ck!("years: a leap birthday", ymd(2000, 1, 29).years_to(&ymd(2026, 1, 28)), 25);
    ck!("years: the day after", ymd(2000, 1, 29).years_to(&ymd(2026, 2, 1)), 26);
    ck!("ms to", ymd(2026, 0, 1).ms_to(&ymd(2026, 0, 2)), 86_400_000i64);
    ck!("invalid stays invalid", Date::invalid().end_of_month().valid(), false);
    ck!("today is midnight", date::today().ms, 0);
});

// ---- reading text ----------------------------------------------------------------------------

rdil_test!(DateModern, parse, {
    verify!(setup());
    i18n::set_language("en");
    let p = |s: &str| full(parse::from_string(s));
    let l = |s: &str| iso(parse::from_string(s)); // on the machine's clock

    ck!("date", l("2026-09-21"), "2026-09-21 00:00:00.000");
    ck!("date, blanks around", l("  2026-09-21\n"), "2026-09-21 00:00:00.000");
    ck!("date and time", l("2026-09-21T14:05"), "2026-09-21 14:05:00.000");
    ck!("a blank for T", l("2026-09-21 14:05:09"), "2026-09-21 14:05:09.000");
    ck!("fraction", l("2026-09-21T14:05:09.0456789"), "2026-09-21 14:05:09.045");
    ck!("comma fraction", l("2026-09-21T14:05:09,5"), "2026-09-21 14:05:09.500");
    ck!("basic", p("20260921T140509Z"), "2026-09-21 14:05:09.000 +00:00");
    ck!("Z", p("2026-09-21T14:05:09Z"), "2026-09-21 14:05:09.000 +00:00");
    ck!("offset", p("2026-09-21T14:05:09+05:30"), "2026-09-21 14:05:09.000 +05:30");
    ck!("offset, no colon", p("2026-09-21T14:05:09-0300"), "2026-09-21 14:05:09.000 -03:00");
    ck!("offset, hours", p("2026-09-21T14:05:09-03"), "2026-09-21 14:05:09.000 -03:00");
    ck!("minus sign", p("2026-09-21T14:05:09\u{2212}03:00"), "2026-09-21 14:05:09.000 -03:00");
    ck!("+00:00 is UTC", parse::from_string("2026-09-21T14:05:09+00:00").zone_id(), "UTC");
    ck!("zone in brackets", p("2026-09-21T14:05:09[Europe/Paris]"), "2026-09-21 14:05:09.000 +02:00");
    ck!("offset and zone", p("2026-09-21T12:05:09Z[Asia/Tokyo]"), "2026-09-21 21:05:09.000 +09:00");
    ck!("critical zone, annotation", p("2026-09-21T14:05+02:00[!Europe/Paris][u-ca=gregory]"), "2026-09-21 14:05:00.000 +02:00");
    ck!("week date", l("2026-W39-1"), "2026-09-21 00:00:00.000");
    ck!("week date, week 53", l("2026-W53-5"), "2027-01-01 00:00:00.000");
    ck!("ordinal date", l("2026-264"), "2026-09-21 00:00:00.000");
    ck!("year and month", l("2026-09"), "2026-09-01 00:00:00.000");
    ck!("expanded year", l("+012026-01-02"), "+12026-01-02 00:00:00.000");
    ck!("negative year", iso(parse::from_string("-000050-06-01")), "-0050-06-01 00:00:00.000");
    ck!("24:00", l("2026-09-21T24:00"), "2026-09-22 00:00:00.000");
    ck!("leap second", l("2016-12-31T23:59:60Z")[..19].to_string(), "2016-12-31 23:59:59");
    for bad in [
        "",
        "2026",
        "2026-02-30",
        "2026-13-01",
        "2026-09-21T25:00",
        "2026-09-21T14:61",
        "2026-09-21T24:01",
        "2026-09-21X",
        "2026-09-21T14:05Zjunk",
        "2026-W54",
        "2026-366",
        "26-09-21",
        "2026-09-21T14:05[Nowhere/Land]",
        "2026-09-21[",
        "-000000-01-01",
        "2026-09-21T14:05+24:00",
    ] {
        ck!(format!("not a date: \"{bad}\""), l(bad), "invalid");
    }

    let f = |s: &str, pat: &str| iso(parse::from_string_pattern(s, pat));
    let today = date::today();
    ck!("dd/MM/yyyy", f("21/09/2026", "dd/MM/yyyy"), "2026-09-21 00:00:00.000");
    ck!("d/M/yyyy", f("1/9/2026", "d/M/yyyy"), "2026-09-01 00:00:00.000");
    ck!("dd needs two digits", f("1/09/2026", "dd/MM/yyyy"), "invalid");
    ck!("names", f("Mon, Sep 21, 2026 2:05 PM", "ddd, MMM d, yyyy h:mm AP"), "2026-09-21 14:05:00.000");
    ck!("names, any case", f("monday, SEPTEMBER 21, 2026", "dddd, MMMM d, yyyy"), "2026-09-21 00:00:00.000");
    ck!("the wrong weekday", f("Tue, Sep 21, 2026", "ddd, MMM d, yyyy"), "invalid");
    ck!("12 AM", f("12:30 am", "h:mm ap"), iso(today.with_time(0, 30, 0, 0)));
    ck!("time only is today", f("14:05", "HH:mm"), iso(today.with_time(14, 5, 0, 0)));
    ck!("month and year", f("September 2026", "MMMM yyyy"), "2026-09-01 00:00:00.000");
    ck!("quoted", f("21 of 9", "d 'of' M")[5..].to_string(), "09-21 00:00:00.000");
    ck!("millis", f("14:05:09.5", "HH:mm:ss.z")[11..].to_string(), "14:05:09.500");
    ck!("two-digit year, near", f("21/09/26", "dd/MM/yy"), "2026-09-21 00:00:00.000");
    ck!("two-digit year, past", f("21/09/80", "dd/MM/yy"), "1980-09-21 00:00:00.000");
    ck!(
        "offset token",
        full(parse::from_string_pattern("2026-09-21 14:05 -03:00", "yyyy-MM-dd HH:mm ttt")),
        "2026-09-21 14:05:00.000 -03:00"
    );
    ck!(
        "GMT token",
        full(parse::from_string_pattern("2026-09-21 14:05 GMT+5:30", "yyyy-MM-dd HH:mm t")),
        "2026-09-21 14:05:00.000 +05:30"
    );
    ck!(
        "zone name token",
        full(parse::from_string_pattern("2026-09-21 14:05 Europe/Paris", "yyyy-MM-dd HH:mm tttt")),
        "2026-09-21 14:05:00.000 +02:00"
    );
    // a four-digit year packed against the next field (DIL review 2026-11-05d)
    ck!("yyyyMMdd", f("20261105", "yyyyMMdd"), "2026-11-05 00:00:00.000");
    ck!("yyyyMMddHHmmss", f("20261105143009", "yyyyMMddHHmmss"), "2026-11-05 14:30:09.000");
    ck!("yyyyMMMdd", f("2026Nov05", "yyyyMMMdd"), "2026-11-05 00:00:00.000");
    ck!("a five-digit year, separated", f("12026-01-02", "yyyy-MM-dd")[..12].to_string(), "+12026-01-02");
    ck!("trailing text", f("21/09/2026x", "dd/MM/yyyy"), "invalid");
    ck!("February 30", f("30/02/2026", "dd/MM/yyyy"), "invalid");
    ck!("hour 13 with AM", f("13:00 AM", "h:mm AP"), "invalid");
    // DIL review 2026-11-21c: 'H' is a 24-hour clock even beside AP, which then only has
    // to agree with it
    ck!("HH with PM", f("14:30 PM", "HH:mm AP")[11..].to_string(), "14:30:00.000");
    ck!("HH with AM, midnight", f("00:30 AM", "HH:mm AP")[11..].to_string(), "00:30:00.000");
    ck!("HH with a PM it contradicts", f("09:00 PM", "HH:mm AP"), "invalid");
    ck!("HH with an AM it contradicts", f("14:30 AM", "HH:mm AP"), "invalid");
    i18n::set_language("pt");
    ck!(
        "Portuguese names",
        f("segunda-feira, 21 de setembro de 2026", "dddd, d 'de' MMMM 'de' yyyy"),
        "2026-09-21 00:00:00.000"
    );
    ck!("English names in Portuguese too", f("21 Sep 2026", "d MMM yyyy"), "2026-09-21 00:00:00.000");
    ck!(
        "what Portuguese writes, read back",
        iso(parse::from_string_pattern(&ymd(2026, 2, 5).format(format::LONG), "dddd, d 'de' MMMM 'de' yyyy")),
        "2026-03-05 00:00:00.000"
    );
    i18n::set_language("de");
    ck!("German's own short month", f("5. Sept. 2026", "d. MMM yyyy"), "2026-09-05 00:00:00.000");
    i18n::set_language("ru");
    ck!("Russian, a generated locale", f("5 марта 2026", "d MMMM yyyy"), "2026-03-05 00:00:00.000");
    ck!("Russian, capitalised", f("5 МАРТА 2026", "d MMMM yyyy"), "2026-03-05 00:00:00.000");
    i18n::set_language("en");
});

// ---- relative time ---------------------------------------------------------------------------

rdil_test!(DateModern, relative_time, {
    verify!(setup());
    i18n::set_language("en");
    let base = ymdt(2026, 8, 21, 10, 0, 0, 0);
    let r = |ms: i64| relative::relative_to(&base.add_ms(ms), &base);
    const M: i64 = 60_000;
    const H: i64 = 3_600_000;
    const D: i64 = 86_400_000;
    ck!("30 s", r(30_000), "now");
    ck!("-50 s", r(-50_000), "now");
    ck!("5 min", r(5 * M + 20_000), "in 5 minutes");
    ck!("-1 min", r(-61_000), "1 minute ago");
    ck!("44 min", r(44 * M), "in 44 minutes");
    ck!("50 min is an hour", r(50 * M), "in 1 hour");
    ck!("-3 h", r(-3 * H - 5 * M), "3 hours ago");
    ck!("13 h, the same day", r(13 * H), "in 13 hours");
    ck!(
        "an hour before midnight, from 1 AM",
        relative::relative_to(&ymdt(2026, 8, 20, 23, 0, 0, 0), &ymdt(2026, 8, 21, 1, 0, 0, 0)),
        "2 hours ago"
    );
    ck!("yesterday evening", relative::relative_to(&ymdt(2026, 8, 20, 23, 0, 0, 0), &base), "yesterday");
    ck!("yesterday morning", relative::relative_to(&ymdt(2026, 8, 20, 3, 0, 0, 0), &base), "yesterday");
    ck!("tomorrow", r(D), "tomorrow");
    ck!("in 2 days", r(2 * D - H), "in 2 days");
    ck!("-6 days", r(-6 * D), "6 days ago");
    ck!("next week", r(10 * D), "next week");
    ck!("in 3 weeks", r(25 * D), "in 3 weeks");
    ck!("next month", r(45 * D), "next month");
    ck!("5 months ago", r(-160 * D), "5 months ago");
    ck!("next year", r(400 * D), "next year");
    ck!("2 years ago", r(-800 * D), "2 years ago");
    ck!("across zones", relative::relative_to(&base.add_ms(2 * D).to_zone_named("Asia/Tokyo"), &base), "in 2 days");
    ck!("invalid", relative::relative_to(&Date::invalid(), &base), "");
    i18n::set_language("pt");
    ck!("Portuguese", r(-2 * D), "anteontem");
    ck!("Portuguese hours", r(-3 * H), "há 3 horas");
    i18n::set_language("de");
    ck!("German", r(2 * D), "übermorgen");
    i18n::set_language("en");
    ck!("plural unit name", relative::format_relative(3, "days"), "in 3 days");
    ck!("unknown unit", relative::format_relative(3, "fortnight"), "");

    ck!("duration m:ss", relative::format_duration(245_000), "4:05");
    ck!("duration h:mm:ss", relative::format_duration(3_723_000), "1:02:03");
    ck!("duration 0", relative::format_duration(0), "0:00");
    ck!("duration below a second", relative::format_duration(999), "0:00");
    ck!("duration negative", relative::format_duration(-5000), "-0:05");
    ck!("duration long", relative::format_duration(100 * 3_600_000 + 1000), "100:00:01");
    i18n::set_language("ar-EG");
    ck!("duration in Arabic digits", relative::format_duration(245_000), "\u{664}:\u{660}\u{665}");
    i18n::set_language("en");
});
