// rdil-text's i18n and locale tables: the port of DIL's tests/text-layout/locale_dtest.cpp
// (numbers, locales and dates) and
// i18n_system_dtest.cpp (the dyntr half comes with dyntr), and the 394 cases of
// locale_cases.inc (recorded answers).
//
//   cargo test -p rdil-text --test i18n

use rdil_test::*;
use rdil_text::{date, i18n};
use rdil_text::locale;

#[path = "data/locale_cases.rs"]
mod locale_cases;

fn register_locales() {
    for d in rdil_text::tables::loc::ALL {
        locale::register(d);
    }
}

fn num(lang: &str, v: f64, decimals: i32) -> String {
    i18n::set_language(lang);
    i18n::format_number(v, decimals)
}

/// What the cases' `std::to_string` became.
fn ts<T: ToString>(v: T) -> String {
    v.to_string()
}

/// printf's %.10g, as DIL's num_text writes a number read back.
fn num_text(v: f64) -> String {
    if v.is_nan() {
        return "nan".into();
    }
    let s = format!("{v:.9e}");
    let (m, e) = s.split_once('e').unwrap();
    let exp: i32 = e.parse().unwrap();
    if !(-4..10).contains(&exp) {
        let m = m.trim_end_matches('0').trim_end_matches('.');
        return format!("{m}e{}{:02}", if exp < 0 { '-' } else { '+' }, exp.abs());
    }
    let decimals = (9 - exp).max(0) as usize;
    let f = format!("{v:.decimals$}");
    if f.contains('.') { f.trim_end_matches('0').trim_end_matches('.').to_string() } else { f }
}

rdil_test!(Locale, numbers_latin, {
    register_locales();
    compare!(num("en", 1234567.891, 2), "1,234,567.89");
    compare!(num("de", 1234567.891, 2), "1.234.567,89");
    compare!(num("de-CH", 1234567.5, 1), "1'234'567.5");
    compare!(num("fr", 1234.5, 1), "1\u{202F}234,5");
    compare!(num("de", -1234.5, 1), "-1.234,5");
});

rdil_test!(Locale, minimum_grouping, {
    register_locales();
    compare!(num("es", 1234.0, 0), "1234");
    compare!(num("es", 12345.0, 0), "12.345");
    compare!(num("pl", 1234.0, 0), "1234");
    compare!(num("en", 1234.0, 0), "1,234");
});

rdil_test!(Locale, indian_grouping, {
    register_locales();
    compare!(num("hi", 1234567.0, 0), "12,34,567");
    compare!(num("en-IN", 123456789.0, 0), "12,34,56,789");
});

rdil_test!(Locale, native_digits, {
    register_locales();
    compare!(num("fa", 1234.5, 1), "۱٬۲۳۴٫۵");
    let ar = num("ar-EG", 2026.0, 0);
    verify2!(ar.contains('٢'), format!("ar-EG uses Arabic-Indic digits: {ar}"));
    compare!(num("bn", 12.0, 0), "১২");
});

rdil_test!(Locale, falls_back_without_a_locale, {
    register_locales();
    compare!(num("xx", 1234.5, 1), "1,234.5");
    compare!(num("", 1234.5, 1), "1,234.5");
});

rdil_test!(Locale, a_half_rounds_up, {
    register_locales();
    compare!(num("en", 2.5, 0), "3");
    compare!(num("en", 1234.5, 0), "1,235");
    compare!(num("en", 0.125, 2), "0.13");
    compare!(num("en", -2.5, 0), "-3");
    compare!(num("de", 0.5, 0), "1");
    compare!(num("en", 1.005, 2), "1.00"); // below the half as a double
    compare!(num("en", 3.5, 0), "4");
    compare!(num("xx", 2.5, 0), "3"); // the built-in rules too
    compare!(num("en", 1e22, 1), "10,000,000,000,000,000,000,000.0");
});

rdil_test!(Locale, tag_matching, {
    register_locales();
    compare!(locale::find("de-CH").map(|d| d.tag), Some("de-CH"));
    compare!(locale::find("de_AT").map(|d| d.tag), Some("de-AT"));
    compare!(locale::find("de-DE").map(|d| d.tag), Some("de"));
    compare!(locale::find("zh-TW").map(|d| d.tag), Some("zh-Hant"));
    compare!(locale::find("zh-CN").map(|d| d.tag), Some("zh"));
    verify!(locale::find("xx").is_none());
});

rdil_test!(Locale, dates, {
    register_locales();
    let d = date::from_ymd(2026, 9, 4, 15, 30, 0, 0); // Sunday 4 October 2026
    i18n::set_language("de");
    compare!(d.format(date::format::LONG), "Sonntag, 4. Oktober 2026");
    compare!(d.format(date::format::SHORT), "04.10.26");
    compare!(d.time_format(date::format::SHORT), "15:30");
    compare!(date::month_name(9, date::format::LONG), "Oktober");
    compare!(date::day_name(0, date::format::LONG), "Sonntag");
    verify2!(date::first_day_of_week() == 1, "de weeks start on Monday");

    i18n::set_language("fa");
    compare!(d.format_pattern("dd/MM/yyyy"), "۰۴/۱۰/۲۰۲۶");

    i18n::set_language("ar-EG");
    verify2!(date::first_day_of_week() == 6, "Egypt's weeks start on Saturday");

    i18n::set_language("en");
    verify2!(date::first_day_of_week() == 0, "en weeks start on Sunday");
    // the 12-hour clock with a narrow no-break space (when the system says nothing)
    compare!(d.time_format(date::format::SHORT), "3:30\u{202F}PM");

    i18n::set_language("ja");
    compare!(date::month_name(0, date::format::LONG), "1月");
    i18n::set_language("en");
});

// The pattern letters as recorded (DIL review
// 2026-11-01): "z" is the fraction of the second without its trailing zeros, a run of y's
// longer than a token leaves the rest to be read again, and '' inside quotes is an
// apostrophe.
rdil_test!(Locale, date_tokens, {
    i18n::set_language("en");
    let d = date::from_ymd(2026, 0, 5, 13, 4, 5, 50);
    compare!(d.format_pattern("h:m:s.z|zz|zzz|y|yyy|yyyyy|hhh|AP|ap|a|A"), "1:4:5.05|05|050|y|26y|2026y|011|PM|pm|pm|PM");
    let e = date::from_ymd(2026, 0, 5, 0, 4, 5, 500);
    compare!(e.format_pattern("h AP|z|zzz|MMMMM|ddddd|'it''s'|''"), "12 AM|5|500|January1|Monday5|it's|'");
    compare!(date::from_ymd(2026, 0, 5, 1, 2, 3, 0).format_pattern("s.z"), "3.0");
    compare!(date::from_ymd(12026, 0, 5, 0, 0, 0, 0).format_pattern("yyyy"), "+12026");
});

rdil_test!(Locale, ru_month_cases, {
    register_locales();
    let d = date::from_ymd(2026, 0, 5, 0, 0, 0, 0);
    i18n::set_language("ru");
    verify2!(d.format_pattern("d MMMM yyyy").contains("января"), "ru: in a date the month is genitive");
    compare!(date::month_name(0, date::format::LONG), "январь");
    i18n::set_language("en");
});

// DIL review 2026-11-02i: the C library's Windows build refuses anything before 1970 and
// a 32-bit Android time_t ends in January 2038. Each date must come back as it went, and
// sit within a day of its UTC reading (no zone is more than 14 hours off).
rdil_test!(Date, epoch_conversions_reach_before_1970_and_past_2038, {
    let cases = [
        (1650, 0, 1, 12, 0, 0),
        (1900, 2, 1, 12, 0, 0),
        (1950, 5, 15, 8, 30, 0),
        (1969, 11, 31, 23, 59, 59),
        (1970, 0, 1, 0, 0, 0),
        (2026, 10, 2, 12, 0, 0),
        (2038, 0, 19, 12, 0, 0),
        (2045, 6, 4, 18, 0, 0),
        (2100, 1, 28, 12, 0, 0),
        (3500, 3, 3, 12, 0, 0),
    ];
    for (y, mo, dd, h, mi, s) in cases {
        let d = date::from_ymd(y, mo, dd, h, mi, s, 250);
        verify!(d.valid());
        let utc = d.to_epoch_ms();
        let naive = d.days as i64 * 86_400_000 + d.ms as i64; // the wall clock read as UTC
        let off = naive - utc;
        verify2!((-14 * 3_600_000..=14 * 3_600_000).contains(&off), format!("{y}: {} minutes from UTC", off / 60_000));
        verify2!(date::from_epoch_ms(utc) == d, format!("{y} did not come back as it went"));
    }
    // one millisecond before the epoch is a real moment on every system
    verify!(date::from_epoch_ms(-1).valid());
    verify!(date::from_epoch_ms(-2_208_988_800_000).valid()); // 1900-01-01 UTC
});

rdil_test!(Locale, locale_answers, {
    register_locales();
    i18n::set_language("en");
    let mut bad = 0;
    let cases = locale_cases::cases();
    for (what, got, want) in &cases {
        if got != want {
            bad += 1;
            if bad <= 10 {
                note!(format!("{what}: got '{got}', recorded '{want}'"));
            }
        }
    }
    note!(format!("{} of {} agree with the records", cases.len() - bad, cases.len()));
    compare!(bad, 0);
});

rdil_test_main!();
