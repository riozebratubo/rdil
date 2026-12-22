//! `date`, CalendarDay and WeekdayName, and what a .dil calls on them (dil_emit.cpp's
//! Builtin::Date* cases), against rdil-text's date module.

use super::{Ek, Emitter};
use crate::ast::{Builtin as B, Expr, Type, TypeKind};

impl<'a> Emitter<'a> {
    /// The runtime's type for the built-in structs the date module holds.
    pub(super) fn date_rust_type(&self, t: &Type) -> Option<String> {
        let builtin = t.kind == TypeKind::Struct && t.st.is_some_and(|s| s.0 >= crate::sema::builtins::BUILTIN_BASE);
        if !builtin {
            return None;
        }
        Some(match t.name.as_str() {
            "date" => "Date".to_string(),
            "CalendarDay" => "CalendarDay".to_string(),
            "WeekdayName" => "WeekdayName".to_string(),
            _ => return None,
        })
    }

    pub(super) fn date_builtin(&self, e: &Expr) -> Option<String> {
        let int = Type::of(TypeKind::Int);
        let real = Type::of(TypeKind::Real);
        let n = |i: usize| e.a.get(i).map_or("0".to_string(), |a| format!("(({}) as i32)", self.as_type(a, &int, Ek::default())));
        let f = |i: usize| e.a.get(i).map_or("0.0".to_string(), |a| format!("(({}) as f64)", self.as_type(a, &real, Ek::default())));
        let s = |i: usize| e.a.get(i).map_or("\"\"".to_string(), |a| format!("({})", self.ex(a, Ek::default())));
        let d = |i: usize| e.a.get(i).map_or("Date::default()".to_string(), |a| format!("({})", self.ex(a, Ek::default())));
        let obj = || e.object.as_deref().map_or_else(|| self.todo("a date method of nothing"), |o| format!("({})", self.ex(o, Ek::default())));
        let method = |name: &str| format!("{}.{name}()", obj());
        let with_int = |name: &str| format!("{}.{name}({})", obj(), n(0));
        let with_date = |name: &str| format!("{}.{name}(&{})", obj(), d(0));
        let add_ms = |each: &str| format!("{}.add_ms(({} * {each}) as i64)", obj(), f(0));
        let text = |i: usize| e.a.get(i).is_some_and(|a| a.ty.kind == TypeKind::String);
        // formatDate(d, "yyyy") or with a format number
        let formatted = |by_number: &str| if text(1) { format!("{}.format_pattern(&{})", d(0), s(1)) } else { format!("{}.{by_number}({})", d(0), n(1)) };
        Some(match e.builtin {
            B::DateNow if e.a.is_empty() => "date::now()".to_string(),
            B::DateNow => format!("date::now_in(&{})", s(0)),
            B::DateToday => "date::today()".to_string(),
            B::DateInvalid => "Date::invalid()".to_string(),
            B::DateFromString if e.a.len() > 1 => format!("date::parse::from_string_pattern(&{}, &{})", s(0), s(1)),
            B::DateFromString => format!("date::parse::from_string(&{})", s(0)),
            B::DateFromMs | B::DateFromSecs => {
                let ms = if e.builtin == B::DateFromMs { format!("({}) as i64", f(0)) } else { format!("({} * 1000.0) as i64", f(0)) };
                if e.a.len() > 1 {
                    // an unknown zone is handle -1, which makes no date
                    format!("date::from_epoch_ms_in({ms}, date::zone::find(&{}).unwrap_or(-1))", s(1))
                } else {
                    format!("date::from_epoch_ms({ms})")
                }
            }
            B::DateYmd => {
                let all: Vec<String> = (0..7).map(|i| if i < e.a.len() { n(i) } else { "0".to_string() }).collect();
                format!("date::from_ymd({})", all.join(", "))
            }
            B::DateLeapYearOf => format!("date::is_leap_year({})", n(0)),
            B::DateDaysInYearOf => format!("date::days_in_year({})", n(0)),
            B::DateWeeksInYearOf => format!("date::weeks_in_year({})", n(0)),
            B::DateDaysInMonthOf => format!("date::days_in_month({}, {})", n(0), n(1)),
            B::DateLocalZone => "date::local_zone()".to_string(),
            B::DateZones => "date::zone::zones()".to_string(),
            B::DateFormatDuration => format!("date::relative::format_duration(({}) as i64)", f(0)),
            B::DateFormatRelative => format!("date::relative::format_relative({}, &{})", n(0), s(1)),
            B::DateMonthName => format!("date::month_name({}, {})", n(0), n(1)),
            B::DateDayName => format!("date::day_name({}, {})", n(0), n(1)),
            B::DateFirstDay => "date::first_day_of_week()".to_string(),
            B::FormatDate => formatted("format"),
            B::FormatTime => formatted("time_format"),
            B::FormatDateTime => formatted("format_date_time"),
            B::LocaleTimeFormat => format!("date::time_pattern({})", n(0)),
            // strings and Locale by the active language, or the one named
            B::MakeLocale => format!("rdil_ui::generated::i18n::dil_locale_name(&{})", s(0)),
            B::LocaleMonthName | B::LocaleStandaloneMonthName | B::LocaleDayName | B::LocaleStandaloneDayName => {
                let month = matches!(e.builtin, B::LocaleMonthName | B::LocaleStandaloneMonthName);
                let alone = matches!(e.builtin, B::LocaleStandaloneMonthName | B::LocaleStandaloneDayName);
                format!("date::{}(&{}, {}, {}, {alone})", if month { "month_name_in" } else { "day_name_in" }, obj(), n(0), n(1))
            }
            B::LocaleFromString => format!("rdil_ui::generated::i18n::parse_number_as(&{}, &{})", s(0), s(1)),
            B::LocaleCompare => {
                let locale = if e.a.len() > 1 { format!("Some(&{})", s(1)) } else { "None".to_string() };
                let options = if e.a.len() > 2 { s(2) } else { r#""""#.to_string() };
                format!("rdil_ui::generated::collate::compare(&{}, &{}, &rdil_ui::generated::collate::Options::parse(&{options}), {locale})", obj(), s(0))
            }
            B::Normalize => {
                let form = if e.a.is_empty() { r#""NFC""#.to_string() } else { s(0) };
                format!("rdil_ui::generated::normalize::normalize(&{}, if &*{form} == \"NFD\" {{ rdil_ui::generated::normalize::Form::Nfd }} else {{ rdil_ui::generated::normalize::Form::Nfc }})", obj())
            }
            B::ToLocaleUpperCase | B::ToLocaleLowerCase => {
                let f = if e.builtin == B::ToLocaleUpperCase { "upper_locale" } else { "lower_locale" };
                let lang = if e.a.is_empty() { "rdil_ui::generated::i18n::current_language()".to_string() } else { s(0) };
                format!("rdil_ui::generated::locale_case::{f}(&{}, &{lang})", obj())
            }
            B::CalendarDays => format!("date::calendar_days({}, {})", n(0), n(1)),
            B::CalendarWeekdays => "date::calendar_weekdays()".to_string(),
            B::DateYear => method("year"),
            B::DateMonth => method("month"),
            B::DateDay => method("day"),
            B::DateWeekday => method("weekday"),
            B::DateHours => method("hours"),
            B::DateMinutes => method("minutes"),
            B::DateSeconds => method("seconds"),
            B::DateMillis => method("millis"),
            B::DateIsValid => method("valid"),
            B::DateStartOfDay => method("start_of_day"),
            B::DateEndOfDay => method("end_of_day"),
            B::DateStartOfWeek => method("start_of_week"),
            B::DateEndOfWeek => method("end_of_week"),
            B::DateStartOfMonth => method("start_of_month"),
            B::DateEndOfMonth => method("end_of_month"),
            B::DateStartOfYear => method("start_of_year"),
            B::DateEndOfYear => method("end_of_year"),
            B::DateAddDays => with_int("add_days"),
            B::DateAddMonths => with_int("add_months"),
            B::DateAddYears => with_int("add_years"),
            B::DateWithYear => with_int("with_year"),
            B::DateWithMonth => with_int("with_month"),
            B::DateWithDate => with_int("with_day"),
            B::DateWithTime => {
                let all: Vec<String> = (0..4).map(|i| if i < e.a.len() { n(i) } else { "0".to_string() }).collect();
                format!("{}.with_time({})", obj(), all.join(", "))
            }
            B::DateAddHours => add_ms("3600000.0"),
            B::DateAddMinutes => add_ms("60000.0"),
            B::DateAddSecs => add_ms("1000.0"),
            B::DateAddMSecs => format!("{}.add_ms(({}) as i64)", obj(), f(0)),
            B::DateDaysTo => with_date("days_to"),
            B::DateSameDay => with_date("same_day"),
            B::DateMonthsTo => with_date("months_to"),
            B::DateYearsTo => with_date("years_to"),
            // whole seconds, cut toward zero: secsTo is msecsTo / 1000
            B::DateSecsTo => format!("(({}.ms_to(&{}) / 1000) as f64)", obj(), d(0)),
            B::DateMSecsTo => format!("({}.ms_to(&{}) as f64)", obj(), d(0)),
            B::DateGetTime => format!("({}.to_epoch_ms() as f64)", obj()),
            B::DateTzOffset => format!("(-{}.utc_offset())", obj()),
            B::DateUtcOffset => method("utc_offset"),
            B::DateIsDst => method("is_dst"),
            B::DateZoneId => method("zone_id"),
            B::DateToZone => format!("{}.to_zone_named(&{})", obj(), s(0)),
            B::DateWithZone => format!("{}.with_zone(&{})", obj(), s(0)),
            B::DateToUtc => method("to_utc"),
            B::DateToLocal => method("to_local"),
            B::DateToIsoString => method("to_iso_string"),
            B::DateDayOfYear => method("day_of_year"),
            B::DateWeekNumber => method("iso_week"),
            B::DateWeekYear => method("iso_week_year"),
            B::DateDaysInMonth => format!("{{ let dil_d = {}; if dil_d.valid() {{ date::days_in_month(dil_d.year(), dil_d.month()) }} else {{ 0 }} }}", obj()),
            B::DateIsLeapYear => format!("{{ let dil_d = {}; dil_d.valid() && date::is_leap_year(dil_d.year()) }}", obj()),
            B::DateToRelative if e.a.is_empty() => format!("date::relative::relative(&{})", obj()),
            B::DateToRelative => format!("date::relative::relative_to(&{}, &{})", obj(), d(0)),
            _ => return None,
        })
    }
}
