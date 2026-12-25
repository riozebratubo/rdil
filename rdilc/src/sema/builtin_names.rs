//! Builtins, first part (dil_sema.cpp 35997..36436): the builtin name tables
//! (builtin_table, date_builtin, string_table), outside_screen(), namespaced_builtin(),
//! builtin_candidates(), string_builtin(), string_candidates(), builtin_args(),
//! typed_args(), typed_rest(), pattern_arg(), all_int(), number_args().
//!
//! Math, String, Number and Dil functions, compiled rather than dispatched. Each
//! namespace is a table rather than a chain of comparisons, so that the same list answers
//! both "is this one?" and "which are there?" -- the second being what a misspelling is
//! measured against.

use super::env::Env;
use super::run::Sema;
use super::types::is_regexp;
use crate::ast::*;
use crate::parser::{type_is_number, type_name};

type BuiltinName = (&'static str, Builtin);

use Builtin as B;

const MATH: &[BuiltinName] = &[
    ("min", B::Min),
    ("max", B::Max),
    ("abs", B::Abs),
    ("floor", B::Floor),
    ("ceil", B::Ceil),
    ("round", B::Round),
    ("trunc", B::Trunc),
    ("sqrt", B::Sqrt),
    ("pow", B::Pow),
    ("sin", B::Sin),
    ("cos", B::Cos),
    ("atan2", B::Atan2),
    ("log", B::Log),
    ("exp", B::Exp),
    ("tan", B::Tan),
    ("asin", B::Asin),
    ("acos", B::Acos),
    ("atan", B::Atan),
    ("log2", B::Log2),
    ("log10", B::Log10),
    ("sign", B::Sign),
    ("hypot", B::Hypot),
    ("cbrt", B::Cbrt),
    ("random", B::Random),
];
const DIL_FNS: &[BuiltinName] = &[
    ("rgba", B::Rgba),
    ("hsla", B::Hsla),
    ("darker", B::Darker),
    ("lighter", B::Lighter),
    ("tint", B::Tint),
    ("alpha", B::Alpha),
    ("point", B::MakePoint),
    ("size", B::MakeSize),
    ("rect", B::MakeRect),
    ("callLater", B::CallLater),
    ("vector2d", B::MakeVector2D),
    ("vector3d", B::MakeVector3D),
    ("matrix4x4", B::MakeMatrix4x4),
    ("vector4d", B::MakeVector4D),
    ("openUrlExternally", B::OpenUrlExternally),
    ("formatDate", B::FormatDate),
    ("formatTime", B::FormatTime),
    ("formatDateTime", B::FormatDateTime),
    ("hsva", B::Hsva),
    ("oklch", B::Oklch),
    ("oklchL", B::OklchL),
    ("oklchC", B::OklchC),
    ("oklchH", B::OklchH),
    ("luminance", B::Luminance),
    ("contrasting", B::Contrasting),
    ("colorEqual", B::ColorEqual),
    ("btoa", B::Btoa),
    ("atob", B::Atob),
    ("locale", B::MakeLocale),
];
/// JavaScript's String.fromCodePoint(); the rest of a string's functions are its own
/// (s.trim()). fromCharCode: what is written for a Font Awesome glyph, the same.
const STRING_NS: &[BuiltinName] = &[("fromCodePoint", B::FromCodePoint), ("fromCharCode", B::FromCodePoint)];
/// StandardPaths.standardLocations(StandardPaths.DownloadLocation).
const STANDARD_PATHS: &[BuiltinName] = &[("standardLocations", B::StandardLocations)];
/// Dates: `Date.ymd(2026, 8, 21)` is JavaScript's `new Date(2026, 8, 21)`, months counted
/// from 0 and every field free to run over. Names and the first day of the week are the
/// active language's.
const DATE: &[BuiltinName] = &[
    ("now", B::DateNow),
    ("ymd", B::DateYmd),
    ("monthName", B::DateMonthName),
    ("dayName", B::DateDayName),
    ("firstDayOfWeek", B::DateFirstDay),
    ("today", B::DateToday),
    ("fromString", B::DateFromString),
    ("fromMSecsSinceEpoch", B::DateFromMs),
    ("fromSecsSinceEpoch", B::DateFromSecs),
    ("invalid", B::DateInvalid),
    ("isLeapYear", B::DateLeapYearOf),
    ("daysInMonth", B::DateDaysInMonthOf),
    ("daysInYear", B::DateDaysInYearOf),
    ("weeksInYear", B::DateWeeksInYearOf),
    ("localZone", B::DateLocalZone),
    ("zones", B::DateZones),
    ("formatDuration", B::DateFormatDuration),
    ("formatRelative", B::DateFormatRelative),
];
/// What MonthGrid and DayOfWeekRow are made of, for a screen that draws its own.
const CALENDAR: &[BuiltinName] = &[("days", B::CalendarDays), ("weekdays", B::CalendarWeekdays)];
/// Reading the clipboard is `Clipboard.text`, a platform fact (kPlatform); writing it is
/// the only one that is a call.
const CLIPBOARD: &[BuiltinName] = &[
    ("setText", B::ClipboardSetText),
    ("setImage", B::ClipboardSetImage),
    ("saveImage", B::ClipboardSaveImage),
    ("setFiles", B::ClipboardSetFiles),
    ("setHtml", B::ClipboardSetHtml),
    ("setData", B::ClipboardSetData),
    ("hasFormat", B::ClipboardHasFormat),
    ("data", B::ClipboardData),
];
/// Immersive fullscreen and keep-awake: not a fact a screen reads back, so both are a call,
/// the same shape as Clipboard.setText().
const PLATFORM_NS: &[BuiltinName] = &[
    ("setFullScreen", B::PlatformSetFullScreen),
    ("setKeepAwake", B::PlatformSetKeepAwake),
    ("setEdgeToEdge", B::PlatformSetEdgeToEdge),
    ("setHideNavigationBar", B::PlatformSetHideNavigationBar),
    ("setTopGapColor", B::PlatformSetTopGapColor),
    ("vibrate", B::PlatformVibrate),
    ("hasPermission", B::PlatformHasPermission),
    ("requestPermission", B::PlatformRequestPermission),
];
/// Toast.show("Saved") and Toast.show("Saved", Toast.Long): Android's toast, which DIL draws
/// and queues itself.
const TOAST: &[BuiltinName] = &[("show", B::ToastShow)];
/// SystemToast.show("Saved"): the system's own toast, where it has one (Android); DIL's
/// drawn one elsewhere.
const SYSTEM_TOAST: &[BuiltinName] = &[("show", B::SystemToastShow)];
/// Notification.show(title, body), .schedule(title, body, atMs), .scheduleIn(title, body,
/// delayMs), .cancel(id): dil::notify. The facts (permitted, lastTap, tapCount) are
/// kPlatform's.
const NOTIFICATION: &[BuiltinName] = &[
    ("show", B::NotificationShow),
    ("schedule", B::NotificationSchedule),
    ("scheduleIn", B::NotificationScheduleIn),
    ("cancel", B::NotificationCancel),
    ("cancelAll", B::NotificationCancelAll),
    ("requestPermission", B::NotificationRequestPermission),
];
/// Work.schedule(task, data, delayMs), .schedulePeriodic(task, data, periodMs),
/// .cancel(tag), .download(url, path, title), .systemDownload(url, path, title),
/// .cancelDownload(id): dil::work.
const WORK: &[BuiltinName] = &[
    ("schedule", B::WorkSchedule),
    ("schedulePeriodic", B::WorkSchedulePeriodic),
    ("cancel", B::WorkCancel),
    ("download", B::WorkDownload),
    ("systemDownload", B::WorkSystemDownload),
    ("cancelDownload", B::WorkCancelDownload),
];
/// Dil.taskbarProgress.start([window]), .set(percent[, window]), .pause, .error, .end,
/// .available(): dil::taskbar_progress. Reached through method()'s Dil.taskbarProgress
/// branch ("$taskbarProgress" is no name a .dil can write).
const TASKBAR: &[BuiltinName] = &[
    ("available", B::TaskbarAvailable),
    ("start", B::TaskbarStart),
    ("set", B::TaskbarSet),
    ("pause", B::TaskbarPause),
    ("error", B::TaskbarError),
    ("end", B::TaskbarEnd),
];
/// Material.color(Material.Red, Material.Shade600), and the shading of any colour, for the
/// material2 style and the screens written for it.
const MATERIAL: &[BuiltinName] = &[
    ("color", B::MaterialColor),
    ("shade", B::MaterialShade),
    ("shadowOffset", B::MaterialShadowOffset),
    ("shadowBlur", B::MaterialShadowBlur),
    ("shadowSpread", B::MaterialShadowSpread),
];

pub fn builtin_table(qual: &str) -> &'static [BuiltinName] {
    match qual {
        "Math" => MATH,
        "Material" => MATERIAL,
        "Clipboard" => CLIPBOARD,
        "Platform" => PLATFORM_NS,
        "Toast" => TOAST,
        "SystemToast" => SYSTEM_TOAST,
        "Notification" => NOTIFICATION,
        "Work" => WORK,
        "$taskbarProgress" => TASKBAR,
        "Date" => DATE,
        "Calendar" => CALENDAR,
        "String" => STRING_NS,
        "StandardPaths" => STANDARD_PATHS,
        _ => DIL_FNS,
    }
}

const DATE_METHODS: &[BuiltinName] = &[
    ("getFullYear", B::DateYear),
    ("getMonth", B::DateMonth),
    ("getDate", B::DateDay),
    ("getDay", B::DateWeekday),
    ("getHours", B::DateHours),
    ("getMinutes", B::DateMinutes),
    ("getSeconds", B::DateSeconds),
    ("getMilliseconds", B::DateMillis),
    ("isValid", B::DateIsValid),
    ("startOfDay", B::DateStartOfDay),
    ("addDays", B::DateAddDays),
    ("addMonths", B::DateAddMonths),
    ("daysTo", B::DateDaysTo),
    ("sameDay", B::DateSameDay),
    ("getTime", B::DateGetTime),
    ("getTimezoneOffset", B::DateTzOffset),
    ("utcOffset", B::DateUtcOffset),
    ("isDaylightTime", B::DateIsDst),
    ("timeZoneId", B::DateZoneId),
    ("toZone", B::DateToZone),
    ("withZone", B::DateWithZone),
    ("toUTC", B::DateToUtc),
    ("toLocalTime", B::DateToLocal),
    ("toISOString", B::DateToIsoString),
    ("dayOfYear", B::DateDayOfYear),
    ("weekNumber", B::DateWeekNumber),
    ("weekYear", B::DateWeekYear),
    ("daysInMonth", B::DateDaysInMonth),
    ("isLeapYear", B::DateIsLeapYear),
    ("addYears", B::DateAddYears),
    ("addHours", B::DateAddHours),
    ("addMinutes", B::DateAddMinutes),
    ("addSecs", B::DateAddSecs),
    ("addMSecs", B::DateAddMSecs),
    ("withYear", B::DateWithYear),
    ("withMonth", B::DateWithMonth),
    ("withDate", B::DateWithDate),
    ("withTime", B::DateWithTime),
    ("endOfDay", B::DateEndOfDay),
    ("startOfWeek", B::DateStartOfWeek),
    ("endOfWeek", B::DateEndOfWeek),
    ("startOfMonth", B::DateStartOfMonth),
    ("endOfMonth", B::DateEndOfMonth),
    ("startOfYear", B::DateStartOfYear),
    ("endOfYear", B::DateEndOfYear),
    ("monthsTo", B::DateMonthsTo),
    ("yearsTo", B::DateYearsTo),
    ("secsTo", B::DateSecsTo),
    ("msecsTo", B::DateMSecsTo),
    ("toRelative", B::DateToRelative),
];

/// A string's own functions: JavaScript's names, and Slint's where it has one JavaScript
/// lacks (toFloat, isFloat -- isEmpty and characterCount are members, read without
/// parentheses, as Slint's are).
const STRING_METHODS: &[BuiltinName] = &[
    ("toUpperCase", B::ToUpperCase),
    ("toLowerCase", B::ToLowerCase),
    ("trim", B::Trim),
    ("trimStart", B::TrimStart),
    ("trimEnd", B::TrimEnd),
    ("startsWith", B::StartsWith),
    ("endsWith", B::EndsWith),
    ("includes", B::Includes),
    ("slice", B::Slice),
    ("substring", B::Substring),
    ("charAt", B::CharAt),
    ("at", B::At),
    ("codePointAt", B::CodePointAt),
    ("indexOf", B::IndexOf),
    ("lastIndexOf", B::LastIndexOf),
    ("split", B::Split),
    ("replace", B::Replace),
    ("replaceAll", B::ReplaceAll),
    ("padStart", B::PadStart),
    ("padEnd", B::PadEnd),
    ("repeat", B::Repeat),
    ("toFloat", B::ToFloat),
    ("isFloat", B::IsFloat),
    ("toInt", B::ToInt),
    ("isInt", B::IsInt),
    ("equalsIgnoreCase", B::EqualsIgnoreCase),
    ("compareIgnoreCase", B::CompareIgnoreCase),
    ("localeCompare", B::LocaleCompare),
    ("normalize", B::Normalize),
    ("toLocaleUpperCase", B::ToLocaleUpperCase),
    ("toLocaleLowerCase", B::ToLocaleLowerCase),
    ("match", B::Match),
    ("search", B::Search),
    ("matchAll", B::MatchAll),
    ("arg", B::Arg),
];

/// Whether every argument is an int, so Math.min(1, 2) stays an int.
pub fn all_int(e: &Expr) -> bool {
    e.a.iter().all(|a| a.ty.kind == TypeKind::Int)
}

fn count_range(least: usize, most: usize) -> String {
    if least == most { least.to_string() } else { format!("{least} to {most}") }
}

impl Sema<'_> {
    /// What every builtin that reaches outside the screen does: allowed in a handler (which
    /// it marks as writing), refused in a binding.
    pub fn outside_screen(&mut self, e: &mut Expr, env: &Env, what: &str, result: Type) -> Type {
        if env.fn_ >= 0 {
            self.wrote(env, &format!("calls '{what}()'"));
        } else if env.slot.is_some() {
            self.d.error(e.loc, format!("'{what}' reaches outside the screen, so it belongs in a handler rather than a binding"));
        }
        e.ty = result;
        e.ty.clone()
    }

    pub fn namespaced_builtin(&self, qual: &str, n: &str) -> Builtin {
        builtin_table(qual).iter().find(|b| b.0 == n).map_or(Builtin::None, |b| b.1)
    }

    pub fn builtin_candidates(&self, qual: &str) -> Vec<String> {
        builtin_table(qual).iter().map(|b| b.0.to_string()).collect()
    }

    pub fn date_builtin(&self, n: &str) -> Builtin {
        DATE_METHODS.iter().find(|b| b.0 == n).map_or(Builtin::None, |b| b.1)
    }

    pub fn string_builtin(&self, n: &str) -> Builtin {
        STRING_METHODS.iter().find(|b| b.0 == n).map_or(Builtin::None, |b| b.1)
    }

    pub fn string_candidates(&self) -> Vec<String> {
        STRING_METHODS.iter().map(|b| b.0.to_string()).collect()
    }

    /// Checks the argument count, and each argument against `want`. Returns false when the
    /// count was wrong, in which case the result type is unknown.
    pub fn builtin_args(&mut self, f: &mut File, e: &mut Expr, env: &Env, what: &str, least: usize, most: usize, want: &Type) -> bool {
        let n = e.a.len();
        if n < least || n > most {
            self.d.error(e.loc, format!("'{what}' takes {} argument(s), got {n}", count_range(least, most)));
        }
        for a in &mut e.a {
            let mut sub = env.clone();
            sub.length = false;
            let got = self.check(f, a, &mut sub, want.clone());
            self.reject_percent(a);
            if want.kind == TypeKind::Real && !type_is_number(&got) && got.kind != TypeKind::Unknown {
                self.d.error(a.loc, format!("'{what}' needs a number, not {}", type_name(&got)));
            } else if want.kind != TypeKind::Real {
                self.require_assignable(f, &got, want, a.loc, &format!("an argument of '{what}'"));
            }
        }
        n >= least && n <= most
    }

    /// Arguments of different types, in order: at least `least` of them and at most as many
    /// as `types` names.
    pub fn typed_args(&mut self, f: &mut File, e: &mut Expr, env: &mut Env, what: &str, least: usize, types: &[Type]) {
        self.typed_rest(f, e, env, what, least, types.len(), types, 0);
    }

    /// The same from argument `first` on, the ones before it already checked; `least` and
    /// `most` count every argument.
    #[allow(clippy::too_many_arguments)]
    pub fn typed_rest(&mut self, f: &mut File, e: &mut Expr, env: &mut Env, what: &str, least: usize, most: usize, types: &[Type], first: usize) {
        let n = e.a.len();
        if n < least || n > most {
            self.d.error(e.loc, format!("'{what}' takes {} argument(s), got {n}", count_range(least, most)));
        }
        for (k, want) in types.iter().enumerate() {
            let i = first + k;
            if i >= e.a.len() {
                break;
            }
            let mut sub = env.clone();
            sub.length = false;
            let got = self.check_assign(f, &mut e.a[i], &mut sub, want);
            self.reject_percent(&e.a[i]);
            let at = e.a[i].loc;
            self.require_assignable(f, &got, want, at, &format!("an argument of '{what}'"));
        }
        for i in first + types.len()..e.a.len() {
            self.check(f, &mut e.a[i], env, Type::default());
        }
    }

    /// The first argument of split/replace/match/search: a regexp, or a string where
    /// `string_too`.
    pub fn pattern_arg(&mut self, f: &mut File, e: &mut Expr, env: &Env, what: &str, string_too: bool) {
        if e.a.is_empty() {
            return;
        }
        let mut sub = env.clone();
        sub.length = false;
        let got = self.check(f, &mut e.a[0], &mut sub, Type::default());
        if got.kind == TypeKind::Unknown || is_regexp(f, &got) || (string_too && got.kind == TypeKind::String) {
            return;
        }
        let takes = if string_too { "a string or a regexp" } else { "a regexp, as in /[0-9]+/" };
        self.d.error(e.a[0].loc, format!("'{what}' takes {takes}, not {}", type_name(&got)));
    }

    /// The arguments of Math.min, max, abs and sign: numbers, each of the type it has by
    /// itself, since the answer is an int when they all are (review 2026-11-11). False when
    /// the count was wrong.
    pub fn number_args(&mut self, f: &mut File, e: &mut Expr, env: &Env, what: &str, least: usize, most: usize) -> bool {
        let n = e.a.len();
        if n < least || n > most {
            self.d.error(e.loc, format!("'{what}' takes {} argument(s), got {n}", count_range(least, most)));
        }
        for a in &mut e.a {
            let mut sub = env.clone();
            sub.length = false;
            let got = self.check(f, a, &mut sub, Type::default());
            self.reject_percent(a);
            if !type_is_number(&got) && got.kind != TypeKind::Unknown {
                self.d.error(a.loc, format!("'{what}' needs a number, not {}", type_name(&got)));
            }
        }
        n >= least && n <= most
    }
}
