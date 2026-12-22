//! Locale data: how a language writes numbers, dates and times (DIL's `dil_locale`).
//!
//! Opt-in. A locale is one generated module (`tables::loc::<tag>`, from Unicode CLDR by
//! `tools/unicode/gen_locale.py`) that an app's `[package.metadata.rdil] locales` lists and
//! its generated code registers at startup. With none registered, number and date
//! formatting is the built-in rules'; with one registered for the active language, it
//! wins.
//!
//! A tag is matched whole first ("de-CH"), then without its last subtag, down to the
//! language ("de"); "zh-TW", "zh-HK", "zh-MO" and a Hant script read as "zh-Hant".
//! Calendars are Gregorian for every locale, and currencies are not formatted.

use std::sync::RwLock;

/// One locale's numbers, dates and relative time.
#[derive(Debug)]
pub struct Data {
    pub tag: &'static str,
    pub decimal: &'static str,
    pub group: &'static str,
    pub minus: &'static str,
    pub percent: &'static str,
    /// the locale's own ten digits, when they are not 0-9 (Arabic-Indic, Devanagari, ...)
    pub digits: Option<[&'static str; 10]>,
    /// digits in the lowest group; 0: no grouping
    pub group_primary: u8,
    /// in the others (Indian 3,2)
    pub group_secondary: u8,
    /// the leading group must have this many digits (Spanish, Polish: 2)
    pub min_grouping: u8,
    /// in a date, long ("января"); January first
    pub months: [&'static str; 12],
    /// alone, long ("январь")
    pub months_standalone: [&'static str; 12],
    pub months_short: [&'static str; 12],
    pub months_short_standalone: [&'static str; 12],
    pub months_narrow: [&'static str; 12],
    /// Sunday first
    pub days: [&'static str; 7],
    pub days_short: [&'static str; 7],
    pub days_narrow: [&'static str; 7],
    pub am: &'static str,
    pub pm: &'static str,
    /// DIL's patterns: dddd d MMMM yyyy
    pub date_long: &'static str,
    pub date_short: &'static str,
    /// HH:mm
    pub time_short_24: &'static str,
    /// h:mm AP
    pub time_short_12: &'static str,
    pub time_long_24: &'static str,
    pub time_long_12: &'static str,
    /// the locale's own clock, when the system says nothing
    pub time_24_default: bool,
    /// 0 Sunday .. 6 Saturday
    pub first_day: u8,
    /// CLDR's long relative-time patterns: [unit * 12 + past * 6 + plural category] for
    /// second, minute, hour, day, week, month, year
    pub relative: &'static [Option<&'static str>; 84],
    /// the words for -2..2 of each unit ("yesterday"): [unit * 5 + 2 + n]
    pub relative_words: &'static [Option<&'static str>; 35],
    /// the cardinal plural rule: 0 zero, 1 one, 2 two, 3 few, 4 many, 5 other
    pub plural: fn(i64) -> u8,
}

/// The relative time of the built-in date languages (en, pt, es, fr, de, it), used when
/// no locale table is registered for the active language.
#[derive(Debug)]
pub struct BuiltinRelative {
    pub tag: &'static str,
    pub relative: &'static [Option<&'static str>; 84],
    pub relative_words: &'static [Option<&'static str>; 35],
    pub plural: fn(i64) -> u8,
    /// the thousands separator
    pub group: &'static str,
    /// digits the leading group needs: 2 writes 1000 but 10.000
    pub min_grouping: u8,
}

static ALL: RwLock<Vec<&'static Data>> = RwLock::new(Vec::new());

/// Registers a locale's table (the app's generated code, at startup).
pub fn register(d: &'static Data) {
    let mut all = ALL.write().unwrap_or_else(|e| e.into_inner());
    match all.iter_mut().find(|e| e.tag == d.tag) {
        Some(e) => *e = d,
        None => all.push(d),
    }
}

/// The tags of every table registered.
pub fn tags() -> Vec<&'static str> {
    ALL.read().unwrap_or_else(|e| e.into_inner()).iter().map(|d| d.tag).collect()
}

fn same_tag(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes().zip(b.bytes()).all(|(x, y)| {
            let x = if x == b'_' { b'-' } else { x };
            x.eq_ignore_ascii_case(&y)
        })
}

/// The data for a language tag, or None: nothing registered for it.
pub fn find(tag: &str) -> Option<&'static Data> {
    let all = ALL.read().unwrap_or_else(|e| e.into_inner());
    if tag.is_empty() || all.is_empty() || tag.len() >= 64 {
        return None;
    }
    let b = tag.as_bytes();
    // "zh-TW", "zh-HK", "zh-MO" and a Hant script are Traditional Chinese
    if b.len() > 2 && b[0].eq_ignore_ascii_case(&b'z') && b[1].eq_ignore_ascii_case(&b'h') && !same_tag(tag, "zh-Hant") {
        let rest = &tag[3.min(tag.len())..];
        if ["TW", "HK", "MO", "Hant"].iter().any(|s| rest.contains(s))
            && let Some(d) = all.iter().find(|d| d.tag == "zh-Hant")
        {
            return Some(d);
        }
    }
    let mut n = tag.len();
    loop {
        if let Some(d) = all.iter().find(|d| same_tag(&tag[..n], d.tag)) {
            return Some(d);
        }
        // drop the last subtag: "de-CH" -> "de"
        while n > 0 && !matches!(b[n - 1], b'-' | b'_') {
            n -= 1;
        }
        if n <= 1 {
            return None;
        }
        n -= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tables::loc;

    #[test]
    fn find_by_tag_and_fallback() {
        for d in loc::ALL {
            register(d);
        }
        assert_eq!(find("de").unwrap().tag, "de");
        assert_eq!(find("de-CH").unwrap().tag, "de-CH");
        assert_eq!(find("de_LI").unwrap().tag, "de");
        assert_eq!(find("zh-TW").unwrap().tag, "zh-Hant");
        assert_eq!(find("zh-Hant-HK").unwrap().tag, "zh-Hant");
        assert_eq!(find("zh-CN").unwrap().tag, "zh");
        assert!(find("xx").is_none());
        let de = find("de").unwrap();
        assert_eq!(de.decimal, ",");
        assert_eq!((de.plural)(1), 1);
        assert_eq!((de.plural)(2), 5);
        assert_eq!(de.relative_words[3 * 5 + 2 - 1], Some("gestern"));
        assert_eq!(find("ar-EG").unwrap().digits.unwrap()[1], "١");
    }
}
