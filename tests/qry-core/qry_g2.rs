//! DIL's tests/qry-core/qry_g2_dtest.cpp: an instance beside where/set/
//! limit, an instance on a select (into a model), `as`, `returning`, the registry's
//! run_async, and the connection the app hands over -- against qry_g2.qry and lib.rs's
//! `g2::app`. (DIL's `use(db)` is `use_db(db)`: `use` is Rust's.)
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-qry-core/qry_g2

use rdil_sql::qry::{self as q, Failure};
use rdil_sql::{Database, Options};
use rdil_test::*;
use rdil_test_qry_core::g2::app;
use rdil_test_qry_core::g2::qry;
use rdil_core::PostHost;
use rdil_ui::Cx;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

fn registered() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(rdil_test_qry_core::g2::dil_register_queries);
}

/// A database in a file of its own (a worker opens its own connection to it).
struct Db {
    path: String,
    db: Database,
}

impl Db {
    fn new(tag: &str) -> Db {
        registered();
        let dir = std::env::temp_dir().join("rdil-qry-g2-test");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(format!("{tag}.db")).to_string_lossy().replace('\\', "/");
        q::release_connections(Some(&path));
        let _ = std::fs::remove_file(&path);
        let mut db = Database::new();
        db.open(&path, Options::default());
        qry::g2::migrate(&mut db);
        Db { path, db }
    }

    fn add(&mut self, owner: i64, title: &str) -> app::Note {
        let mut n = app::Note { owner, title: title.into(), ..Default::default() };
        qry::Notes::AddNote::new().run(&mut self.db, &mut n);
        n
    }
}

impl Drop for Db {
    fn drop(&mut self) {
        self.db.close();
        q::release_connections(Some(&self.path));
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ext}", self.path));
        }
    }
}

fn cx() -> Cx {
    let mut cx = Cx::new();
    cx.posted().set_wake(|| {});
    cx
}

fn wait_until(cx: &mut Cx, done: &Rc<RefCell<bool>>, ms: u64) -> bool {
    let t0 = Instant::now();
    while !*done.borrow() && t0.elapsed() < Duration::from_millis(ms) {
        q::pump(cx);
        std::thread::sleep(Duration::from_millis(2));
    }
    *done.borrow()
}

fn stars_of(db: &mut Database, id: i64) -> i64 {
    for owner in 0..10 {
        let probe = app::Note { owner, ..Default::default() };
        if let Some(n) = qry::Notes::SameOwnerList::new().run(db, &probe).rows.iter().find(|n| n.id == id) {
            return n.stars;
        }
    }
    -1
}

rdil_test!(QryG2, update_with_set_and_where_reads_the_instance, {
    let mut t = Db::new("set-where");
    let (a, b, c) = (t.add(1, "a"), t.add(1, "b"), t.add(2, "c"));
    let who = app::Note { owner: 1, ..Default::default() };
    let r = qry::Notes::StarOwners::new().run(&mut t.db, &who);
    verify2!(r.success, r.summary());
    compare!(r.changes, 2);
    compare!(stars_of(&mut t.db, a.id), 1);
    compare!(stars_of(&mut t.db, b.id), 1);
    compare!(stars_of(&mut t.db, c.id), 0);
});

rdil_test!(QryG2, update_with_set_and_no_where_finds_the_row_by_its_key, {
    let mut t = Db::new("set-key");
    let mut a = t.add(1, "a");
    t.add(1, "b");
    a.pinned = true;
    let r = qry::Notes::PinIt::new().run(&mut t.db, &a);
    verify2!(r.success, r.summary());
    compare!(r.changes, 1);
    let probe = app::Note { owner: 1, ..Default::default() };
    let pinned = qry::Notes::SameOwnerList::new().run(&mut t.db, &probe).rows.iter().filter(|n| n.pinned).count();
    compare!(pinned, 1);
});

rdil_test!(QryG2, delete_with_limit_over_a_batch_by_the_rows_own_name, {
    let mut t = Db::new("limit-batch");
    t.add(1, "a");
    t.add(1, "b");
    t.add(2, "c");
    let rows = vec![app::Note { owner: 1, ..Default::default() }, app::Note { owner: 2, ..Default::default() }];
    let r = qry::Notes::DropOldest::new().run(&mut t.db, &rows);
    verify2!(r.success, r.summary());
    compare!(r.changes, 2); // the oldest of owner 1, and owner 2's only one
    let probe = app::Note { owner: 1, ..Default::default() };
    let left = qry::Notes::SameOwnerList::new().run(&mut t.db, &probe).rows;
    compare!(left.len(), 1);
    compare!(left[0].title, "b");
});

rdil_test!(QryG2, a_select_given_a_row_goes_into_a_model, {
    let mut t = Db::new("select-model");
    let mut cx = cx();
    let a = t.add(3, "a");
    t.add(3, "b");
    t.add(3, "c");
    t.add(4, "d");
    *app::same_owner_now() = app::NoteModel::default();
    let r = qry::Notes::SameOwner::new().run(&mut cx, &mut t.db, &a);
    verify2!(r.success, r.summary());
    compare!(app::same_owner_now().rows.len(), 2);
    compare!(app::same_owner_now().rows[0].title, "b");

    // ...and on the worker, landed by pump().
    *app::same_owner_now() = app::NoteModel::default();
    let done = Rc::new(RefCell::new(false));
    let d2 = done.clone();
    qry::Notes::SameOwner::new().run_async(&mut cx, &t.db, a.clone(), move |_, res| *d2.borrow_mut() = res.success);
    verify!(wait_until(&mut cx, &done, 5000));
    compare!(app::same_owner_now().rows.len(), 2);
});

rdil_test!(QryG2, returning_on_a_column_insert_and_a_fragment_update, {
    let mut t = Db::new("returning");
    let mut n = app::Note { owner: 5, title: "x".into(), ..Default::default() };
    let r = qry::Notes::AddReturning::new().run(&mut t.db, &mut n);
    verify2!(r.success, r.summary());
    let Some(row) = r.row else { fail!("a row") };
    verify!(row.id > 0);
    compare!(row.created, "now");
    t.add(5, "y");
    let b = qry::Notes::BumpReturning::new().set_owner(5).run(&mut t.db);
    verify2!(b.success, b.summary());
    compare!(b.rows.len(), 2);
    compare!(b.rows[0].stars, 10);
});

rdil_test!(QryG2, the_registry_runs_a_query_on_the_worker, {
    let mut t = Db::new("registry");
    let mut cx = cx();
    t.add(7, "a");
    t.add(7, "b");
    let got: Rc<RefCell<q::TextResult>> = Default::default();
    let done = Rc::new(RefCell::new(false));
    let (g2, d2) = (got.clone(), done.clone());
    q::run_async(&mut cx, &t.db, "countOwner", vec![("owner".into(), "7".into())], move |_, r| {
        *g2.borrow_mut() = r.clone();
        *d2.borrow_mut() = true;
    });
    verify!(wait_until(&mut cx, &done, 5000));
    verify2!(got.borrow().success, got.borrow().summary());
    compare!(got.borrow().text, "2");

    *done.borrow_mut() = false;
    let (g2, d2) = (got.clone(), done.clone());
    q::run_async(&mut cx, &t.db, "noSuchQuery", Vec::new(), move |_, r| {
        *g2.borrow_mut() = r.clone();
        *d2.borrow_mut() = true;
    });
    verify!(wait_until(&mut cx, &done, 5000));
    compare!(got.borrow().failure, Failure::NoQuery);
});

rdil_test!(QryG2, a_database_the_app_hands_over, {
    let t = Db::new("handed");
    verify!(qry::g2::handed().is_none());
    qry::g2::use_db(&t.db);
    verify!(qry::g2::handed().is_some());
    qry::g2::unuse();
    verify!(qry::g2::handed().is_none());
});

rdil_test_main!();
