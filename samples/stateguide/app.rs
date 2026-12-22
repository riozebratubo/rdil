//! The app's back end (DIL's src/pantry.h, pantry.cpp and todo_types.h): the pantry, which
//! the screens see through the `Pantry` global (ui/globals.dil), and the todos the `.req`
//! fills. Everything here runs on the frame thread; import_slowly's worker posts its result.

use crate::globals::{Grocery, Pantry};
use rdil_ui::Cx;
use rdil_ui::model::{AppModelSlot, AppRows, ModelId, app_model};

/// A todo, as stateguide.req maps it (`type native "crate::app::Todo"`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Todo {
    pub id: i32,
    pub title: String,
    pub completed: bool,
}

thread_local! {
    static TODOS: AppModelSlot<Todo> = const { std::cell::Cell::new(None) };
}

/// The model the .req's `into model "crate::app::todos(cx)"` fills.
pub fn todos(cx: &mut Cx) -> AppRows<'_, Todo> {
    app_model(cx, &TODOS)
}

/// What the screen binds: `property model<Todo> todos bind "(crate::app::todo_rows(cx))"`.
pub fn todo_rows(cx: &mut Cx) -> Option<ModelId<Todo>> {
    todos(cx).id()
}

pub mod pantry {
    use super::*;

    /// The pantry's own state besides its rows.
    struct State {
        next_id: i32,
        started: bool,
        // the last row removed and where it was, for restore_last_removed (-1: none)
        removed: Grocery,
        removed_at: i32,
    }

    thread_local! {
        static ROWS: AppModelSlot<Grocery> = const { std::cell::Cell::new(None) };
        static STATE: std::cell::RefCell<State> = std::cell::RefCell::new(State { next_id: 1, started: false, removed: Grocery::default(), removed_at: -1 });
    }

    fn rows_of(cx: &mut Cx) -> AppRows<'_, Grocery> {
        app_model(cx, &ROWS)
    }

    pub fn index_of(cx: &mut Cx, id: i32) -> i32 {
        rows_of(cx).rows().iter().position(|g| g.id == id).map_or(-1, |i| i as i32)
    }

    // Everything the screens read besides the rows, in one place: called after every
    // change, so no function can forget a count.
    pub fn publish(cx: &mut Cx) {
        let (count, left) = {
            let rows = rows_of(cx);
            (rows.count(), rows.rows().iter().filter(|g| !g.done).count() as i32)
        };
        Pantry::set_count(cx, count);
        Pantry::set_left(cx, left);
    }

    pub fn changed(cx: &mut Cx, id: i32) {
        publish(cx);
        Pantry::item_changed(cx, id); // a global signal, raised from Rust
    }

    pub fn start(cx: &mut Cx) {
        if STATE.with_borrow_mut(|s| std::mem::replace(&mut s.started, true)) {
            return;
        }
        add(cx, "Coffee beans", 2);
        add(cx, "Oat milk", 1);
        add(cx, "Rice", 3);
    }

    /// What the lists page binds: `bind "(crate::app::pantry::rows(cx))"`.
    pub fn rows(cx: &mut Cx) -> Option<ModelId<Grocery>> {
        start(cx);
        rows_of(cx).id()
    }

    pub fn add(cx: &mut Cx, name: &str, qty: i32) -> i32 {
        let id = STATE.with_borrow_mut(|s| {
            s.next_id += 1;
            s.next_id - 1
        });
        let g = Grocery { id, name: name.to_string(), qty, done: false, pending: false };
        rows_of(cx).append(g); // the model announces the insert itself
        changed(cx, id);
        id
    }

    pub fn save(cx: &mut Cx, id: i32, name: &str, qty: i32) {
        let i = index_of(cx, id);
        if i < 0 {
            return;
        }
        // Only what reads `name` or `qty` in that row's delegate is recomputed.
        rows_of(cx).edit_row(i, Grocery::F_name | Grocery::F_qty, |g| {
            g.name = name.to_string();
            g.qty = qty;
        });
        changed(cx, id);
    }

    // The optimistic update: the row flips now and says it is pending; a fake server
    // answers 600 ms later. A failure (Pantry.failSync, a switch on the lists page) puts
    // the old value back and says so.
    pub fn toggle(cx: &mut Cx, id: i32) {
        let i = index_of(cx, id);
        if i < 0 {
            return;
        }
        let was = rows_of(cx)
            .edit_row(i, Grocery::F_done | Grocery::F_pending, |g| {
                let was = g.done;
                g.done = !was;
                g.pending = true;
                was
            })
            .unwrap_or(false);
        changed(cx, id);

        let fail = Pantry::fail_sync(cx);
        rdil_core::timer::after(cx, 600.0, move |cx: &mut Cx| {
            let j = index_of(cx, id); // the row may have moved, or gone
            if j < 0 {
                return;
            }
            let name = rows_of(cx).edit_row(j, Grocery::F_done | Grocery::F_pending, |h| {
                if fail {
                    h.done = was; // roll back
                }
                h.pending = false;
                h.name.clone()
            });
            changed(cx, id);
            if fail {
                Pantry::toast(cx, format!("Could not save \"{}\": put back", name.unwrap_or_default()));
            }
        });
    }

    pub fn remove(cx: &mut Cx, id: i32) {
        let i = index_of(cx, id);
        if i < 0 {
            return;
        }
        let row = rows_of(cx).rows()[i as usize].clone();
        STATE.with_borrow_mut(|s| {
            s.removed = row;
            s.removed_at = i;
        });
        rows_of(cx).remove(i, 1);
        changed(cx, id);
        Pantry::set_can_restore(cx, true);
    }

    pub fn restore_last_removed(cx: &mut Cx) {
        let Some((at, row)) = STATE.with_borrow_mut(|s| (s.removed_at >= 0).then(|| (std::mem::replace(&mut s.removed_at, -1), s.removed.clone()))) else {
            return;
        };
        let id = row.id;
        rows_of(cx).insert(at, row);
        Pantry::set_can_restore(cx, false);
        changed(cx, id);
    }

    // For the Pantry global's functions: what an item is right now.
    fn row(cx: &mut Cx, id: i32) -> Option<Grocery> {
        let i = index_of(cx, id);
        (i >= 0).then(|| rows_of(cx).rows()[i as usize].clone())
    }

    pub fn name_of(cx: &mut Cx, id: i32) -> String {
        row(cx, id).map(|g| g.name).unwrap_or_default()
    }

    pub fn qty_of(cx: &mut Cx, id: i32) -> i32 {
        row(cx, id).map_or(0, |g| g.qty)
    }

    pub fn done_of(cx: &mut Cx, id: i32) -> bool {
        row(cx, id).is_some_and(|g| g.done)
    }

    pub fn exists(cx: &mut Cx, id: i32) -> bool {
        index_of(cx, id) >= 0
    }

    // A thread of the app's own. It builds plain values and touches nothing shared; the
    // poster carries them to the frame thread, where the model and the global may be
    // written.
    pub fn import_slowly(cx: &mut Cx, n: i32) {
        if Pantry::importing(cx) {
            return;
        }
        Pantry::set_importing(cx, true);
        let poster = rdil_core::PostHost::posted(cx).poster();
        std::thread::spawn(move || {
            let mut names: Vec<String> = Vec::new();
            for k in 0..n {
                std::thread::sleep(std::time::Duration::from_millis(150)); // "slow work"
                names.push(format!("Imported {}", k + 1));
            }
            poster.post(move |cx: &mut Cx| {
                for s in &names {
                    add(cx, s, 1);
                }
                Pantry::set_importing(cx, false);
                Pantry::toast(cx, format!("{} items imported", names.len()));
            });
        });
    }
}
