//! Dates as the user's settings write them (System Settings, Language & Region): NSDateFormatter.
//! A program started from the Dock has none of them in its environment, so the C library's locale
//! says nothing here.

#![allow(clippy::undocumented_unsafe_blocks, unused_unsafe)]

use super::objc::{self, Id, Obj, msg};
use crate::time::Parts;

fn formatter(template: &str) -> Obj {
    let f = objc::new_object(c"NSDateFormatter");
    // (the fields are the local moment already: written as if they were UTC's)
    let utc: Id = msg!(Id; objc::class(c"NSTimeZone"), "timeZoneForSecondsFromGMT:", 0isize => isize);
    msg!((); f.id(), "setTimeZone:", utc => Id);
    msg!((); f.id(), "setLocalizedDateFormatFromTemplate:", objc::ns_string(template) => Id);
    f
}

/// `p` as the user's settings write a short date and a time without seconds, twelve hours or
/// twenty-four. None when the system cannot say it.
pub fn short_date_time(p: &Parts) -> Option<String> {
    thread_local! {
        /// the date's and the time's, made once a thread
        static KEPT: (Obj, Obj) = {
            let _pool = objc::Pool::new();
            (formatter("yMd"), formatter("jm"))
        };
    }
    let _pool = objc::Pool::new();
    let seconds = crate::time::seconds_of(p) as f64;
    let when: Id = msg!(Id; objc::class(c"NSDate"), "dateWithTimeIntervalSince1970:", seconds => f64);
    let write = |f: &Obj| Some(objc::string_of(msg!(Id; f.id(), "stringFromDate:", when => Id))).filter(|s| !s.is_empty());
    KEPT.with(|(date, time)| Some(format!("{} {}", write(date)?, write(time)?)))
}
