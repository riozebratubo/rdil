//! DIL's tests/qry-core/qry_unit_dtest.cpp: rdilc's Rust for qry_test.qry and qry_fk.qry
//! (compiled together, as `--with` each other) and rdil-sql's runtime that reads it.
//!
//! Nothing but SQLite is touched: an in-memory database per test, opened with the options
//! the apps use (foreign keys on). Covers the generated structs and their descriptors,
//! required and optional properties, `require`, SQL assembled from holes, binds of every
//! kind (an enum by its column's type, a list expanded to one mark a value), scalars,
//! `changes` and `last_rowid`, failures classified, functions and collations the app
//! registers, migrate() (the foreign-key-safe rebuild, the rollback of a migration that
//! leaves a violation behind), check_schema(), and the string-keyed registry.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-qry-core/qry_unit

use rdil_sql::qry::{self as q, Failure, SqlEnum};
use rdil_sql::{Database, Options, Value};
use rdil_test::*;
use rdil_test_qry_core::unit::qry;
use rdil_test_qry_core::unit::qry::PostsRepository::*;

fn registered() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(rdil_test_qry_core::unit::dil_register_queries);
}

/// A database like the app's: foreign keys on, its functions registered.
fn open_db(db: &mut Database) -> bool {
    registered();
    let o = Options { wal: false, ..Default::default() };
    if !db.open(":memory:", o) {
        return false;
    }
    db.create_function("fold", 1, |a| match a.first() {
        Some(Value::Text(t)) => Value::Text(t.to_ascii_uppercase()),
        _ => Value::Text(String::new()),
    });
    // the reverse of the bytes' order
    db.create_collation("reverse", |a, b| b.cmp(a));
    true
}

fn one_int(db: &mut Database, sql: &str) -> i64 {
    let mut st = db.prepare(sql);
    if st.ok() && st.step() { st.int64(0) } else { -1 }
}

fn one_text(db: &mut Database, sql: &str) -> String {
    let mut st = db.prepare(sql);
    if st.ok() && st.step() { st.string(0) } else { "<none>".into() }
}

/// The library Database, migrated, with the two tables it only describes.
fn make_library(db: &mut Database) -> bool {
    if !open_db(db) {
        return false;
    }
    let m = qry::library::migrate(db);
    if !m.success {
        eprintln!("{}", m.summary());
        return false;
    }
    db.exec("CREATE TABLE users(id INTEGER PRIMARY KEY, name TEXT, bio TEXT)") && db.exec("CREATE TABLE legacy_log(id INTEGER PRIMARY KEY, line TEXT NOT NULL, n)")
}

fn insert_post(db: &mut Database, text: &str, user: i64) -> i64 {
    let mut q = InsertPost::new();
    q.set_text(text).set_userId(user);
    let r = q.run(db);
    if r.success { r.scalar.unwrap_or(-1) } else { -1 }
}

fn fields(kv: &[(&str, &str)]) -> q::Fields {
    kv.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

//-----------------------------------------------------------------------------
// The generated structs and their descriptors
//-----------------------------------------------------------------------------

rdil_test!(Qry, descriptors, {
    registered();
    compare!(qry::Ping::id(), "ping");
    compare!(qry::URLCache::id(), "urlCache"); // a whole leading acronym
    compare!(FirstPost::id(), "firstPost"); // the first letter
    compare!(InsertPost::id(), "insertPost");

    let d = FirstPost::desc();
    compare!(d.name, "FirstPost");
    compare!(d.group, "PostsRepository");
    compare!(d.database, "library");
    compare!(d.fields.len(), 4);
    compare!(d.fields[0].name, "userId");
    expect!(!d.fields[0].required); // `: null`
    expect!(d.fields[0].omit);
    expect!(!d.fields[1].required); // has a default
    compare!(d.fields[3].enum_name, "Order");
    expect!(d.checked);

    let ins = InsertPost::desc();
    expect!(ins.fields[0].required); // no default
    expect!(!Free::desc().checked); // `unchecked`
    expect!(qry::URLCache::desc().checked);
    compare!(qry::URLCache::desc().group, "");

    // What the registry holds, by id.
    expect!(q::find_query("insertPost").is_some_and(|f| std::ptr::eq(f, ins)));
    expect!(q::find_query("ping").is_some());
    expect!(q::find_query("fkParents").is_some()); // the other file's
    expect!(q::find_query("nothing").is_none());
});

rdil_test!(Qry, enums, {
    compare!(qry::Order::DESC.name_of(), "DESC");
    compare!(qry::Status::Open as i64, 1); // `Open = 1`
    compare!(qry::Status::Closed as i64, 2); // ...and the next one follows
    expect!(qry::Status::from_name("Closed") == Some(qry::Status::Closed));
    expect!(qry::Status::from_name("closed").is_none());
});

rdil_test!(Qry, enum_holds_the_ends_of_int64, {
    const _: () = assert!(qry::Extremes::Least as i64 == i64::MIN);
    const _: () = assert!(qry::Extremes::Most as i64 == i64::MAX);
    expect!(qry::Extremes::from_name("Least") == Some(qry::Extremes::Least));
    expect!(qry::Extremes::from_int(i64::MIN) == qry::Extremes::Least);
});

//-----------------------------------------------------------------------------
// migrate() and check_schema()
//-----------------------------------------------------------------------------

rdil_test!(Qry, migrate_runs_what_has_not_run, {
    let mut db = Database::new();
    verify!(open_db(&mut db));

    let m = qry::library::migrate(&mut db);
    verify2!(m.success, m.summary());
    compare!(m.changes, 2); // both
    expect!(db.prepare("SELECT 1 FROM posts").ok());
    expect!(one_int(&mut db, "SELECT version FROM dil_schema WHERE id = 1") == 2); // `versions: table`
    compare!(db.user_version(), 0); // and user_version was left alone

    let m = qry::library::migrate(&mut db);
    verify2!(m.success, m.summary());
    compare!(m.changes, 0); // nothing new
    compare!(m.message, "up to date");
});

rdil_test!(Qry, check_schema, {
    let mut db = Database::new();
    verify!(open_db(&mut db));
    verify!(qry::library::migrate(&mut db).success);

    // The two described tables are not there yet.
    let c = qry::library::check_schema(&mut db);
    expect!(!c.success);
    compare!(c.failure, Failure::Schema);
    compare!(c.problems.len(), 2);
    expect!(c.problems[0].contains("table users is missing"));
    expect!(c.problems[1].contains("table legacy_log is missing"));

    verify!(db.exec("CREATE TABLE users(id INTEGER PRIMARY KEY, name TEXT, bio TEXT)"));
    verify!(db.exec("CREATE TABLE legacy_log(id INTEGER PRIMARY KEY, line TEXT NOT NULL, n)"));
    let c = qry::library::check_schema(&mut db);
    expect2!(c.success, c.message);

    // A column of another type, and one gone.
    verify!(db.exec("DROP TABLE users"));
    verify!(db.exec("CREATE TABLE users(id TEXT, name TEXT)"));
    let c = qry::library::check_schema(&mut db);
    expect!(!c.success);
    expect!(c.problems.iter().any(|p| p.contains("users.id is TEXT, and it is described as int")));
    expect!(c.problems.iter().any(|p| p.contains("table users has no column bio")));

    // A function the app never registered, and a collation.
    let mut bare = Database::new();
    verify!(bare.open(":memory:", Options::default()));
    verify!(qry::library::migrate(&mut bare).success);
    bare.exec("CREATE TABLE users(id INTEGER PRIMARY KEY, name TEXT, bio TEXT)");
    bare.exec("CREATE TABLE legacy_log(id INTEGER PRIMARY KEY, line TEXT NOT NULL, n)");
    let c = qry::library::check_schema(&mut bare);
    expect!(!c.success);
    expect!(c.problems.iter().any(|p| p.contains("fold was never registered")));
    expect!(c.problems.iter().any(|p| p.contains("collation reverse was never registered")));
});

rdil_test!(Qry, migrate_keeps_child_rows_through_a_table_rebuild, {
    let mut db = Database::new();
    verify!(open_db(&mut db));

    // A database at version 1, with children: migration 2 rebuilds `parent`, and DROP
    // TABLE with foreign keys on would delete every child.
    verify!(db.exec(
        "CREATE TABLE parent(id INTEGER PRIMARY KEY, name TEXT);\
         CREATE TABLE child(id INTEGER PRIMARY KEY, parent_id INTEGER NOT NULL \
         REFERENCES parent(id) ON DELETE CASCADE);\
         INSERT INTO parent VALUES (1, 'a'), (2, NULL);\
         INSERT INTO child VALUES (10, 1), (11, 1), (12, 2)"
    ));
    verify!(db.set_user_version(1));
    compare!(one_int(&mut db, "PRAGMA foreign_keys"), 1);

    let m = qry::fkdb::migrate(&mut db);
    verify2!(m.success, m.summary());
    compare!(m.changes, 1);

    compare!(qry::FkChildren::new().run(&mut db).scalar.unwrap_or(-1), 3); // no cascade
    compare!(qry::FkParents::new().run(&mut db).scalar.unwrap_or(-1), 2);
    compare!(one_text(&mut db, "SELECT name FROM parent WHERE id = 2"), ""); // the copy ran
    compare!(db.user_version(), 2);
    compare!(one_int(&mut db, "PRAGMA foreign_keys"), 1); // and they are back on
});

rdil_test!(Qry, migrate_rolls_back_a_migration_that_adds_a_violation, {
    let mut db = Database::new();
    verify!(open_db(&mut db));

    let m = qry::badmig::migrate(&mut db);
    expect!(!m.success);
    compare!(m.failure, Failure::Migration);
    expect2!(m.message.contains("migration 2") && m.message.contains("foreign-key violation"), m.message);

    // Migration 1 stood; 2 did not, and left nothing behind.
    compare!(db.user_version(), 1);
    compare!(one_int(&mut db, "SELECT count(*) FROM c"), 0);
    compare!(one_int(&mut db, "PRAGMA foreign_keys"), 1);
    expect!(!db.in_transaction());
});

rdil_test!(Qry, migrate_is_not_locked_out_by_a_violation_already_there, {
    let mut db = Database::new();
    verify!(open_db(&mut db));

    // A shared database that already has a dangling child. A migration that adds none is
    // fine; only the violations it adds count.
    verify!(db.exec("PRAGMA foreign_keys=OFF"));
    verify!(db.exec(
        "CREATE TABLE parent(id INTEGER PRIMARY KEY, name TEXT);\
         CREATE TABLE child(id INTEGER PRIMARY KEY, parent_id INTEGER NOT NULL \
         REFERENCES parent(id) ON DELETE CASCADE);\
         INSERT INTO child VALUES (10, 404)"
    ));
    verify!(db.set_user_version(1));
    verify!(db.exec("PRAGMA foreign_keys=ON"));

    let m = qry::fkdb::migrate(&mut db);
    expect2!(m.success, m.summary());
    compare!(db.user_version(), 2);
});

rdil_test!(Qry, migrate_refuses_a_transaction, {
    let mut db = Database::new();
    verify!(open_db(&mut db));
    verify!(db.begin());
    let m = qry::fkdb::migrate(&mut db);
    expect!(!m.success);
    compare!(m.failure, Failure::Migration);
    expect!(m.message.contains("inside a transaction"));
    expect!(db.rollback());
    expect!(qry::fkdb::migrate(&mut db).success); // and outside one it runs
});

// Framework review 2026-11-03d: a nested begin() is a savepoint, counted. A transaction
// SQLite ended under it left the count standing, so the next begin()'s commit() was a
// RELEASE of a savepoint that no longer existed.
rdil_test!(Qry, a_savepoint_count_outlived_by_its_transaction_is_dropped, {
    let mut db = Database::new();
    verify!(open_db(&mut db));
    verify!(db.exec("CREATE TABLE sp(x INTEGER)"));
    verify!(db.begin()); // BEGIN IMMEDIATE
    verify!(db.begin()); // SAVEPOINT dil_sp1
    verify!(db.exec("ROLLBACK")); // the whole transaction, from under it
    expect!(!db.in_transaction());
    expect!(!db.commit()); // nothing is open to commit

    verify!(db.begin());
    verify!(db.exec("INSERT INTO sp VALUES (1)"));
    verify2!(db.commit(), db.error().to_string());
    expect!(!db.in_transaction());

    // And rollback() the same way round.
    verify!(db.begin());
    verify!(db.begin());
    verify!(db.exec("ROLLBACK"));
    db.rollback();
    verify!(db.begin());
    verify!(db.exec("INSERT INTO sp VALUES (2)"));
    verify2!(db.commit(), db.error().to_string());
    expect!(!db.in_transaction());
    compare!(one_int(&mut db, "SELECT count(*) FROM sp"), 2);
});

//-----------------------------------------------------------------------------
// Running
//-----------------------------------------------------------------------------

rdil_test!(Qry, insert_gives_a_scalar_changes_and_last_rowid, {
    let mut db = Database::new();
    verify!(make_library(&mut db));

    let mut q = InsertPost::new();
    q.set_text("hello").set_userId(7);
    let r = q.run(&mut db);
    verify2!(r.success, r.summary());
    compare!(r.scalar, Some(1)); // RETURNING id
    compare!(r.changes, 1);
    compare!(r.last_rowid, 1);
    compare!(r.sqlite_code, 0);

    expect!(insert_post(&mut db, "again", 7) == 2);
    let count = CountPosts::new();
    compare!(count.run(&mut db).scalar.unwrap_or(-1), 2);

    // A select changes nothing, and leaves no stale rowid behind it.
    let c = count.run(&mut db);
    compare!(c.changes, 0);
    compare!(c.last_rowid, 0);
    expect!(c.summary().starts_with("ok"));
});

rdil_test!(Qry, a_required_property_never_set, {
    let mut db = Database::new();
    verify!(make_library(&mut db));

    let mut q = InsertPost::new();
    q.set_text("x");
    let r = q.run(&mut db);
    expect!(!r.success);
    compare!(r.failure, Failure::MissingField);
    compare!(r.message, "insertPost: userId was never set");
    compare!(r.summary(), "missing field: insertPost: userId was never set");
    compare!(one_int(&mut db, "SELECT count(*) FROM posts"), 0); // nothing ran
});

rdil_test!(Qry, require_lines_in_order_before_the_connection_is_touched, {
    let mut closed = Database::new(); // never opened: a Require needs no connection
    let mut q = InsertPost::new();
    q.set_text("").set_userId(0);
    let r = q.run(&mut closed);
    compare!(r.failure, Failure::Require);
    compare!(r.message, "a post needs text"); // the first that fails

    q.set_text("ok");
    compare!(q.run(&mut closed).message, "userId is out of range"); // `and` of two comparisons
    q.set_userId(1000001);
    compare!(q.run(&mut closed).message, "userId is out of range");
    q.set_userId(5).set_text("forbidden");
    compare!(q.run(&mut closed).message, "that text is not allowed"); // `not ( )`
    q.set_text("fine");
    compare!(q.run(&mut closed).failure, Failure::NotOpen); // now it gets as far as the connection

    // Int arithmetic in a `require` wraps: at i64::MAX, `big + 1 < big`, `big * 2 == -2`,
    // and -(i64::MIN) is itself.
    let mut w = WrapCheck::new();
    w.set_big(i64::MAX);
    compare!(w.run(&mut closed).failure, Failure::NotOpen); // past the require
    w.set_big(5);
    compare!(w.run(&mut closed).failure, Failure::Require);

    // A `require` that came in through `use`.
    let mut p = PostsOfUser::new();
    compare!(p.run(&mut closed).failure, Failure::MissingField);
    p.set_userId(0);
    compare!(p.run(&mut closed).message, "userId must be positive");
});

rdil_test!(Qry, holes_assemble_the_statement, {
    let mut db = Database::new();
    verify!(make_library(&mut db));
    insert_post(&mut db, "hello world", 7);
    insert_post(&mut db, "second", 8);
    insert_post(&mut db, "help", 8);

    let mut q = FirstPost::new();
    compare!(q.run(&mut db).scalar.unwrap_or(-1), 1); // no filter, ASC
    q.set_order(qry::Order::DESC);
    compare!(q.run(&mut db).scalar.unwrap_or(-1), 3); // ...DESC

    q.set_userId(8);
    compare!(q.run(&mut db).scalar.unwrap_or(-1), 3);
    q.set_order(qry::Order::ASC);
    compare!(q.run(&mut db).scalar.unwrap_or(-1), 2);

    q.set_search("x").set_pattern("hel%"); // the second branch
    compare!(q.run(&mut db).scalar.unwrap_or(-1), 3);
    q.unset_userId(); // an optional unset again
    compare!(q.run(&mut db).scalar.unwrap_or(-1), 1);

    q.set_pattern("zzz%");
    let none = q.run(&mut db);
    expect!(none.success);
    expect!(none.scalar.is_none()); // no row: empty, not an error
});

rdil_test!(Qry, enums_bind_by_the_type_of_their_column, {
    let mut db = Database::new();
    verify!(make_library(&mut db));
    insert_post(&mut db, "a", 1);

    let mut s = SetStatus::new();
    s.set_postId(1).set_status(qry::Status::Closed);
    verify2!(s.run(&mut db).success, "SetStatus");
    compare!(one_int(&mut db, "SELECT status FROM posts WHERE id = 1"), 2);
    compare!(one_text(&mut db, "SELECT typeof(status) FROM posts WHERE id = 1"), "integer");

    let mut t = SetState::new();
    t.set_postId(1).set_status(qry::Status::Closed);
    verify2!(t.run(&mut db).success, "SetState");
    compare!(one_text(&mut db, "SELECT state FROM posts WHERE id = 1"), "Closed"); // the name

    let mut c = CountWithStatus::new();
    c.set_status(qry::Status::Closed);
    compare!(c.run(&mut db).scalar.unwrap_or(-1), 1);
    c.set_status(qry::Status::Open);
    compare!(c.run(&mut db).scalar.unwrap_or(-1), 0);

    // `{status:int}`, where the column cannot be seen through abs().
    let mut x = CountWithStatusCast::new();
    x.set_status(qry::Status::Closed);
    compare!(x.run(&mut db).scalar.unwrap_or(-1), 1);
});

rdil_test!(Qry, enums_by_position_and_through_aliases, {
    let mut db = Database::new();
    verify!(make_library(&mut db));
    verify!(db.exec("INSERT INTO users(id, name) VALUES (7, 'ana')"));

    // One property, two columns: the int one and the text one.
    let mut a = AddWithStatus::new();
    a.set_text("x").set_userId(7).set_status(qry::Status::Closed);
    let r = a.run(&mut db);
    verify2!(r.success, r.summary());
    compare!(one_int(&mut db, "SELECT status FROM posts WHERE id = 1"), 2);
    compare!(one_text(&mut db, "SELECT state FROM posts WHERE id = 1"), "Closed");

    let mut j = CountJoined::new();
    j.set_status(qry::Status::Closed).set_state(qry::Status::Closed).set_name("ana");
    compare!(j.run(&mut db).scalar.unwrap_or(-1), 1);
    j.set_status(qry::Status::Open);
    compare!(j.run(&mut db).scalar.unwrap_or(-1), 0);
    j.set_status(qry::Status::Closed).set_state(qry::Status::Draft);
    compare!(j.run(&mut db).scalar.unwrap_or(-1), 0);
});

rdil_test!(Qry, lists_expand_to_a_mark_per_value, {
    let mut db = Database::new();
    verify!(make_library(&mut db));
    for _ in 0..5 {
        insert_post(&mut db, "p", 1);
    }

    let mut q = PostsByIds::new();
    q.set_ids(vec![1, 2, 99]);
    compare!(q.run(&mut db).scalar.unwrap_or(-1), 2);
    q.set_ids(vec![]); // IN () is false
    let e = q.run(&mut db);
    verify2!(e.success, e.summary());
    compare!(e.scalar.unwrap_or(-1), 0);
    q.set_ids(vec![1, 2, 3, 4, 5]);
    compare!(q.run(&mut db).scalar.unwrap_or(-1), 5);

    db.exec("UPDATE posts SET label = 'a' WHERE id = 1; UPDATE posts SET label = 'b' WHERE id = 2");
    let mut l = PostsByLabels::new();
    l.set_labels(vec!["a".into(), "b".into(), "c".into()]);
    compare!(l.run(&mut db).scalar.unwrap_or(-1), 2);

    // More than the limit on one statement's marks is SQLite's to refuse.
    q.set_ids(vec![1; 40000]);
    let big = q.run(&mut db);
    expect!(!big.success);
    compare!(big.failure, Failure::Sql);
});

// A list's values are a mark each, so every length is another statement: the cache's
// unpinned ones, let go of past its cap (review 2026-11-02b).
rdil_test!(Qry, list_lengths_do_not_pin_a_statement_each, {
    let mut db = Database::new();
    verify!(make_library(&mut db));
    let mut q = PostsByIds::new();
    q.set_ids(vec![1]);
    verify!(q.run(&mut db).success);
    let before = db.live_statements();
    for n in 2..=300 {
        q.set_ids(vec![1; n]);
        verify!(q.run(&mut db).success);
    }
    let after = db.live_statements();
    verify2!(after - before <= 40, format!("statements alive: {before} after one length, {after} after 300"));
});

rdil_test!(Qry, an_unset_optional_binds_null_and_a_constraint_is_named, {
    let mut db = Database::new();
    verify!(make_library(&mut db));
    insert_post(&mut db, "a", 1);
    insert_post(&mut db, "b", 1);

    let mut s = SetLabel::new();
    s.set_postId(1); // label never set: NULL
    verify2!(s.run(&mut db).success, "null label");
    s.set_label("x");
    verify2!(s.run(&mut db).success, "first x");

    s.set_postId(2);
    let r = s.run(&mut db); // UNIQUE
    expect!(!r.success);
    compare!(r.failure, Failure::Constraint);
    compare!(r.sqlite_code, 19);
    expect2!(r.message.contains("UNIQUE"), r.message);
    compare!(r.changes, 0);
});

rdil_test!(Qry, a_bound_limit_and_changes, {
    let mut db = Database::new();
    verify!(make_library(&mut db));
    for _ in 0..4 {
        insert_post(&mut db, "p", 7);
    }
    let mut d = DeletePosts::new();
    d.set_userId(7).set_count(3);
    let r = d.run(&mut db);
    verify2!(r.success, r.summary());
    compare!(r.changes, 3);
    compare!(r.last_rowid, 0);
    compare!(one_int(&mut db, "SELECT count(*) FROM posts"), 1);
});

rdil_test!(Qry, the_apps_functions_and_collations, {
    let mut db = Database::new();
    verify!(make_library(&mut db));
    insert_post(&mut db, "hello", 1);

    let mut f = Folded::new();
    f.set_postId(1);
    let r = f.run(&mut db);
    verify2!(r.success, r.summary());
    compare!(r.scalar.clone().unwrap_or_else(|| "<none>".into()), "HELLO");

    db.exec("UPDATE posts SET label = 'apple'; ");
    insert_post(&mut db, "b", 1);
    db.exec("UPDATE posts SET label = 'zebra' WHERE id = 2");
    // ORDER BY ... COLLATE reverse: last first
    compare!(LastLabel::new().run(&mut db).scalar.unwrap_or_else(|| "<none>".into()), "zebra");
});

rdil_test!(Qry, a_hole_nobody_can_list_is_written_by_the_app, {
    let mut db = Database::new();
    verify!(make_library(&mut db));
    insert_post(&mut db, "a", 7);
    insert_post(&mut db, "b", 8);

    let mut f = Free::new();
    f.set_clause("user_id = 7");
    compare!(f.run(&mut db).scalar.unwrap_or(-1), 1);

    f.set_clause("nonsense("); // the app's mistake, at run time
    let r = f.run(&mut db);
    expect!(!r.success);
    compare!(r.failure, Failure::Sql);
});

rdil_test!(Qry, arithmetic_and_length_in_a_condition, {
    let mut db = Database::new();
    verify!(make_library(&mut db));
    for _ in 0..6 {
        insert_post(&mut db, "p", 1);
    }
    let mut q = Limited::new();
    q.set_ids(vec![1, 2, 3, 4, 5, 6]); // 6 > 3 * 2 - 1
    compare!(q.run(&mut db).scalar.unwrap_or(-1), 6);
    q.set_ids(vec![1, 2]);
    compare!(q.run(&mut db).scalar.unwrap_or(-1), 2);
    q.set_cap(1);
    compare!(q.run(&mut db).scalar.unwrap_or(-1), 2);
});

rdil_test!(Qry, reals_and_bools_bind, {
    let mut db = Database::new();
    verify!(make_library(&mut db));
    let mut a = Averaged::new();
    let r = a.run(&mut db);
    verify2!(r.success, r.summary());
    expect_near!(r.scalar.unwrap_or(-1.0), 1.0, 1e-9); // 0.5 * 2
    a.set_ratio(1.25);
    expect_near!(a.run(&mut db).scalar.unwrap_or(-1.0), 2.5, 1e-9);
});

rdil_test!(Qry, not_open, {
    let mut closed = Database::new();
    let r = qry::Ping::new().run(&mut closed);
    expect!(!r.success);
    compare!(r.failure, Failure::NotOpen);
    compare!(qry::library::migrate(&mut closed).failure, Failure::NotOpen);
    compare!(qry::library::check_schema(&mut closed).failure, Failure::NotOpen);
});

rdil_test!(Qry, a_statement_sqlite_refuses_at_run_time, {
    let mut db = Database::new();
    verify!(open_db(&mut db)); // not migrated: no `posts`
    let r = CountPosts::new().run(&mut db);
    expect!(!r.success);
    compare!(r.failure, Failure::Sql);
    expect2!(r.message.contains("no such table"), r.message);
    expect!(r.sqlite_code != 0);
});

//-----------------------------------------------------------------------------
// The string-keyed registry
//-----------------------------------------------------------------------------

rdil_test!(Qry, registry_runs_by_id, {
    let mut db = Database::new();
    verify!(make_library(&mut db));

    let r = q::run(&mut db, "insertPost", &fields(&[("text", "viaregistry"), ("userId", "5")]));
    verify2!(r.success, r.summary());
    compare!(r.text, "1"); // the scalar, as text
    expect!(r.has_text);
    compare!(r.changes, 1);

    compare!(q::run(&mut db, "countPosts", &fields(&[])).text, "1");
    compare!(q::run(&mut db, "postsByIds", &fields(&[("ids", "1, 2,3")])).text, "1");
    compare!(q::run(&mut db, "postsByIds", &fields(&[("ids", "")])).text, "0");
    compare!(q::run(&mut db, "firstPost", &fields(&[("order", "DESC"), ("userId", "5")])).text, "1");

    let r = q::run(&mut db, "setStatus", &fields(&[("postId", "1"), ("status", "Open")]));
    verify2!(r.success, r.summary());
    expect!(!r.has_text); // no `returns:`
    compare!(one_int(&mut db, "SELECT status FROM posts WHERE id = 1"), 1);

    compare!(q::run(&mut db, "averaged", &fields(&[("ratio", "0.25"), ("flag", "false")])).text, "0.5");

    // What it refuses.
    compare!(q::run(&mut db, "nothing", &fields(&[])).failure, Failure::NoQuery);
    let r = q::run(&mut db, "insertPost", &fields(&[("text", "x"), ("nope", "1")]));
    compare!(r.failure, Failure::UnknownField);
    expect!(r.message.contains("nope"));
    let r = q::run(&mut db, "insertPost", &fields(&[("text", "x"), ("userId", "abc")]));
    compare!(r.failure, Failure::BadField);
    expect2!(r.message.contains("userId is \"abc\", not an int"), r.message);
    compare!(q::run(&mut db, "firstPost", &fields(&[("order", "SIDEWAYS")])).failure, Failure::BadField);
    compare!(q::run(&mut db, "averaged", &fields(&[("flag", "maybe")])).failure, Failure::BadField);
    // the typed struct's own check
    compare!(q::run(&mut db, "insertPost", &fields(&[("text", "x")])).failure, Failure::MissingField);
    compare!(q::run(&mut db, "insertPost", &fields(&[("text", ""), ("userId", "3")])).failure, Failure::Require);
});

rdil_test!(Qry, parsing, {
    expect!(q::parse_int(" -12 ") == Some(-12));
    expect!(q::parse_int("1.5").is_none());
    expect!(q::parse_int("").is_none());
    expect!(q::parse_int("99999999999999999999").is_none());
    expect!(q::parse_real("2.5e1") == Some(25.0));
    expect!(q::parse_real("x").is_none());
    expect!(q::parse_bool("TRUE") == Some(true));
    expect!(q::parse_bool("0") == Some(false));
    expect!(q::parse_bool("yes").is_none());
    let t = q::parse_text_list("a,b\\,c,,d");
    compare!(t.len(), 4);
    compare!(t[1], "b,c");
    compare!(t[2], "");
    compare!(q::real_text(3.0), "3.0");
    compare!(q::real_text(0.5), "0.5");
});

rdil_test!(Qry, assembly, {
    let mut a = q::Assembly::new();
    a.text("WHERE x = ");
    a.bind_int(Some(5));
    a.text(" AND y IN (");
    a.bind_ints(Some(&[1, 2, 3]));
    a.text(") AND z = ");
    a.bind_text(None);
    compare!(a.sql(), "WHERE x = ?1 AND y IN (?2,?3,?4) AND z = ?5");
    compare!(a.bind_count(), 5);
    expect!(a.binds()[4] == q::Bind::Null);
    expect!(a.binds()[1] == q::Bind::Int(1));

    // An empty list is a no-row subquery, not nothing: `IN ()` is a SQLite extension
    // (dilc review pass 2, 2026-10-18).
    let mut e = q::Assembly::new();
    e.text("IN (");
    e.bind_ints(Some(&[]));
    e.text(")");
    compare!(e.sql(), "IN (SELECT NULL WHERE 0)");

    compare!(q::idiv(7, 0), 0);
    compare!(q::imod(7, 0), 0);
    compare!(q::idiv(7, 2), 3);
});

rdil_test_main!();
