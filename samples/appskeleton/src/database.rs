//! The app's SQLite file: appskeleton.db in the app's data directory, with a `setting` table
//! (name, value, timestamp) and a schema_version table. Every statement lives in skeleton.qry,
//! checked against its migration when rdilc builds; this opens the database and reports what
//! failed.
//!
//! One connection, opened on the frame thread, which is the only thread that reads or writes it.

use crate::qry;
use rdil_sql::{Database, Options};
use std::cell::RefCell;
use std::collections::BTreeMap;

thread_local! {
    static DB: RefCell<Database> = RefCell::new(Database::default());
}

/// Opens the file and creates what is missing. When it cannot be opened every call below fails
/// quietly, and the settings run on their defaults.
pub fn open(path: &str) {
    DB.with_borrow_mut(|db| {
        if !db.open(path, Options::default()) {
            eprintln!("db: cannot open {path}: {}", db.error());
            return;
        }
        let made = qry::skeleton::migrate(db);
        if !made.success {
            eprintln!("db: could not create the tables: {}", made.summary());
        }
    });
}

pub fn save_setting(name: &str, value: &str) -> bool {
    DB.with_borrow_mut(|db| {
        let r = qry::Settings::SaveSetting::new().set_name(name).set_value(value).run(db);
        if !r.success {
            eprintln!("db: save setting {name} = '{value}': {}", r.summary());
        }
        r.success
    })
}

pub fn setting(name: &str) -> Option<String> {
    DB.with_borrow_mut(|db| qry::Settings::GetSetting::new().set_name(name).run(db).row.take().map(|r| r.value))
}

pub fn all_settings() -> BTreeMap<String, String> {
    DB.with_borrow_mut(|db| std::mem::take(&mut qry::Settings::AllSettings::new().run(db).values))
}
