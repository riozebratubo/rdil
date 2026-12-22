//! DIL's tests/net-req: req_test.req compiled by rdilc (dil_app.rs's `req` module), and
//! the app types its results map into (DIL's req_test_types.h), as Rust.
//!
//! One difference from DIL's types, from the language: a generated mapping sets a member as
//! a field (DIL's DIL_REQ_SET picks a setter when the class has one, by SFINAE), so
//! Address's and Person's members are plain public fields here.

#![allow(warnings, clippy::all)]

include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));

pub mod app {
    use rdil_net::req::{MergeTarget, ReqModel};
    use std::sync::{Mutex, MutexGuard};

    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Tag {
        pub name: String,
        pub weight: i64,
    }

    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Address {
        pub city: String,
        pub zip: String,
    }

    #[derive(Clone, Debug, PartialEq)]
    pub struct Person {
        pub age: i64,
        pub name: String,
        pub score: f64,
        pub active: bool,
        pub nickname: String,
        pub rank: i64,
        pub home: Address,
        pub tags: Vec<Tag>,
        pub words: Vec<String>,
    }

    impl Default for Person {
        fn default() -> Self {
            Person { age: 0, name: String::new(), score: 0.0, active: false, nickname: "unset".to_string(), rank: 0, home: Address::default(), tags: Vec::new(), words: Vec::new() }
        }
    }

    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Contact {
        pub id: String,
        pub name: String,
        pub age: i64,
    }

    #[derive(Debug, Default)]
    pub struct Contacts {
        pub rows: Vec<Contact>,
        pub log: String,
    }

    impl MergeTarget<Contact> for Contacts {
        fn count(&self) -> usize {
            self.rows.len()
        }
        fn row(&self, i: usize) -> &Contact {
            &self.rows[i]
        }
        fn insert(&mut self, at: usize, r: Contact) {
            self.rows.insert(at, r);
            self.log.push_str(&format!("insert {at};"));
        }
        fn move_row(&mut self, from: usize, to: usize) {
            let one = self.rows.remove(from);
            self.rows.insert(to, one);
            self.log.push_str(&format!("move {from}->{to};"));
        }
        fn set(&mut self, i: usize, r: Contact) {
            self.rows[i] = r;
            self.log.push_str(&format!("set {i};"));
        }
        fn remove(&mut self, at: usize, n: usize) {
            self.rows.drain(at..at + n);
            self.log.push_str(&format!("remove {at},{n};"));
        }
    }

    impl ReqModel<Contact> for Contacts {
        fn assign(&mut self, v: Vec<Contact>) {
            self.rows = v;
            self.log.push_str("assign;");
        }
    }

    static CONTACTS: Mutex<Contacts> = Mutex::new(Contacts { rows: Vec::new(), log: String::new() });

    /// The model a `into model "app::contacts()"` fills (the context is the frame's).
    pub fn contacts(_cx: &mut rdil_ui::Cx) -> MutexGuard<'static, Contacts> {
        CONTACTS.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// The same, for a test that has no context at hand.
    pub fn contacts_now() -> MutexGuard<'static, Contacts> {
        CONTACTS.lock().unwrap_or_else(|p| p.into_inner())
    }
}
