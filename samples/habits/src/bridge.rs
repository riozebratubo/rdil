//! Between the store and the screens (DIL's src/bridge.h/.cpp). The store knows nothing of
//! the screens; this file is the one place that turns what it holds into what the screens
//! show -- the Tracker global's properties and the models the pages bind -- and it runs
//! again every time the store says something changed.

use super::days::{Day, best_streak, civil, iso_date, streak, today, weekday};
use super::habit_store::{Habit, Store, done_on};
use crate::globals::{DayCell, HabitInfo, Tracker};
use rdil_ui::Cx;
use rdil_ui::model::{AppModelSlot, AppRows, ModelId, app_model};
use std::cell::{Cell, RefCell};

thread_local! {
    static ROWS: AppModelSlot<HabitInfo> = const { Cell::new(None) };
    static DAYS: AppModelSlot<DayCell> = const { Cell::new(None) };
    static SELECTED: Cell<i64> = const { Cell::new(0) };
    static ENSURED: Cell<bool> = const { Cell::new(false) };
    /// the day the screens were last worked out for
    static TODAY: Cell<Day> = const { Cell::new(0) };
    /// The thread files are written on: one, so two exports never interleave. Started on
    /// the first post(), stopped (dropping what is queued) at exit.
    static IO: RefCell<rdil_core::worker::SerialWorker> = RefCell::new(rdil_core::worker::SerialWorker::new());
}

const WEEKS: i32 = 5;

fn row_of(h: &Habit, day: Day) -> HabitInfo {
    HabitInfo { id: h.id as i32, name: h.name.clone(), done_today: done_on(h, day), streak: streak(&h.done, day), best: best_streak(&h.done) }
}

/// Brings a model in step with `next` row by row, matched by a key, so a row that is still
/// there keeps its delegate -- a half-open swipe, a check box's animation -- and only what
/// changed is redrawn.
fn sync_rows<Row: Clone + PartialEq + 'static, K: PartialEq>(m: &mut AppRows<'_, Row>, next: &[Row], key: impl Fn(&Row) -> K) {
    for (i, n) in next.iter().enumerate() {
        let i32_ = i as i32;
        let cur = m.rows();
        if i < cur.len() && key(&cur[i]) == key(n) {
            if cur[i] != *n {
                m.set(i32_, n.clone());
            }
            continue;
        }
        let found = (i + 1..cur.len()).find(|&j| key(&cur[j]) == key(n));
        match found {
            Some(j) => {
                m.remove(i32_, (j - i) as i32);
                if m.row(i32_).is_some_and(|r| r != n) {
                    m.set(i32_, n.clone());
                }
            }
            None => m.insert(i32_, n.clone()),
        }
    }
    let count = m.count();
    if count as usize > next.len() {
        m.remove(next.len() as i32, count - next.len() as i32);
    }
}

fn day_of_month(day: Day) -> i32 {
    civil(day).d
}

fn refresh_selected(cx: &mut Cx, day: Day) {
    let Some(h) = Store::find(SELECTED.with(Cell::get)) else {
        Tracker::set_sel_id(cx, 0);
        app_model(cx, &DAYS).clear();
        return;
    };
    Tracker::set_sel_id(cx, h.id as i32);
    Tracker::set_sel_name(cx, h.name.clone());
    Tracker::set_sel_streak(cx, streak(&h.done, day));
    Tracker::set_sel_best(cx, best_streak(&h.done));
    Tracker::set_sel_total(cx, h.done.len() as i32);
    // Five whole weeks, the last one this week, starting on the day the language starts
    // its weeks on.
    let lead = (weekday(day) - rdil_text::date::first_day_of_week() + 7) % 7;
    let first = day - lead - 7 * (WEEKS - 1);
    let cells: Vec<DayCell> = (first..first + 7 * WEEKS)
        .map(|d| DayCell { day: d, label: day_of_month(d).to_string(), done: done_on(&h, d), is_today: d == day, future: d > day })
        .collect();
    sync_rows(&mut app_model(cx, &DAYS), &cells, |c| c.day);
}

fn refresh(cx: &mut Cx) {
    let day = today();
    TODAY.with(|t| t.set(day));
    let rows: Vec<HabitInfo> = Store::all().iter().map(|h| row_of(h, day)).collect();
    let done = rows.iter().filter(|r| r.done_today).count() as i32;
    sync_rows(&mut app_model(cx, &ROWS), &rows, |r| r.id);
    Tracker::set_total(cx, rows.len() as i32);
    Tracker::set_done_today(cx, done);
    refresh_selected(cx, day);
}

/// Something to look at on the very first run, when the database is new.
fn seed(cx: &mut Cx) {
    let d = today();
    let water = Store::add(cx, "Drink water");
    for i in 1..=4 {
        Store::set_done(cx, water, d - i, true);
    }
    Store::add(cx, "Read 20 pages");
    let walk = Store::add(cx, "Walk");
    for i in 0..12 {
        Store::set_done(cx, walk, d - i, true);
    }
}

/// Opens the store and fills the screen's state, once. main.rs calls it before the first
/// frame; the preview reaches it through rows().
pub fn ensure(cx: &mut Cx) {
    if ENSURED.with(|e| e.replace(true)) {
        return;
    }
    Store::on_changed(refresh);
    let path = format!("{}/habits.db", rdil_ui::screen::platform::files_dir(cx));
    let problem = Store::open(cx, &path);
    Tracker::set_problem(cx, problem.clone());
    if problem.is_empty() && Store::empty() {
        seed(cx);
    }
    refresh(cx);
    // "Done today" and the streaks are about today: when the date moves on under a
    // running app, work them out again. A minute is soon enough, and an idle app still
    // sleeps between the checks.
    rdil_core::timer::every(cx, 60.0 * 1000.0, activated);
}

/// The app came back to the front: a new day may have started meanwhile.
pub fn activated(cx: &mut Cx) {
    if ENSURED.with(Cell::get) && today() != TODAY.with(Cell::get) {
        refresh(cx);
    }
}

/// Writes every check-in to files_dir()/habits.csv on a worker thread; says
/// Tracker.exported(path) when it is done ("" when it failed).
pub fn export_csv(cx: &mut Cx) {
    // The worker gets a copy: it never touches the store, which belongs to the frame
    // thread.
    let snapshot = Store::all();
    let path = format!("{}/habits.csv", rdil_ui::screen::platform::files_dir(cx));
    Tracker::set_exporting(cx, true);
    let poster = rdil_core::PostHost::posted(cx).poster();
    IO.with_borrow_mut(|w| {
        w.post(move || {
            // On the worker's thread: nothing here may touch a screen or a global.
            let mut text = String::from("habit,day\n");
            for h in &snapshot {
                for &d in &h.done {
                    text += &format!("\"{}\",{}\n", h.name, iso_date(d));
                }
            }
            let ok = std::fs::write(&path, text).is_ok();
            // Back to the frame thread, at the top of the next frame.
            poster.post(move |cx: &mut Cx| {
                Tracker::set_exporting(cx, false);
                Tracker::exported(cx, if ok { path } else { String::new() });
            });
        })
    });
}

/// The system's share sheet with the current streaks as text.
pub fn share_progress(cx: &mut Cx) -> bool {
    let day = today();
    let mut text = String::new();
    for h in Store::all() {
        let n = streak(&h.done, day);
        if n > 0 {
            text += &format!("{}: {n}{}", h.name, if n == 1 { " day\n" } else { " days in a row\n" });
        }
    }
    if text.is_empty() {
        text = "Starting my habits today.\n".to_string();
    }
    rdil_ui::screen::platform::share_text(cx, &text, "My habits")
}

/// The list the home screen shows, a row per habit.
pub fn rows(cx: &mut Cx) -> Option<ModelId<HabitInfo>> {
    ensure(cx);
    app_model(cx, &ROWS).id()
}

/// The habit page's calendar: five weeks, ending with this one, of the habit select() chose.
pub fn days(cx: &mut Cx) -> Option<ModelId<DayCell>> {
    ensure(cx);
    app_model(cx, &DAYS).id()
}

pub fn select(cx: &mut Cx, id: i64) {
    SELECTED.with(|s| s.set(id));
    refresh_selected(cx, today());
}
