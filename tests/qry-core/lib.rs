//! DIL's tests/qry-core: each suite's .qry files compiled by rdilc (build.rs), in a module
//! of the suite's name, beside the app types the suite's entities header declared.

#![allow(warnings, clippy::all)]

/// qry_unit: qry_test.qry and qry_fk.qry.
pub mod unit {
    include!(concat!(env!("OUT_DIR"), "/unit/dil_qry.rs"));
}

/// qry_map: qry_map.qry, and the app's types it maps rows into (DIL's qry_entities.h).
pub mod map {
    include!(concat!(env!("OUT_DIR"), "/map/dil_qry.rs"));

    /// The app's own types, as Rust writes them: plain structs with public fields (DIL's
    /// class with setters is fields too, D74), an Option for a column that may be NULL,
    /// an enum stored as an integer and one stored by name, codecs for `via`.
    pub mod app {
        rdil_sql::sql_enum! { pub enum Rank { Low = 0, Mid = 5, High = 9 } }
        rdil_sql::sql_enum! { pub enum Kind { Book = 0, Film = 1 } }

        rdil_sql::entity! {
            /// Public fields; `map natural` takes the columns of the same name.
            #[derive(Clone, Debug, Default, PartialEq)]
            pub struct Item {
                pub id: i64,
                pub title: String,
                pub user_id: Option<i64>,
                pub level: Rank,
                pub kind: Kind,
                pub price: Option<f64>,
                pub done: bool,
                pub note: String,
            }
        }

        rdil_sql::entity! {
            /// The same row with camelCase members, for `map natural camel`.
            #[derive(Clone, Debug, Default, PartialEq)]
            pub struct ItemCamel {
                pub id: i64,
                pub title: String,
                pub userId: Option<i64>,
                pub done: bool,
            }
        }

        rdil_sql::entity! {
            /// Members named unlike the columns, for explicit `map` lines.
            #[derive(Clone, Debug, Default, PartialEq)]
            pub struct ItemMapped {
                pub id: i64,
                pub heading: String,
                pub owner: i64,
                pub note: String,
                pub tags: Vec<String>,
            }
        }

        /// `via "app::TagsCodec"`: a comma-separated TEXT column into a list.
        pub struct TagsCodec;
        impl TagsCodec {
            pub fn from_db(s: String) -> Vec<String> {
                if s.is_empty() { Vec::new() } else { s.split(',').map(str::to_string).collect() }
            }
        }

        rdil_sql::entity! {
            /// DIL's class with setters and private state: fields here.
            #[derive(Clone, Debug, Default, PartialEq)]
            pub struct Owner {
                pub id: i64,
                pub name: String,
            }
        }

        rdil_sql::entity! {
            /// What the described `legacy_log` table has, and no more.
            #[derive(Clone, Debug, Default, PartialEq)]
            pub struct LogRow {
                pub id: i64,
                pub line: String,
            }
        }

        rdil_sql::entity! {
            #[derive(Clone, Debug, Default, PartialEq)]
            pub struct Blob {
                pub id: i64,
                pub data: Vec<u8>,
            }
        }

        #[derive(Clone, Debug, Default, PartialEq)]
        pub struct Nested {
            pub title: String,
        }

        /// A codec that marks what it read (DIL's also ran a nested query from here: see
        /// qry_map.rs).
        pub struct NestedCodec;
        impl NestedCodec {
            pub fn from_db(s: String) -> String {
                s + "!"
            }
        }
    }
}

/// qry_gen: qry_gen.qry, and the app's types its statements read and write (DIL's
/// qry_gen_entities.h).
pub mod generate {
    include!(concat!(env!("OUT_DIR"), "/generate/dil_qry.rs"));

    pub mod app {
        rdil_sql::sql_enum! { pub enum Rank { Low = 0, Mid = 5, High = 9 } }

        rdil_sql::entity! {
            /// Public fields named as the columns. `created` and `tags` are columns it has
            /// no member for.
            #[derive(Clone, Debug, Default, PartialEq)]
            pub struct Post {
                pub id: i64,
                pub text: String,
                pub user_id: Option<i64>,
                pub kind: String,
                pub score: Option<f64>,
                pub data: Vec<u8>,
                pub level: Rank,
            }
        }

        rdil_sql::entity! {
            /// One member: an insert writes `text`, and the database fills the rest.
            #[derive(Clone, Debug, Default, PartialEq)]
            pub struct TextOnly {
                pub text: String,
            }
        }

        rdil_sql::entity! {
            /// DIL's class with getters and setters, camelCase members (`map natural
            /// camel`): fields here (D74).
            #[derive(Clone, Debug, Default, PartialEq)]
            pub struct PostCls {
                pub id: i64,
                pub text: String,
                pub userId: Option<i64>,
            }
        }

        /// Members named unlike the columns, for explicit `map` lines.
        #[derive(Clone, Debug, Default, PartialEq)]
        pub struct PostMapped {
            pub key: i64,
            pub body: String,
            /// 0 is NULL in the column
            pub owner: i64,
            pub tags: Vec<String>,
        }

        /// `via "app::TagsCodec"`: a comma-separated TEXT column and a list.
        pub struct TagsCodec;
        impl TagsCodec {
            pub fn to_db(tags: &[String]) -> String {
                tags.join(",")
            }
            pub fn from_db(s: String) -> Vec<String> {
                if s.is_empty() { Vec::new() } else { s.split(',').map(str::to_string).collect() }
            }
        }
    }
}

/// qry_g2: qry_g2.qry, and its row and model (DIL's qry_g2_entities.h).
pub mod g2 {
    include!(concat!(env!("OUT_DIR"), "/g2/dil_qry.rs"));

    pub mod app {
        use rdil_ui::merge::{MergeTarget, ReqModel};
        use std::sync::{Mutex, MutexGuard};

        rdil_sql::entity! {
            #[derive(Clone, Debug, Default, PartialEq)]
            pub struct Note {
                pub id: i64,
                pub owner: i64,
                pub title: String,
                pub stars: i64,
                pub pinned: bool,
                pub created: String,
            }
        }

        /// The calls `into model` makes, as DIL's NoteModel has them.
        #[derive(Default)]
        pub struct NoteModel {
            pub rows: Vec<Note>,
            pub resets: i32,
        }

        impl MergeTarget<Note> for NoteModel {
            fn count(&self) -> usize {
                self.rows.len()
            }
            fn row(&self, i: usize) -> &Note {
                &self.rows[i]
            }
            fn insert(&mut self, at: usize, row: Note) {
                self.rows.insert(at, row);
            }
            fn move_row(&mut self, from: usize, to: usize) {
                let r = self.rows.remove(from);
                self.rows.insert(to, r);
            }
            fn set(&mut self, at: usize, row: Note) {
                self.rows[at] = row;
            }
            fn remove(&mut self, at: usize, n: usize) {
                self.rows.drain(at..at + n);
            }
        }

        impl ReqModel<Note> for NoteModel {
            fn assign(&mut self, rows: Vec<Note>) {
                self.rows = rows;
                self.resets += 1;
            }
        }

        static SAME_OWNER: Mutex<NoteModel> = Mutex::new(NoteModel { rows: Vec::new(), resets: 0 });

        /// `into model "app::same_owner()"` (the context is the frame's).
        pub fn same_owner(_cx: &mut rdil_ui::Cx) -> MutexGuard<'static, NoteModel> {
            same_owner_now()
        }

        /// The same, for a test with no context at hand.
        pub fn same_owner_now() -> MutexGuard<'static, NoteModel> {
            SAME_OWNER.lock().unwrap_or_else(|p| p.into_inner())
        }
    }
}

/// qry_async: qry_async.qry, and its rows and counting models (DIL's
/// qry_async_entities.h).
pub mod asynch {
    include!(concat!(env!("OUT_DIR"), "/asynch/dil_qry.rs"));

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

        rdil_sql::entity! {
            /// DIL's row with a getter and a setter, for `key` read through a getter: a
            /// field here (D74).
            #[derive(Clone, Debug, Default, PartialEq)]
            pub struct NoteCls {
                pub id: i64,
                pub title: String,
            }
        }

        /// A model counting what was done to it, so a test can tell a merge from a
        /// wholesale replace.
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
        static NOTES_CLS: Mutex<CountingModel<NoteCls>> = Mutex::new(CountingModel::new());

        pub fn notes(_cx: &mut rdil_ui::Cx) -> MutexGuard<'static, CountingModel<Note>> {
            notes_now()
        }
        pub fn notes_cls(_cx: &mut rdil_ui::Cx) -> MutexGuard<'static, CountingModel<NoteCls>> {
            notes_cls_now()
        }
        pub fn notes_now() -> MutexGuard<'static, CountingModel<Note>> {
            NOTES.lock().unwrap_or_else(|p| p.into_inner())
        }
        pub fn notes_cls_now() -> MutexGuard<'static, CountingModel<NoteCls>> {
            NOTES_CLS.lock().unwrap_or_else(|p| p.into_inner())
        }
    }
}
