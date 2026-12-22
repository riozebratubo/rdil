//! The habits themselves: what the app knows, and the only code that changes it (DIL's
//! src/habit_store.h/.cpp). No UI type, so a test can drive it without a screen, and the
//! screens can change without touching it.
//!
//! The habits are kept in SQLite (src/habits.qry). The store reads them all once, when it
//! is opened, and after that writes each change to the database and to its own copy, so
//! reading never touches the disk.
//!
//! DIL's `Store::get()` is one store per program; here it is the frame thread's, and each
//! method borrows it only while it changes it: on_changed's function runs after, free to
//! read the store again.

use super::days::{Day, today};
use crate::qry;
use rdil_sql::qry::Outcome;
use rdil_ui::Cx;
use std::cell::RefCell;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Habit {
    pub id: i64,
    pub name: String,
    /// the days it was done, ascending, no repeats
    pub done: Vec<Day>,
}

pub fn done_on(h: &Habit, day: Day) -> bool {
    h.done.binary_search(&day).is_ok()
}

fn trimmed(s: &str) -> String {
    s.trim_matches([' ', '\t', '\n']).to_string()
}

/// A write that failed is logged and otherwise ignored: the copy in memory is only changed
/// after the database took the change, so the two never disagree.
fn ok(o: &Outcome, what: &str) -> bool {
    if !o.success {
        rdil_core::log::warning("habits", &format!("{what} failed: {}", o.summary()));
    }
    o.success
}

/// This thread's connection (DIL's `qry::habitsdb::connection()`); a store that is not open
/// runs nothing.
fn with_db<R: Default>(f: impl FnOnce(&mut rdil_sql::Database) -> R) -> R {
    qry::habitsdb::home().with_connection(f).unwrap_or_default()
}

#[derive(Default)]
struct State {
    habits: Vec<Habit>,
    changed: Option<fn(&mut Cx)>,
}

thread_local! {
    static STORE: RefCell<State> = RefCell::new(State::default());
}

/// The store (DIL's `Store::get()`): its functions are its methods.
pub struct Store;

impl Store {
    /// Opens (or creates) the database file and reads it. "" when it went well, else what
    /// went wrong, for the screen to say.
    pub fn open(cx: &mut Cx, path: &str) -> String {
        let opened = qry::habitsdb::open(path, rdil_sql::Options::default());
        if !opened.success {
            return opened.summary();
        }
        // (DIL's migrate() on the layer's own connection: rdil's migrate_here)
        let migrated = qry::habitsdb::migrate_here();
        if !migrated.success {
            return migrated.summary();
        }
        STORE.with_borrow_mut(|s| s.habits.clear());
        let all = with_db(|db| qry::Habits::AllHabits::new().run(db));
        if !all.success {
            return all.summary();
        }
        let mut habits: Vec<Habit> = all.rows.iter().map(|r| Habit { id: r.id, name: r.name.clone(), done: Vec::new() }).collect();
        let days = with_db(|db| qry::Checkins::AllCheckins::new().run(db));
        if !days.success {
            return days.summary();
        }
        for r in &days.rows {
            for h in habits.iter_mut().filter(|h| h.id == r.habit_id) {
                h.done.push(r.day as Day); // ordered by day already
            }
        }
        STORE.with_borrow_mut(|s| s.habits = habits);
        Self::notify(cx);
        String::new()
    }

    pub fn empty() -> bool {
        STORE.with_borrow(|s| s.habits.is_empty())
    }

    /// A copy of every habit (DIL hands out a reference to its own).
    pub fn all() -> Vec<Habit> {
        STORE.with_borrow(|s| s.habits.clone())
    }

    pub fn find(id: i64) -> Option<Habit> {
        STORE.with_borrow(|s| s.habits.iter().find(|h| h.id == id).cloned())
    }

    /// 0 for an empty name.
    pub fn add(cx: &mut Cx, name: &str) -> i64 {
        let n = trimmed(name);
        if n.is_empty() {
            return 0;
        }
        let r = with_db(|db| qry::Habits::AddHabit::new().set_name(&n).run(db));
        if !ok(&r, "add") {
            return 0;
        }
        let id = r.last_rowid;
        STORE.with_borrow_mut(|s| s.habits.push(Habit { id, name: n, done: Vec::new() }));
        Self::notify(cx);
        id
    }

    pub fn rename(cx: &mut Cx, id: i64, name: &str) {
        let n = trimmed(name);
        let wants = STORE.with_borrow(|s| s.habits.iter().any(|h| h.id == id && !n.is_empty() && h.name != n));
        if !wants {
            return;
        }
        if !ok(&with_db(|db| qry::Habits::RenameHabit::new().set_id(id).set_name(&n).run(db)), "rename") {
            return;
        }
        STORE.with_borrow_mut(|s| {
            for h in s.habits.iter_mut().filter(|h| h.id == id) {
                h.name = n.clone();
            }
        });
        Self::notify(cx);
    }

    pub fn remove(cx: &mut Cx, id: i64) {
        let Some(at) = STORE.with_borrow(|s| s.habits.iter().position(|h| h.id == id)) else { return };
        // Both, or neither: a habit gone with its check-ins left behind would be rows
        // nothing reads.
        let done = with_db(|db| {
            let mut tx = rdil_sql::Transaction::new(db);
            if !tx.ok() || !ok(&qry::Checkins::ForgetHabit::new().set_habitId(id).run(tx.db()), "forget") || !ok(&qry::Habits::DeleteHabit::new().set_id(id).run(tx.db()), "delete") {
                return false;
            }
            tx.commit()
        });
        if !done {
            return;
        }
        STORE.with_borrow_mut(|s| {
            s.habits.remove(at);
        });
        Self::notify(cx);
    }

    pub fn set_done(cx: &mut Cx, id: i64, day: Day, done: bool) {
        let Some(found) = STORE.with_borrow(|s| s.habits.iter().position(|h| h.id == id)) else { return };
        let (at, is) = STORE.with_borrow(|s| match s.habits[found].done.binary_search(&day) {
            Ok(i) => (i, true),
            Err(i) => (i, false),
        });
        if done == is {
            return;
        }
        let took = with_db(|db| {
            if done {
                ok(&qry::Checkins::MarkDone::new().set_habitId(id).set_day(day as i64).run(db), "check-in")
            } else {
                ok(&qry::Checkins::Unmark::new().set_habitId(id).set_day(day as i64).run(db), "check-in")
            }
        });
        if !took {
            return;
        }
        STORE.with_borrow_mut(|s| {
            let h = &mut s.habits[found];
            if done {
                h.done.insert(at, day);
            } else {
                h.done.remove(at);
            }
        });
        Self::notify(cx);
    }

    pub fn toggle_today(cx: &mut Cx, id: i64) {
        if let Some(h) = Self::find(id) {
            Self::set_done(cx, id, today(), !done_on(&h, today()));
        }
    }

    /// Called after every change, on the thread that made it.
    pub fn on_changed(f: fn(&mut Cx)) {
        STORE.with_borrow_mut(|s| s.changed = Some(f));
    }

    fn notify(cx: &mut Cx) {
        if let Some(f) = STORE.with_borrow(|s| s.changed) {
            f(cx);
        }
    }
}
