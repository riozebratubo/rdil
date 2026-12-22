//! Date.fromString: ISO 8601 / RFC 3339 / RFC 9557 text, and text a date pattern writes
//! (DIL's dil_date_parse.cpp). Only an app that reads dates out of text calls it, so LTO
//! drops it from the rest.
//!
//! Positions are bytes of the UTF-8 text, as in DIL.

use super::{
    DAY, Date, Lang, days_from_civil, days_in_month, days_in_year, english, fixed_zone, from_epoch_ms_in, lang, make,
    offset_text, short_day, short_month, today, utc_zone, weekday_of, weeks_in_year, zone,
};
use crate::unicode;

fn digit(c: u8) -> bool {
    c.is_ascii_digit()
}

/// Exactly `n` digits at `i`.
fn fixed_digits(s: &[u8], i: &mut usize, n: usize) -> Option<i32> {
    if *i + n > s.len() {
        return None;
    }
    let mut v = 0;
    for &c in &s[*i..*i + n] {
        if !digit(c) {
            return None;
        }
        v = v * 10 + (c - b'0') as i32;
    }
    *i += n;
    Some(v)
}

/// `least` to `most` digits at `i`.
fn some_digits(s: &[u8], i: &mut usize, least: usize, most: usize) -> Option<i32> {
    let mut v = 0;
    let mut k = 0;
    while *i + k < s.len() && k < most && digit(s[*i + k]) {
        v = v * 10 + (s[*i + k] - b'0') as i32;
        k += 1;
    }
    if k < least {
        return None;
    }
    *i += k;
    Some(v)
}

/// A fraction of a second after '.' or ',', as milliseconds (truncated); 0 when none.
fn fraction(s: &[u8], i: &mut usize) -> i32 {
    if *i >= s.len() || (s[*i] != b'.' && s[*i] != b',') {
        return 0;
    }
    let mut k = *i + 1;
    let (mut v, mut n) = (0, 0);
    while k < s.len() && digit(s[k]) {
        if n < 3 {
            v = v * 10 + (s[k] - b'0') as i32;
            n += 1;
        }
        k += 1;
    }
    if k == *i + 1 {
        return 0;
    }
    while n < 3 {
        v *= 10;
        n += 1;
    }
    *i = k;
    v
}

/// "Z", "+02:00", "+0200", "+02", "-03" (and U+2212 for the minus): (ms east of UTC, is "Z").
fn iso_offset(s: &[u8], i: &mut usize) -> Option<(i64, bool)> {
    if *i < s.len() && (s[*i] == b'Z' || s[*i] == b'z') {
        *i += 1;
        return Some((0, true));
    }
    const MINUS: &[u8] = "\u{2212}".as_bytes();
    let sign;
    if s[*i..].starts_with(MINUS) {
        sign = -1;
        *i += 3;
    } else if *i < s.len() && (s[*i] == b'+' || s[*i] == b'-') {
        sign = if s[*i] == b'-' { -1 } else { 1 };
        *i += 1;
    } else {
        return None;
    }
    let h = fixed_digits(s, i, 2)?;
    let mut m = 0;
    if *i < s.len() && s[*i] == b':' {
        *i += 1;
        m = fixed_digits(s, i, 2)?;
    } else if let Some(v) = fixed_digits(s, i, 2) {
        m = v;
    }
    // seconds in an offset (RFC 9557 allows them): read and dropped
    if *i < s.len() && s[*i] == b':' && *i + 2 < s.len() && digit(s[*i + 1]) {
        *i += 1;
        let _ = fixed_digits(s, i, 2);
    }
    if h > 23 || m > 59 {
        return None;
    }
    Some((sign * (h as i64 * 3_600_000 + m as i64 * 60_000), false))
}

/// The day a year, month (1..12) and day name, when it exists.
fn day_of(y: i64, m: i32, d: i32) -> Option<i64> {
    if !(1..=12).contains(&m) || d < 1 || !(-5_000_000..=5_000_000).contains(&y) || d > days_in_month(y as i32, m - 1) {
        return None;
    }
    Some(days_from_civil(y, m, d) as i64)
}

/// Puts a parsed wall clock in its zone: an IANA one in brackets (the instant the offset
/// fixes, when there is one too), else the offset's, else the machine's.
fn place(days: i64, ms: i64, offset: Option<(i64, bool)>, bracket: &str) -> Date {
    if !bracket.is_empty() {
        let Some(z) = zone::find(bracket) else { return Date::invalid() };
        return match offset {
            Some((off, _)) => from_epoch_ms_in(days * DAY + ms - off, z),
            None => make(days, ms, z),
        };
    }
    match offset {
        Some((off, utc)) => {
            let z = if utc || off == 0 { Some(utc_zone()) } else { fixed_zone(&offset_text(off, true)) };
            // an offset past ±18:00 is no zone rdil has (DIL makes a date on zone -1 there)
            z.map_or_else(Date::invalid, |z| make(days, ms, z))
        }
        None => make(days, ms, 0),
    }
}

/// Date.fromString(text): ISO 8601 and its profiles. A date (YYYY-MM-DD, YYYYMMDD,
/// ±YYYYYY-MM-DD, YYYY-MM, YYYY-Www-D, YYYY-DDD), then a time after "T" or a blank, then
/// "Z" or an offset, then RFC 9557's "[Europe/Paris]". No offset: the machine's clock; an
/// offset: that fixed zone; a bracketed name: that zone (at the instant the offset fixes).
/// Invalid for anything else.
pub fn from_string(text: &str) -> Date {
    let s = text.trim_matches([' ', '\t', '\n', '\r']).as_bytes();
    parse_iso(s).unwrap_or_default()
}

fn parse_iso(s: &[u8]) -> Option<Date> {
    let mut i = 0;
    let y: i64 = if i < s.len() && (s[i] == b'+' || s[i] == b'-') {
        let sign = if s[i] == b'-' { -1 } else { 1 };
        i += 1;
        let yy = fixed_digits(s, &mut i, 6)?;
        if sign < 0 && yy == 0 {
            return None;
        }
        sign * yy as i64
    } else {
        fixed_digits(s, &mut i, 4)? as i64
    };
    let days: i64;
    if i < s.len() && s[i] == b'-' {
        i += 1;
        if i < s.len() && s[i] == b'W' {
            // a week date: the Monday of ISO week `w`, then the weekday 1..7
            i += 1;
            let w = fixed_digits(s, &mut i, 2)?;
            let mut wd = 1;
            if i < s.len() && s[i] == b'-' {
                i += 1;
                wd = fixed_digits(s, &mut i, 1)?;
            }
            if w < 1 || w > weeks_in_year(y as i32) || !(1..=7).contains(&wd) {
                return None;
            }
            let jan4 = days_from_civil(y, 1, 4);
            days = jan4 as i64 - ((weekday_of(jan4) + 6) % 7) as i64 + (w - 1) as i64 * 7 + (wd - 1) as i64;
        } else {
            let mut k = i;
            match fixed_digits(s, &mut k, 3) {
                Some(n) if k == s.len() || !digit(s[k]) => {
                    // an ordinal date: the day of the year
                    i = k;
                    if n < 1 || n > days_in_year(y as i32) {
                        return None;
                    }
                    days = days_from_civil(y, 1, 1) as i64 + n as i64 - 1;
                }
                _ => {
                    let m = fixed_digits(s, &mut i, 2)?;
                    let mut d = 1;
                    if i < s.len() && s[i] == b'-' {
                        i += 1;
                        d = fixed_digits(s, &mut i, 2)?;
                    }
                    days = day_of(y, m, d)?;
                }
            }
        }
    } else {
        let m = fixed_digits(s, &mut i, 2)?;
        let d = fixed_digits(s, &mut i, 2)?;
        days = day_of(y, m, d)?;
    }

    // the time: THH:MM:SS.sss or THHMMSS; a blank for the T, as RFC 3339 allows
    let mut ms: i64 = 0;
    if i < s.len() && matches!(s[i], b'T' | b't' | b' ') {
        i += 1;
        let h = fixed_digits(s, &mut i, 2)?;
        let (mut mi, mut sec, mut frac) = (0, 0, 0);
        if i < s.len() && s[i] == b':' {
            i += 1;
            mi = fixed_digits(s, &mut i, 2)?;
            if i < s.len() && s[i] == b':' {
                i += 1;
                sec = fixed_digits(s, &mut i, 2)?;
                frac = fraction(s, &mut i);
            }
        } else if let Some(m2) = fixed_digits(s, &mut i, 2) {
            mi = m2;
            if let Some(s2) = fixed_digits(s, &mut i, 2) {
                sec = s2;
                frac = fraction(s, &mut i);
            }
        }
        // 24:00 is the end of the day: the next one's midnight
        if !(h == 24 && mi == 0 && sec == 0 && frac == 0) && (h > 23 || mi > 59 || sec > 60) {
            return None;
        }
        if sec == 60 {
            sec = 59; // a leap second, which rdil's clock does not have: the second before it
        }
        ms = h as i64 * 3_600_000 + mi as i64 * 60_000 + sec as i64 * 1000 + frac as i64;
    }

    let mut offset = None;
    if i < s.len() && s[i] != b'[' {
        offset = Some(iso_offset(s, &mut i)?);
    }

    // RFC 9557: "[Europe/Paris]" (or "[!Europe/Paris]"), and annotations such as
    // "[u-ca=gregory]", which are not a zone and are let be
    let mut bracket = String::new();
    while i < s.len() && s[i] == b'[' {
        let e = s[i..].iter().position(|&c| c == b']')? + i;
        let mut inner = &s[i + 1..e];
        if inner.first() == Some(&b'!') {
            inner = &inner[1..];
        }
        if !inner.contains(&b'=') {
            if !bracket.is_empty() || inner.is_empty() {
                return None;
            }
            bracket = String::from_utf8_lossy(inner).into_owned();
        }
        i = e + 1;
    }
    if i != s.len() {
        return None;
    }
    Some(place(days, ms, offset, &bracket))
}

// ---- a pattern -------------------------------------------------------------------------------

/// A language's names, for reading them back.
struct Names {
    /// long, inside a date
    months: [&'static str; 12],
    months_alone: [&'static str; 12],
    months_short: [&'static str; 12],
    months_short_alone: [&'static str; 12],
    days: [&'static str; 7],
    days_short: [&'static str; 7],
    days_short_fmt: [&'static str; 7],
    am: &'static str,
    pm: &'static str,
}

fn names_of(l: &Lang) -> Names {
    Names {
        months: l.months_fmt.unwrap_or(l.months),
        months_alone: l.months,
        months_short: core::array::from_fn(|i| short_month(l, i, true)),
        months_short_alone: l.months_short,
        days: l.days,
        days_short: l.days_short,
        days_short_fmt: core::array::from_fn(|i| short_day(l, i, true)),
        am: l.am,
        pm: l.pm,
    }
}

fn english_names() -> Names {
    let l = english();
    Names {
        months: l.months,
        months_alone: l.months,
        months_short: l.months_short,
        months_short_alone: l.months_short,
        days: l.days,
        days_short: l.days_short,
        days_short_fmt: l.days_short,
        am: l.am,
        pm: l.pm,
    }
}

/// The longest of `names` (lower-cased) that `lower` starts with at `i`: its index, and
/// the end.
fn match_name(lower: &[u8], i: usize, names: &[&str]) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize)> = None;
    for (k, n) in names.iter().enumerate() {
        if n.is_empty() {
            continue;
        }
        let n = unicode::lower(n);
        if n.len() > best.map_or(0, |b| b.1 - i) && lower[i..].starts_with(n.as_bytes()) {
            best = Some((k, i + n.len()));
        }
    }
    best
}

/// The longest match over several lists (the first list wins a tie).
fn match_names(lower: &[u8], i: &mut usize, lists: &[&[&str]]) -> Option<usize> {
    let mut best: Option<(usize, usize)> = None;
    for l in lists {
        if let Some(r) = match_name(lower, *i, l)
            && r.1 > best.map_or(*i, |b| b.1)
        {
            best = Some(r);
        }
    }
    let (k, end) = best?;
    *i = end;
    Some(k)
}

/// Date.fromString(text, pattern): text in the tokens `Date::format_pattern` writes,
/// names in the active language or English. A field the pattern lacks is today's (a
/// pattern with no date) or January / the 1st / this year; "yy" is the year within 50 of
/// now. Invalid when the text does not match or names a day that does not exist.
pub fn from_string_pattern(text: &str, pattern: &str) -> Date {
    parse_pattern(text.as_bytes(), pattern.as_bytes()).unwrap_or_default()
}

fn parse_pattern(text: &[u8], p: &[u8]) -> Option<Date> {
    let here = names_of(&lang());
    let en = english_names();
    // Names are matched without regard to case, on a lower-cased copy that the text's
    // offsets still index: case is folded only when that keeps every length.
    let lower_s = unicode::lower(core::str::from_utf8(text).unwrap_or(""));
    let lower: &[u8] = if lower_s.len() == text.len() { lower_s.as_bytes() } else { text };

    // "h" is a 12-hour clock when the pattern has an AM/PM marker, as in formatting
    let meridiem = {
        let (mut quoted, mut any) = (false, false);
        for &c in p {
            if c == b'\'' {
                quoted = !quoted;
            } else if !quoted && (c == b'A' || c == b'a') {
                any = true;
            }
        }
        any
    };

    let mut year: i64 = 0;
    let (mut month, mut day, mut hour, mut minute, mut second, mut ms) = (1, 1, 0, 0, 0, 0);
    let (mut weekday, mut pm): (Option<usize>, Option<usize>) = (None, None);
    let (mut has_year, mut has_month, mut has_day, mut yy) = (false, false, false, false);
    // which clock the hour was read on: 'h' with a marker is 12-hour, 'H' always 24-hour
    let (mut hour12, mut hour24) = (false, false);
    let mut offset: Option<(i64, bool)> = None;
    let mut zone_name = String::new();

    let mut i = 0usize;
    // the pattern's literal text, and a run of blanks in the text for one in the pattern
    let literal = |i: &mut usize, c: u8| -> Option<()> {
        if c == b' ' {
            if *i >= text.len() || text[*i] != b' ' {
                return None;
            }
            while *i < text.len() && text[*i] == b' ' {
                *i += 1;
            }
            return Some(());
        }
        if *i >= text.len() || text[*i] != c {
            return None;
        }
        *i += 1;
        Some(())
    };

    let mut k = 0usize;
    while k < p.len() {
        let c = p[k];
        if c == b'\'' {
            if k + 1 < p.len() && p[k + 1] == b'\'' {
                literal(&mut i, b'\'')?;
                k += 2;
                continue;
            }
            k += 1;
            while k < p.len() {
                if p[k] == b'\'' && k + 1 < p.len() && p[k + 1] == b'\'' {
                    literal(&mut i, b'\'')?;
                    k += 1;
                } else if p[k] == b'\'' {
                    break;
                } else {
                    literal(&mut i, p[k])?;
                }
                k += 1;
            }
            if k < p.len() {
                k += 1;
            }
            continue;
        }
        let mut run = 1;
        while k + run < p.len() && p[k + run] == c {
            run += 1;
        }
        let num = |i: &mut usize| if run == 1 { some_digits(text, i, 1, 2) } else { fixed_digits(text, i, 2) };
        match c {
            b'd' => {
                if run >= 3 {
                    let lng = run >= 4;
                    weekday = Some(if lng {
                        match_names(lower, &mut i, &[&here.days, &en.days])?
                    } else {
                        match_names(lower, &mut i, &[&here.days_short_fmt, &here.days_short, &en.days_short])?
                    });
                    k += if lng { 4 } else { 3 };
                } else {
                    day = num(&mut i)?;
                    has_day = true;
                    k += run;
                }
                continue;
            }
            b'M' => {
                if run >= 3 {
                    // a long name where a short one is asked, and the other way round, is still the month
                    let m = match_names(
                        lower,
                        &mut i,
                        &[&here.months, &here.months_alone, &here.months_short, &here.months_short_alone, &en.months, &en.months_short],
                    )?;
                    month = m as i32 + 1;
                    k += if run >= 4 { 4 } else { 3 };
                } else {
                    month = num(&mut i)?;
                    k += run;
                }
                has_month = true;
                continue;
            }
            b'y' => {
                if run >= 4 {
                    let mut sign = 1;
                    if i < text.len() && (text[i] == b'-' || text[i] == b'+') {
                        sign = if text[i] == b'-' { -1 } else { 1 };
                        i += 1;
                    }
                    // Up to six digits, for years past 9999; four, as read, when the
                    // field after it is digits too with nothing between ("yyyyMMdd").
                    let after = k + 4;
                    let next = p.get(after).copied().unwrap_or(0);
                    let mut mrun = 0;
                    while next == b'M' && after + mrun < p.len() && p[after + mrun] == b'M' {
                        mrun += 1;
                    }
                    let packed = (next != 0 && b"dyhHmsz".contains(&next)) || (next == b'M' && mrun < 3);
                    let v = some_digits(text, &mut i, 4, if packed { 4 } else { 6 })?;
                    year = sign * v as i64;
                    has_year = true;
                    k += 4;
                    continue;
                }
                if run >= 2 {
                    year = fixed_digits(text, &mut i, 2)? as i64;
                    has_year = true;
                    yy = true;
                    k += 2;
                    continue;
                }
                literal(&mut i, c)?;
                k += 1;
                continue;
            }
            b'h' | b'H' | b'm' | b's' => {
                let v = num(&mut i)?;
                match c {
                    b'm' => minute = v,
                    b's' => second = v,
                    _ => {
                        hour = v;
                        hour12 = c == b'h' && meridiem;
                        hour24 = !hour12;
                    }
                }
                k += run.min(2);
                if c == b'h' && meridiem && !(1..=12).contains(&v) {
                    return None;
                }
                continue;
            }
            b'z' => {
                let want = if run >= 3 { 3 } else { 1 };
                let from = i;
                let mut v = some_digits(text, &mut i, want, 3)?;
                for _ in i - from..3 {
                    v *= 10; // "5" is half a second
                }
                ms = v;
                k += run.min(3);
                continue;
            }
            b'A' | b'a' => {
                pm = Some(match_names(lower, &mut i, &[&[here.am, here.pm], &[en.am, en.pm]])?);
                k += if k + 1 < p.len() && matches!(p[k + 1], b'P' | b'p') { 2 } else { 1 };
                continue;
            }
            b't' => {
                let n = run.min(4);
                if n == 4 {
                    // a zone's name; or an offset, as tttt writes a zone with none
                    let mut e = i;
                    while e < text.len() && (text[e].is_ascii_alphanumeric() || b"/_+-:".contains(&text[e])) {
                        e += 1;
                    }
                    zone_name = String::from_utf8_lossy(&text[i..e]).into_owned();
                    if zone_name.is_empty() || zone::find(&zone_name).is_none() {
                        return None;
                    }
                    i = e;
                } else {
                    // "Z", "UTC", "GMT", "GMT-3", "-0300", "-03:00"; an abbreviation only
                    // as far as UTC and GMT go
                    let gmt = lower[i..].starts_with(b"utc") || lower[i..].starts_with(b"gmt");
                    if gmt {
                        i += 3;
                    }
                    if gmt && (i >= text.len() || (text[i] != b'+' && text[i] != b'-')) {
                        offset = Some((0, true));
                    } else if gmt {
                        // GMT-3, GMT+5:30
                        let sign = if text[i] == b'-' { -1 } else { 1 };
                        i += 1;
                        let h = some_digits(text, &mut i, 1, 2)?;
                        let mut m = 0;
                        if i < text.len() && text[i] == b':' {
                            i += 1;
                            m = fixed_digits(text, &mut i, 2)?;
                        }
                        offset = Some((sign * (h as i64 * 3_600_000 + m as i64 * 60_000), false));
                    } else {
                        offset = Some(iso_offset(text, &mut i)?);
                    }
                }
                k += n;
                continue;
            }
            _ => {}
        }
        for _ in 0..run {
            literal(&mut i, c)?;
        }
        k += run;
    }
    while i < text.len() && matches!(text[i], b' ' | b'\t' | b'\r' | b'\n') {
        i += 1;
    }
    if i != text.len() {
        return None;
    }

    // the fields the pattern lacks: today's date for a pattern with no date at all, else
    // January, the 1st, this year
    let now = today();
    if !has_year && !has_month && !has_day && weekday.is_none() {
        year = now.year() as i64;
        month = now.month() + 1;
        day = now.day();
    } else if !has_year {
        year = now.year() as i64;
    }
    if yy {
        // the year ending in those two digits that is within 50 years of now
        let ny = now.year() as i64;
        let mut y = ny - (ny % 100 + 100) % 100 + year;
        if y > ny + 50 {
            y -= 100;
        } else if y <= ny - 50 {
            y += 100;
        }
        year = y;
    }
    match pm {
        Some(pm) if hour12 => {
            if !(1..=12).contains(&hour) {
                return None;
            }
            hour = hour % 12 + if pm == 1 { 12 } else { 0 };
        }
        // on a 24-hour clock the marker only has to agree with the hour
        Some(pm) if hour24 && (hour < 12) != (pm == 0) => return None,
        _ => {}
    }
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    let days = day_of(year, month, day)?;
    // a weekday that is not that day's is text that contradicts itself 
    if weekday.is_some_and(|w| weekday_of(days as i32) != w as i32) {
        return None;
    }
    let t = hour as i64 * 3_600_000 + minute as i64 * 60_000 + second as i64 * 1000 + ms as i64;
    Some(place(days, t, offset, &zone_name))
}
