//! DIL's tests/qry-entities: qry_entities.qry compiled by rdilc, and the app's types its rows
//! go into (DIL's qry_entities_types.h).
//!
//! DIL's types are C++ classes whose accessors `map natural` finds (setUserId() from
//! user_id, getTitle(), lowerCamel getters). A Rust row is read and written by field
//! (D74), so most of those become plain structs with fields named as the columns. What
//! the C++ setters *did* is kept where a test depends on it: a setter beside its field
//! (SetterAndField), setters that record their order (Recorder), and one that resets
//! others (ProfileLike) -- each an `Entity` written by hand.

#![allow(warnings, clippy::all)]

include!(concat!(env!("OUT_DIR"), "/dil_qry.rs"));

pub mod ents {
    use rdil_sql::qry::map::{Cell, Entity, FromCell};
    use rdil_sql::qry::Bind;
    use std::cell::RefCell;

    rdil_sql::entity! {
        /// DIL's SetterOnly (setters only, private fields): fields here.
        #[derive(Clone, Debug, Default, PartialEq)]
        pub struct SetterOnly {
            pub id: i64,
            pub title: String,
            pub user_id: i32,
            pub is_done: bool,
        }
    }

    rdil_sql::entity! {
        /// DIL's GetterOnly (getTitle(), userId(), isDone(), the field `id`): fields here.
        #[derive(Clone, Debug, Default, PartialEq)]
        pub struct GetterOnly {
            pub id: i64,
            pub title: String,
            pub user_id: i32,
            pub is_done: bool,
        }
    }

    rdil_sql::entity! {
        /// DIL's camelCase class (title()/setTitle(), ...): fields here.
        #[derive(Clone, Debug, Default, PartialEq)]
        pub struct CamelStyle {
            pub id: i64,
            pub title: String,
            pub user_id: Option<i64>,
            pub is_done: bool,
            pub note: String,
        }
    }

    /// A setter beside its own field: the setter wins (and says so). In Rust the "setter"
    /// is the type's own Entity::put.
    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct SetterAndField {
        pub id: i64,
        pub title: String,
        pub title_calls: i32,
    }

    impl Entity for SetterAndField {
        fn put(&mut self, name: &str, c: &Cell) -> bool {
            match name {
                "id" => self.id = i64::read(c),
                "title" => {
                    self.title = format!("[{}]", String::read(c));
                    self.title_calls += 1;
                }
                _ => return false,
            }
            true
        }
        fn get(&self, _: &str, _: bool) -> Option<Bind> {
            None
        }
    }

    thread_local! {
        /// What Recorder's members were set in, in order (row after row).
        pub static CALLS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    pub fn note_call(what: &str) {
        CALLS.with(|c| c.borrow_mut().push(what.to_string()));
    }

    /// A member that notes when it is read into: what an explicit `map` line writes (a
    /// field, D74), seen in order with the natural ones.
    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Logged<const N: u8>;

    impl<const N: u8> FromCell for Logged<N> {
        fn from_cell(_: &Cell) -> Self {
            note_call(["is_done", "title"][N as usize]);
            Logged
        }
        fn from_null() -> Self {
            note_call(["is_done", "title"][N as usize]);
            Logged
        }
    }

    /// E2: setters that write down the order they are called in. The natural pairs come
    /// through put(); the explicit lines write `is_done` and `title`.
    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Recorder {
        pub is_done: Logged<0>,
        pub title: Logged<1>,
    }

    impl Entity for Recorder {
        fn put(&mut self, name: &str, _: &Cell) -> bool {
            if matches!(name, "id" | "title" | "user_id" | "is_done" | "note") {
                note_call(name);
                return true;
            }
            false
        }
        fn get(&self, _: &str, _: bool) -> Option<Bind> {
            None
        }
    }

    /// E2: an app's Profile in small -- a new profile resets the time and the energy,
    /// so they have to be set after it.
    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct ProfileLike {
        pub id: i64,
        pub profile: String,
        pub time_stop: u64,
        pub energy: f64,
    }

    impl ProfileLike {
        pub fn set_profile(&mut self, v: String) {
            if v == self.profile {
                return;
            }
            self.profile = v;
            self.time_stop = 0;
            self.energy = 0.0;
        }
    }

    impl Entity for ProfileLike {
        fn put(&mut self, name: &str, c: &Cell) -> bool {
            match name {
                "id" => self.id = i64::read(c),
                "profile" => self.set_profile(String::read(c)),
                "time_stop" | "timeStop" => self.time_stop = u64::read(c),
                "energy" => self.energy = f64::read(c),
                _ => return false,
            }
            true
        }
        fn get(&self, _: &str, _: bool) -> Option<Bind> {
            None
        }
    }
}
