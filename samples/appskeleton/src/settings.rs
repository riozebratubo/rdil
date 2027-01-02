//! The app's settings: a cache of defaults overlaid with what the `setting` table holds, every
//! value a string, "true" meaning true.
//!
//! [`revision`] moves on every save, which is what lets a .dil binding that reads a setting
//! through a native function say what it depends on.

use crate::database;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

const DEFAULTS: &[(&str, &str)] = &[
    ("app_font_size", "17"),
    ("theme_type", "dark"),
    ("theme_preset", "1"),
    // Immersive fullscreen. Off by default: a general-purpose app keeps the system bars unless
    // it has a reason not to.
    ("android_immersive", "false"),
];

thread_local! {
    static CACHE: RefCell<BTreeMap<String, String>> = const { RefCell::new(BTreeMap::new()) };
    static REVISION: Cell<i32> = const { Cell::new(0) };
}

/// Reads the table over the defaults. Once, when the database is open.
pub fn load() {
    CACHE.with_borrow_mut(|c| {
        c.extend(DEFAULTS.iter().map(|(k, v)| (k.to_string(), v.to_string())));
        c.extend(database::all_settings());
    });
}

pub fn value(name: &str) -> String {
    // (not a known setting: what the table has)
    CACHE.with_borrow(|c| c.get(name).cloned()).or_else(|| database::setting(name)).unwrap_or_default()
}

pub fn is_true(name: &str) -> bool {
    value(name) == "true"
}

pub fn int_value(name: &str, fallback: i32) -> i32 {
    value(name).parse().unwrap_or(fallback)
}

/// Saved to the database and the cache. False when the database refused it; the cache keeps the
/// old value then.
pub fn save(name: &str, value: &str) -> bool {
    if !database::save_setting(name, value) {
        return false;
    }
    CACHE.with_borrow_mut(|c| c.insert(name.to_string(), value.to_string()));
    REVISION.set(REVISION.get() + 1);
    true
}

pub fn revision() -> i32 {
    REVISION.get()
}
