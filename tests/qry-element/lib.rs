//! DIL's tests/qry-core qry_element: the screen (qry_element.dil) and the queries it names
//! (qry_element.qry) compiled by rdilc, and the app types its rows go into (DIL's
//! qry_async_entities.h).

#![allow(warnings, clippy::all)]

include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));

pub mod app {
    use rdil_ui::merge::{MergeTarget, ReqModel};
    use std::sync::{Mutex, MutexGuard};

    rdil_sql::entity! {
        #[derive(Clone, Debug, Default, PartialEq)]
        pub struct Note {
            pub id: i64,
            pub title: String,
            pub stars: i64,
        }
    }

    /// A model counting what was done to it.
    pub struct CountingModel<Row> {
        pub rows: Vec<Row>,
        pub assigns: i32,
        pub sets: i32,
        pub inserts: i32,
        pub removes: i32,
        pub moves: i32,
    }

    impl<Row> CountingModel<Row> {
        pub const fn new() -> Self {
            CountingModel { rows: Vec::new(), assigns: 0, sets: 0, inserts: 0, removes: 0, moves: 0 }
        }
        pub fn reset(&mut self) {
            (self.assigns, self.sets, self.inserts, self.removes, self.moves) = (0, 0, 0, 0, 0);
        }
    }

    impl<Row> MergeTarget<Row> for CountingModel<Row> {
        fn count(&self) -> usize {
            self.rows.len()
        }
        fn row(&self, i: usize) -> &Row {
            &self.rows[i]
        }
        fn insert(&mut self, at: usize, row: Row) {
            self.rows.insert(at, row);
            self.inserts += 1;
        }
        fn move_row(&mut self, from: usize, to: usize) {
            let r = self.rows.remove(from);
            self.rows.insert(to, r);
            self.moves += 1;
        }
        fn set(&mut self, at: usize, row: Row) {
            self.rows[at] = row;
            self.sets += 1;
        }
        fn remove(&mut self, at: usize, n: usize) {
            self.rows.drain(at..at + n);
            self.removes += 1;
        }
    }

    impl<Row> ReqModel<Row> for CountingModel<Row> {
        fn assign(&mut self, rows: Vec<Row>) {
            self.rows = rows;
            self.assigns += 1;
        }
    }

    static NOTES: Mutex<CountingModel<Note>> = Mutex::new(CountingModel::new());

    /// `into model "app::notes()"` (the context is the frame's).
    pub fn notes(_cx: &mut rdil_ui::Cx) -> MutexGuard<'static, CountingModel<Note>> {
        notes_now()
    }

    pub fn notes_now() -> MutexGuard<'static, CountingModel<Note>> {
        NOTES.lock().unwrap_or_else(|p| p.into_inner())
    }
}
