//! DIL's tests/qry-core/qry_element_dtest.cpp: the `Query` element, qry_element.dil driven
//! through rdil-test's Screen, real time between frames for an answer that comes back off
//! the database worker, and a database file under the temp folder.
//!
//! What is checked: what a Query reports (busy, success, failure as a QryFailure, message,
//! changes, lastRowid, rowCount, elapsed), what its handlers read of `result` (a scalar, a
//! row rdilc wrote, an exists), a property bound to the screen's own, a required-property
//! failure, rows landing in a model on the frame thread, cancel() interrupting a running
//! statement, a second run() superseding the first, a screen dropped with a query in
//! flight, and a Database the app hands over.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-qry-element/qry_element

use rdil_sql::qry::{self as q, Failure, Node};
use rdil_sql::{Database, Options};
use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::*;
use rdil_test_qry_element::app;
use rdil_test_qry_element::qry;
use rdil_test_qry_element::qry_element::{QueryElement, QueryElementUp};
use rdil_ui::generated::NoUp;
use std::time::{Duration, Instant};

/// The Queries in the order they are written.
const NOTES: usize = 0;
const ADD: usize = 1;
const COUNT: usize = 2;
const BAD: usize = 7;
const SLOW: usize = 10;
const PLAIN: usize = 12;

type Scr = Screen<QueryElement>;

fn dir() -> std::path::PathBuf {
    let d = std::env::temp_dir().join("rdil-qry-element-test");
    let _ = std::fs::create_dir_all(&d);
    d
}

fn wipe(path: &str) {
    q::release_connections(Some(path));
    for s in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{path}{s}"));
    }
}

/// The layer's Database (`elems`, per_thread), open on a file of its own for a test.
struct Db {
    path: String,
    ok: bool,
}

impl Db {
    fn new(tag: &str) -> Db {
        let path = dir().join(format!("{tag}.db")).to_string_lossy().replace('\\', "/");
        wipe(&path);
        app::notes_now().rows.clear();
        app::notes_now().reset();
        let ok = qry::elems::open(&path, Options::default()).success && qry::elems::migrate_here().success;
        Db { path, ok }
    }
}

impl Drop for Db {
    fn drop(&mut self) {
        qry::elems::close();
        wipe(&self.path);
    }
}

fn add_note(title: &str, stars: i64) -> bool {
    let mut q = qry::Elems::AddNote::new();
    q.set_title(title).set_stars(stars);
    q.run_here().success
}

fn screen() -> Scr {
    Screen::with_setup(ScreenOptions::default(), |cx| rdil_test_qry_element::dil_init_modules(cx))
}

fn node(s: &Scr, n: usize) -> &Node {
    s.query_node(n).expect("a Query at that place")
}

fn anything_busy(s: &Scr) -> bool {
    (0..=PLAIN).any(|i| node(s, i).busy())
}

/// Frames, each after what the worker posted (a host's loop runs posted tasks between
/// frames; the Screen leaves that to the suite).
fn frames(s: &mut Scr, n: usize) {
    for _ in 0..n {
        q::pump(s.cx());
        s.frame();
    }
}

/// Real time between frames, for an answer that has to come back off the worker first.
fn settle(s: &mut Scr, ms: u64) {
    let until = Instant::now() + Duration::from_millis(ms);
    loop {
        frames(s, 1);
        if !anything_busy(s) || Instant::now() >= until {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    frames(s, 3); // the frame the handler runs in, and the one that shows it
}

/// Turns the loop for `ms` (dil::test::wait).
fn spin(s: &mut Scr, ms: u64) {
    let until = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < until {
        frames(s, 1);
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn call(s: &mut Scr, f: fn(&mut QueryElement, &mut rdil_ui::Cx, &rdil_ui::Ctx, &mut dyn QueryElementUp)) {
    s.between(|k, cx, c| f(k, cx, c, &mut NoUp));
}

//-----------------------------------------------------------------------------
// what it is, and what it reports
//-----------------------------------------------------------------------------

rdil_test!(QryElement, before_anything_is_asked_for, {
    let db = Db::new("e1");
    verify!(db.ok);
    let mut s = screen();
    frames(&mut s, 2);
    expect2!(s.line() == "idle", "nothing asked for yet");
    expect2!(!node(&s, NOTES).busy(), "not busy before run()");
    expect2!(s.text("#busyLine") == "resting", "a binding on `busy` reads false");
    expect2!(s.text("#whyLine") == "other", "failure reads as QryFailure.None");
});

rdil_test!(QryElement, a_scalar_is_read_in_the_handler_and_a_binding_follows_the_query, {
    let db = Db::new("e2");
    verify!(db.ok);
    verify!(add_note("a", 0) && add_note("b", 0) && add_note("c", 0));
    let mut s = screen();
    frames(&mut s, 2);
    call(&mut s, QueryElement::fn_count_notes);
    expect2!(node(&s, COUNT).busy(), "busy from the moment run() is called");
    settle(&mut s, 3000);
    expect2!(!node(&s, COUNT).busy(), "done");
    expect2!(node(&s, COUNT).success(), "success");
    compare!(s.total(), 3);
    expect2!(s.found(), "a scalar that was not NULL is found");
    compare!(node(&s, COUNT).failure(), 0);
    expect2!(node(&s, COUNT).elapsed() >= 0.0, "elapsed is in milliseconds");
    compare!(s.text("#countLine"), "0 timed");
});

rdil_test!(QryElement, a_write_reports_changes_and_the_new_rowid_and_binds_a_property, {
    let db = Db::new("e3");
    verify!(db.ok);
    let mut s = screen();
    frames(&mut s, 2);
    s.between(|k, cx, c| k.set_new_title(cx, c, "bound".into()));
    frames(&mut s, 2); // the binding writes the query's property
    call(&mut s, QueryElement::fn_add_note);
    settle(&mut s, 3000);
    compare!(s.line(), "added 1 changes 1");
    compare!(node(&s, ADD).changes(), 1);
    compare!(node(&s, ADD).last_rowid(), 1);
    compare!(qry::Elems::CountNotes::new().run_here().scalar, Some(1));
    let mut t = qry::Elems::TitleOf::new();
    t.set_noteId(1);
    compare!(t.run_here().scalar, Some("bound".to_string()));

    // The property moves; what goes on is what it held when run() ran.
    s.between(|k, cx, c| k.set_new_title(cx, c, "second".into()));
    frames(&mut s, 2);
    call(&mut s, QueryElement::fn_add_note);
    settle(&mut s, 3000);
    compare!(t.set_noteId(2).run_here().scalar, Some("second".to_string()));
});

rdil_test!(QryElement, strings_reals_and_exists_are_read_too, {
    let db = Db::new("e4");
    verify!(db.ok);
    verify!(add_note("alpha", 4) && add_note("beta", 8));
    let mut s = screen();
    frames(&mut s, 2);
    s.between(|k, cx, c| k.set_lookup(cx, c, 2));
    frames(&mut s, 2);
    call(&mut s, QueryElement::fn_look_title);
    settle(&mut s, 3000);
    compare!(s.title(), "beta");
    call(&mut s, QueryElement::fn_look_average);
    settle(&mut s, 3000);
    compare_near!(s.average(), 6.0, 0.001);
    call(&mut s, QueryElement::fn_look_has);
    settle(&mut s, 3000);
    expect2!(s.has_stars(), "a row with 5 stars or more exists");
});

rdil_test!(QryElement, a_row_rdilc_wrote_is_read_a_member_at_a_time, {
    let db = Db::new("e5");
    verify!(db.ok);
    verify!(add_note("alpha", 4));
    verify!(qry::elems::with_connection(|c| c.exec("UPDATE notes SET score = 2.5 WHERE id = 1")) == Ok(true));
    let mut s = screen();
    frames(&mut s, 2);
    s.between(|k, cx, c| k.set_lookup(cx, c, 1));
    frames(&mut s, 2);
    call(&mut s, QueryElement::fn_look_row);
    settle(&mut s, 3000);
    expect2!(s.found(), "the row is there");
    compare!(s.title(), "alpha");
    compare!(s.row_stars(), 4);
    compare_near!(s.row_score(), 2.5, 0.001);

    // No such row: found is false, and the members read as their defaults.
    s.between(|k, cx, c| k.set_lookup(cx, c, 99));
    frames(&mut s, 2);
    call(&mut s, QueryElement::fn_look_row);
    settle(&mut s, 3000);
    expect2!(!s.found(), "no such row");
    compare!(s.title(), "");
    compare!(s.row_stars(), 0);
});

//-----------------------------------------------------------------------------
// failures
//-----------------------------------------------------------------------------

rdil_test!(QryElement, a_require_that_fails_is_a_failure_with_a_QryFailure_and_a_message, {
    let db = Db::new("e6");
    verify!(db.ok);
    let mut s = screen();
    frames(&mut s, 2);
    call(&mut s, QueryElement::fn_break_it);
    settle(&mut s, 3000);
    expect2!(!node(&s, BAD).success(), "not a success");
    compare!(s.failed(), "Require");
    expect2!(s.why().contains("stars cannot be negative"), "the message names the clause");
    compare!(s.failures(), 1);
    compare!(s.line(), "idle"); // onFinished did not run
    compare!(s.text("#whyLine"), "require"); // `failure == QryFailure.Require`
    compare!(node(&s, BAD).failure(), Failure::Require as i32);
});

rdil_test!(QryElement, a_query_on_a_database_nobody_opened_fails_as_not_open, {
    qry::elems::close();
    let mut s = screen();
    frames(&mut s, 2);
    call(&mut s, QueryElement::fn_load_notes);
    settle(&mut s, 3000);
    compare!(s.failed(), "NotOpen");
    compare!(s.failures(), 1);
});

//-----------------------------------------------------------------------------
// list and optional properties
//-----------------------------------------------------------------------------

rdil_test!(QryElement, a_list_property_is_given_from_a_dil_list, {
    let db = Db::new("e7");
    verify!(db.ok);
    verify!(add_note("first", 0) && add_note("second", 0) && add_note("third", 0));
    let mut s = screen();
    frames(&mut s, 2);
    call(&mut s, QueryElement::fn_look_titles);
    settle(&mut s, 3000);
    compare!(s.total(), 2);
});

rdil_test!(QryElement, an_optional_property_filters_only_when_the_screen_gives_it_one, {
    let db = Db::new("e8");
    verify!(db.ok);
    verify!(add_note("a", 1) && add_note("b", 5) && add_note("c", 9));
    let mut s = screen();
    frames(&mut s, 2);
    s.between(|k, cx, c| k.set_min_stars(cx, c, 5));
    frames(&mut s, 2);
    call(&mut s, QueryElement::fn_look_filtered);
    settle(&mut s, 3000);
    compare!(s.total(), 2);
});

//-----------------------------------------------------------------------------
// rows into a model
//-----------------------------------------------------------------------------

rdil_test!(QryElement, rows_land_in_the_model_on_the_frame_thread_and_the_handler_sees_the_count, {
    let db = Db::new("e9");
    verify!(db.ok);
    verify!(add_note("a", 0) && add_note("b", 0) && add_note("c", 0));
    let mut s = screen();
    frames(&mut s, 2);
    call(&mut s, QueryElement::fn_load_notes);
    settle(&mut s, 3000);
    compare!(s.line(), "rows 3");
    compare!(node(&s, NOTES).row_count(), 3);
    verify!(app::notes_now().rows.len() == 3);
    compare!(app::notes_now().inserts, 3);
    compare!(s.finishes(), 1);

    // Again with one more: merged by key, nothing replaced.
    verify!(add_note("d", 0));
    app::notes_now().reset();
    call(&mut s, QueryElement::fn_load_notes);
    settle(&mut s, 3000);
    verify!(app::notes_now().rows.len() == 4);
    compare!(app::notes_now().inserts, 1);
    compare!(app::notes_now().assigns, 0);
});

//-----------------------------------------------------------------------------
// cancel(), and a second run()
//-----------------------------------------------------------------------------

rdil_test!(QryElement, cancel_stops_a_running_statement_and_no_handler_runs, {
    let db = Db::new("e10");
    verify!(db.ok);
    verify!(add_note("a", 0));
    let mut s = screen();
    frames(&mut s, 2);
    call(&mut s, QueryElement::fn_start_slow);
    spin(&mut s, 100); // it is running by now
    expect2!(node(&s, SLOW).busy(), "busy");
    call(&mut s, QueryElement::fn_stop_slow);
    expect2!(!node(&s, SLOW).busy(), "not busy once cancelled");

    // The worker is free again -- interrupted, not left to finish.
    call(&mut s, QueryElement::fn_count_notes);
    settle(&mut s, 4000);
    compare!(s.total(), 1);
    compare!(s.failures(), 0);
    expect2!(s.line() != "slow done", "neither handler ran for what was cancelled");
});

rdil_test!(QryElement, a_second_run_supersedes_the_first_which_says_nothing, {
    let db = Db::new("e11");
    verify!(db.ok);
    verify!(add_note("a", 0));
    let mut s = screen();
    frames(&mut s, 2);
    call(&mut s, QueryElement::fn_load_notes);
    call(&mut s, QueryElement::fn_load_notes); // before a frame: the first cannot have been delivered
    settle(&mut s, 3000);
    compare!(s.finishes(), 1);
    compare!(s.failures(), 0);
    compare!(app::notes_now().inserts, 1); // and the model heard about one answer
});

rdil_test!(QryElement, a_screen_dropped_with_a_query_in_flight_leaves_the_worker_free, {
    let db = Db::new("e12");
    verify!(db.ok);
    verify!(add_note("a", 0));
    {
        let mut s = screen();
        frames(&mut s, 2);
        call(&mut s, QueryElement::fn_start_slow);
        spin(&mut s, 100);
    } // the node cancels its handle: the statement is interrupted and nothing is delivered

    let mut cx = rdil_ui::Cx::new();
    {
        use rdil_core::PostHost;
        cx.posted().set_wake(|| {});
    }
    let called = std::rc::Rc::new(std::cell::Cell::new(false));
    let c2 = called.clone();
    qry::Elems::CountNotes::new().run_async_here(&mut cx, move |_, r| c2.set(r.success && r.scalar == Some(1)));
    let until = Instant::now() + Duration::from_millis(4000);
    while !called.get() && Instant::now() < until {
        q::pump(&mut cx);
        std::thread::sleep(Duration::from_millis(2));
    }
    verify!(called.get());
    compare!(q::in_flight(), 0);
});

rdil_test!(QryElement, delete_reports_changes_and_nothing_else, {
    let db = Db::new("e13");
    verify!(db.ok);
    verify!(add_note("a", 0) && add_note("b", 0));
    let mut s = screen();
    frames(&mut s, 2);
    call(&mut s, QueryElement::fn_drop_all);
    settle(&mut s, 3000);
    compare!(s.line(), "dropped 2");
});

//-----------------------------------------------------------------------------
// A Database the app hands over
//-----------------------------------------------------------------------------

rdil_test!(QryElement, a_query_runs_on_the_connection_the_app_handed_over, {
    let path = dir().join("plain.db").to_string_lossy().replace('\\', "/");
    wipe(&path);
    let mut db = Database::new();
    verify!(db.open(&path, Options::default()));
    verify!(qry::plainElems::migrate(&mut db).success);
    verify!(db.exec("INSERT INTO notes(title, stars, mood) VALUES ('a', 1, 1), ('b', 3, 1), ('c', 3, 0), ('d', 5, 1)"));

    {
        // Not handed over yet: NotOpen, a frame later.
        let mut s = screen();
        frames(&mut s, 2);
        call(&mut s, QueryElement::fn_count_plain);
        settle(&mut s, 3000);
        compare!(s.failed(), "NotOpen");
    }

    qry::plainElems::use_db(&db);
    {
        let mut s = screen();
        frames(&mut s, 2);
        call(&mut s, QueryElement::fn_count_plain);
        settle(&mut s, 3000);
        compare!(s.failures(), 0);
        compare!(s.total(), 2); // stars 1 or 3, mood Busy
    }
    qry::plainElems::unuse();
    db.close();
    wipe(&path);
});

rdil_test_main!();
