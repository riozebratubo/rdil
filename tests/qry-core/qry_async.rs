//! DIL's tests/qry-core/qry_async_dtest.cpp: threads and models, against qry_async.qry and
//! lib.rs's `asynch::app`.
//!
//! A `connection: per_thread` Database (the layer's connections, one for each thread,
//! opened on first use), run_async() on the database worker for both kinds of Database,
//! and `into model` (merged by a key, or replacing every row), landed on the frame thread
//! -- the test's own, which turns the loop itself (pump), so what has to happen "on the
//! frame thread" is checked against the thread the test runs on.
//!
//! Rust spellings: a per_thread block's `run()` / `run_async(done)` (no Database) are
//! `run_here()` / `run_async_here(cx, done)`; `connection()` is `with_connection(f)`.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-qry-core/qry_async

use rdil_core::PostHost;
use rdil_sql::qry::{self as q, Failure};
use rdil_sql::{Database, Options};
use rdil_test::*;
use rdil_test_qry_core::asynch::app;
use rdil_test_qry_core::asynch::qry;
use rdil_ui::Cx;
use std::cell::RefCell;
use std::rc::Rc;
use std::thread::ThreadId;
use std::time::{Duration, Instant};

fn registered() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(rdil_test_qry_core::asynch::dil_register_queries);
}

fn cx() -> Cx {
    registered();
    let mut cx = Cx::new();
    cx.posted().set_wake(|| {});
    cx
}

fn dir() -> std::path::PathBuf {
    let d = std::env::temp_dir().join("rdil-qry-async-test");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// A database file that is removed with the test.
struct TempFile {
    path: String,
}

impl TempFile {
    fn new(tag: &str) -> TempFile {
        let f = TempFile { path: dir().join(format!("{tag}.db")).to_string_lossy().replace('\\', "/") };
        f.wipe();
        f
    }
    /// A worker may still hold a connection to what is about to be deleted (on Windows the
    /// delete would fail): what release_connections() is for.
    fn wipe(&self) {
        q::release_connections(Some(&self.path));
        for s in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{s}", self.path));
        }
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        self.wipe();
    }
}

/// The layer's Database, open on a file for the length of a test.
struct StoreOpen {
    _file: TempFile,
    ok: bool,
}

impl StoreOpen {
    fn new(tag: &str) -> StoreOpen {
        registered();
        let file = TempFile::new(tag);
        for m in [&mut *app::notes_now()] {
            m.rows.clear();
            m.reset();
        }
        app::notes_cls_now().rows.clear();
        app::notes_cls_now().reset();
        let ok = qry::store::open(&file.path, Options::default()).success && qry::store::migrate_here().success;
        StoreOpen { _file: file, ok }
    }
}

impl Drop for StoreOpen {
    fn drop(&mut self) {
        qry::store::close();
    }
}

fn add(title: &str, stars: i64) -> bool {
    let mut q = qry::Store::AddNote::new();
    q.set_title(title).set_stars(stars);
    q.run_here().success
}

/// What a run_async answered, and on which thread.
struct Waited<R> {
    got: Rc<RefCell<Option<(R, ThreadId)>>>,
}

impl<R: Default + 'static> Waited<R> {
    fn new() -> Self {
        Waited { got: Rc::new(RefCell::new(None)) }
    }
    fn done(&self) -> impl FnOnce(&mut Cx, &mut R) + 'static {
        let g = self.got.clone();
        move |_, r: &mut R| *g.borrow_mut() = Some((std::mem::take(r), std::thread::current().id()))
    }
    fn called(&self) -> bool {
        self.got.borrow().is_some()
    }
    fn take(&self) -> (R, ThreadId) {
        self.got.borrow_mut().take().expect("called")
    }
    /// Turns the loop until the answer is in (DIL_TRY_VERIFY's 5 s).
    fn wait(&self, cx: &mut Cx, ms: u64) -> bool {
        let t0 = Instant::now();
        while !self.called() && t0.elapsed() < Duration::from_millis(ms) {
            q::pump(cx);
            std::thread::sleep(Duration::from_millis(2));
        }
        self.called()
    }
}

/// Turns the loop for `ms` (dil::test::wait).
fn spin(cx: &mut Cx, ms: u64) {
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_millis(ms) {
        q::pump(cx);
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn changed(m: &app::CountingModel<app::Note>) -> i32 {
    m.sets + m.inserts + m.removes + m.assigns
}

//-----------------------------------------------------------------------------
// connection: per_thread
//-----------------------------------------------------------------------------

rdil_test!(QryAsync, per_thread_run_before_open_says_so, {
    registered();
    qry::store::close();
    let r = qry::Store::CountNotes::new().run_here();
    expect!(!r.success);
    compare!(r.failure, Failure::NotOpen);
    expect!(r.message.contains("open"));
    expect!(qry::store::with_connection(|_| ()).is_err());
});

rdil_test!(QryAsync, per_thread_open_reports_a_bad_path, {
    let bad = dir().join("no/such/dir/x.db").to_string_lossy().replace('\\', "/");
    let r = qry::store::open(&bad, Options::default());
    expect!(!r.success);
    compare!(r.failure, Failure::NotOpen);
    expect!(qry::store::with_connection(|_| ()).is_err()); // and it stays not open
});

rdil_test!(QryAsync, per_thread_runs_with_no_connection_handed_in, {
    let s = StoreOpen::new("perthread1");
    verify!(s.ok);
    verify!(add("first", 1));
    verify!(add("second", 2));

    let r = qry::Store::PlainNotes::new().run_here();
    verify2!(r.success, r.summary());
    verify!(r.rows.len() == 2);
    compare!(r.rows[0].title, "first");
    compare!(r.rows[1].stars, 2);

    let n = qry::Store::CountNotes::new().run_here();
    verify2!(n.success, n.summary());
    compare!(n.scalar, Some(2));
});

rdil_test!(QryAsync, per_thread_gives_each_thread_a_connection_of_its_own, {
    let s = StoreOpen::new("perthread2");
    verify!(s.ok);
    verify!(add("visible to every thread", 0));

    let addr = || qry::store::with_connection(|c| c as *const Database as usize);
    let mine = addr();
    verify!(mine.is_ok());
    expect!(mine == addr()); // the same one every time on a thread

    let (other, seen) = std::thread::spawn(move || {
        let other = qry::store::with_connection(|c| c as *const Database as usize);
        let r = qry::Store::CountNotes::new().run_here();
        (other, if r.success { r.scalar.unwrap_or(-1) } else { -1 })
    })
    .join()
    .unwrap_or((Err(String::new()), -1));
    verify!(other.is_ok());
    expect!(other != mine);
    compare!(seen, 1); // the file is the same, the connection is not
});

rdil_test!(QryAsync, per_thread_close_and_reopen_points_every_thread_at_the_new_file, {
    let s = StoreOpen::new("perthread3");
    verify!(s.ok);
    verify!(add("in the first file", 0));

    qry::store::close();
    let c = qry::Store::CountNotes::new();
    expect!(!c.run_here().success);

    let second = TempFile::new("perthread3b");
    verify!(qry::store::open(&second.path, Options::default()).success);
    verify!(qry::store::migrate_here().success);
    let n = c.run_here();
    verify2!(n.success, n.summary());
    compare!(n.scalar, Some(0)); // a different file
    qry::store::close();
});

rdil_test!(QryAsync, per_thread_migrate_and_check_schema_use_this_threads_connection, {
    registered();
    let f = TempFile::new("perthread4");
    verify!(qry::store::open(&f.path, Options::default()).success);
    let m = qry::store::migrate_here();
    verify2!(m.success, m.summary());
    compare!(m.changes, 1);
    let again = qry::store::migrate_here();
    verify2!(again.success, again.summary());
    compare!(again.changes, 0);
    let c = qry::store::check_schema_here();
    verify2!(c.success, c.summary());
    qry::store::close();
    expect!(!qry::store::migrate_here().success);
});

rdil_test!(QryAsync, per_thread_string_keyed_registry_needs_no_connection, {
    let s = StoreOpen::new("perthread5");
    verify!(s.ok);
    verify!(add("one", 0));

    let r = q::run_per_thread("countNotes", &Vec::new());
    verify2!(r.success, r.summary());
    compare!(r.text, "1");

    // A query of an app-handed database has no connection to run on.
    let p = q::run_per_thread("plainCount", &Vec::new());
    expect!(!p.success);
    compare!(p.failure, Failure::NotOpen);
});

//-----------------------------------------------------------------------------
// run_async
//-----------------------------------------------------------------------------

rdil_test!(QryAsync, run_async_answers_on_the_frame_thread_not_before, {
    let s = StoreOpen::new("async1");
    verify!(s.ok);
    let mut cx = cx();
    for t in ["a", "b", "c"] {
        verify!(add(t, 0));
    }

    let w = Waited::new();
    let h = qry::Store::PlainNotes::new().run_async_here(&mut cx, w.done());
    expect!(h.valid());
    expect!(h.active());
    compare!(q::in_flight(), 1);

    // Nothing is called until the loop is turned, whatever the worker has done.
    std::thread::sleep(Duration::from_millis(150));
    expect!(!w.called());

    verify!(w.wait(&mut cx, 5000));
    let (r, on) = w.take();
    expect!(on == std::thread::current().id());
    verify2!(r.success, r.summary());
    verify!(r.rows.len() == 3);
    compare!(r.rows[2].title, "c");
    expect!(!h.active());
    compare!(q::in_flight(), 0);
});

rdil_test!(QryAsync, run_async_before_open_is_delivered_as_a_failure, {
    let mut cx = cx();
    qry::store::close();
    let w = Waited::new();
    qry::Store::CountNotes::new().run_async_here(&mut cx, w.done());
    verify!(w.wait(&mut cx, 5000));
    let (r, _) = w.take();
    expect!(!r.success);
    compare!(r.failure, Failure::NotOpen);
    expect2!(r.message.contains("not open"), r.message);
    compare!(q::in_flight(), 0);
});

rdil_test!(QryAsync, queries_on_one_file_run_in_the_order_they_were_asked_for, {
    let s = StoreOpen::new("async2");
    verify!(s.ok);
    let mut cx = cx();
    for i in 0..20 {
        let mut q = qry::Store::AddNote::new();
        q.set_title(format!("t{i}"));
        q.run_async_here(&mut cx, |_, _| {});
    }
    // Asked for after the twenty: it has to see all of them.
    let w = Waited::new();
    qry::Store::PlainNotes::new().run_async_here(&mut cx, w.done());
    verify!(w.wait(&mut cx, 5000));
    let (r, _) = w.take();
    verify2!(r.success, r.summary());
    verify!(r.rows.len() == 20);
    for i in 0..20 {
        compare!(r.rows[i].title, format!("t{i}"));
    }
});

rdil_test!(QryAsync, run_async_writes_through_the_workers_own_connection, {
    let s = StoreOpen::new("async3");
    verify!(s.ok);
    let mut cx = cx();
    let w = Waited::new();
    let mut q = qry::Store::AddNote::new();
    q.set_title("from the worker").set_stars(4);
    q.run_async_here(&mut cx, w.done());
    verify!(w.wait(&mut cx, 5000));
    let (r, _) = w.take();
    verify2!(r.success, r.summary());
    compare!(r.changes, 1);
    expect!(r.last_rowid != 0);

    // ...and this thread's own connection sees it: it was committed.
    let mut by = qry::Store::NoteById::new();
    by.set_id(r.last_rowid);
    let n = by.run_here();
    verify2!(n.success, n.summary());
    compare!(n.row.map(|x| x.title).unwrap_or_default(), "from the worker");
});

rdil_test!(QryAsync, a_failure_is_delivered_like_an_answer, {
    let s = StoreOpen::new("async4");
    verify!(s.ok);
    let mut cx = cx();
    let w = Waited::new();
    let mut q = qry::Store::NotesWithStars::new();
    q.set_stars(-1);
    q.run_async_here(&mut cx, w.done());
    verify!(w.wait(&mut cx, 5000));
    let (r, _) = w.take();
    expect!(!r.success);
    compare!(r.failure, Failure::Require);
    expect!(r.message.contains("stars cannot be negative"));
});

rdil_test!(QryAsync, a_row_a_generated_write_takes_is_moved_to_the_worker, {
    let s = StoreOpen::new("async5");
    verify!(s.ok);
    let mut cx = cx();

    // DIL copies the caller's row; Rust moves it (a clone if the caller keeps it): the
    // caller's row is never written to from the worker.
    let note = app::Note { title: "copied".into(), stars: 7, ..Default::default() };
    let w = Waited::new();
    qry::Store::AddNoteRow::new().run_async_here(&mut cx, note.clone(), w.done());
    verify!(w.wait(&mut cx, 5000));
    let (r, _) = w.take();
    verify2!(r.success, r.summary());
    expect!(r.last_rowid != 0);
    compare!(note.id, 0);

    let many: Vec<app::Note> = ["x", "y", "z"].iter().map(|t| app::Note { title: t.to_string(), ..Default::default() }).collect();
    let b = Waited::new();
    qry::Store::AddNoteRows::new().run_async_here(&mut cx, many.clone(), b.done());
    verify!(b.wait(&mut cx, 5000));
    let (r, _) = b.take();
    verify2!(r.success, r.summary());
    compare!(r.changes, 3);
    compare!(many[0].id, 0);

    compare!(qry::Store::CountNotes::new().run_here().scalar, Some(4));
});

rdil_test!(QryAsync, an_idle_worker_lets_go_and_the_next_query_starts_another, {
    let s = StoreOpen::new("async6");
    verify!(s.ok);
    let mut cx = cx();
    verify!(add("a", 0));

    q::set_worker_idle_ms(30);
    for _ in 0..3 {
        let w = Waited::new();
        qry::Store::CountNotes::new().run_async_here(&mut cx, w.done());
        verify!(w.wait(&mut cx, 5000));
        let (r, _) = w.take();
        verify2!(r.success, r.summary());
        compare!(r.scalar, Some(1));
        spin(&mut cx, 150); // long enough for the thread to end
    }
    q::set_worker_idle_ms(5000);
});

//-----------------------------------------------------------------------------
// cancel
//-----------------------------------------------------------------------------

rdil_test!(QryAsync, cancel_drops_the_answer_and_interrupts_a_running_statement, {
    let s = StoreOpen::new("cancel1");
    verify!(s.ok);
    let mut cx = cx();

    let slow = Waited::new();
    let mut q = qry::Store::Slow::new();
    q.set_n(2_000_000_000); // minutes, if nothing stops it
    let h = q.run_async_here(&mut cx, slow.done());
    spin(&mut cx, 100); // it is running by now
    expect!(h.active());
    h.cancel();
    expect!(!h.active());
    compare!(q::in_flight(), 0);
    h.cancel(); // idempotent

    // The worker is free again: it was interrupted, not left to finish.
    let next = Waited::new();
    qry::Store::CountNotes::new().run_async_here(&mut cx, next.done());
    verify!(next.wait(&mut cx, 4000));
    let (r, _) = next.take();
    verify2!(r.success, r.summary());
    expect!(!slow.called());
});

rdil_test!(QryAsync, cancel_of_a_job_still_waiting_in_the_queue_means_it_never_runs, {
    let s = StoreOpen::new("cancel2");
    verify!(s.ok);
    let mut cx = cx();

    let slow = Waited::new();
    let mut blocker = qry::Store::Slow::new();
    blocker.set_n(2_000_000_000);
    let running = blocker.run_async_here(&mut cx, slow.done());
    spin(&mut cx, 60);

    let queued = Waited::new();
    let mut add_one = qry::Store::AddNote::new();
    add_one.set_title("never written");
    let waiting = add_one.run_async_here(&mut cx, queued.done());
    compare!(q::in_flight(), 2);

    waiting.cancel();
    compare!(q::in_flight(), 1);
    running.cancel();
    compare!(q::in_flight(), 0);

    let after = Waited::new();
    qry::Store::CountNotes::new().run_async_here(&mut cx, after.done());
    verify!(after.wait(&mut cx, 4000));
    let (r, _) = after.take();
    verify2!(r.success, r.summary());
    compare!(r.scalar, Some(0)); // the insert never ran
    expect!(!queued.called());
    expect!(!slow.called());
});

rdil_test!(QryAsync, cancel_after_the_worker_finished_still_drops_the_answer, {
    let s = StoreOpen::new("cancel3");
    verify!(s.ok);
    let mut cx = cx();
    let w = Waited::new();
    let h = qry::Store::CountNotes::new().run_async_here(&mut cx, w.done());
    std::thread::sleep(Duration::from_millis(200)); // finished, and waiting for a frame
    h.cancel();
    spin(&mut cx, 100);
    expect!(!w.called());
    compare!(q::in_flight(), 0);
});

rdil_test!(QryAsync, an_empty_handle_is_inert, {
    let h = q::Handle::default();
    expect!(!h.valid());
    expect!(!h.active());
    h.cancel();
});

//-----------------------------------------------------------------------------
// into model
//-----------------------------------------------------------------------------

rdil_test!(QryAsync, into_model_merges_by_key_and_keeps_the_rows_that_are_still_there, {
    let s = StoreOpen::new("model1");
    verify!(s.ok);
    let mut cx = cx();
    verify!(add("a", 1) && add("b", 2) && add("c", 3));

    let q = qry::Store::AllNotes::new();
    let w = Waited::new();
    q.run_async_here(&mut cx, w.done());
    verify!(w.wait(&mut cx, 5000));
    let (r, _) = w.take();
    verify2!(r.success, r.summary());
    expect!(r.rows.is_empty()); // they went into the model
    compare!(r.row_count, 3);
    expect!(r.elapsed_us >= 0);
    {
        let m = app::notes_now();
        verify!(m.rows.len() == 3);
        compare!(m.inserts, 3); // an empty model: every row is new
        compare!(m.assigns, 0);
        compare!(m.rows[1].title, "b");
    }

    // One more, and the answer again: the rows that are there are kept (set in place),
    // the new one inserted -- nothing replaced wholesale.
    verify!(add("d", 4));
    app::notes_now().reset();
    let w2 = Waited::new();
    q.run_async_here(&mut cx, w2.done());
    verify!(w2.wait(&mut cx, 5000));
    verify2!(w2.take().0.success, "second");
    {
        let m = app::notes_now();
        verify!(m.rows.len() == 4);
        compare!(m.inserts, 1);
        compare!(m.sets, 3);
        compare!(m.removes, 0);
        compare!(m.assigns, 0);
    }

    // A row that is gone from the answer is removed.
    verify!(qry::store::with_connection(|c| c.exec("DELETE FROM notes WHERE title = 'b'")) == Ok(true));
    app::notes_now().reset();
    let w3 = Waited::new();
    q.run_async_here(&mut cx, w3.done());
    verify!(w3.wait(&mut cx, 5000));
    let m = app::notes_now();
    verify!(m.rows.len() == 3);
    compare!(m.removes, 1);
    compare!(m.rows[1].title, "c");
});

rdil_test!(QryAsync, into_model_without_a_key_replaces_every_row, {
    let s = StoreOpen::new("model2");
    verify!(s.ok);
    let mut cx = cx();
    verify!(add("a", 0) && add("b", 0));

    let w = Waited::new();
    qry::Store::ReplaceNotes::new().run_async_here(&mut cx, w.done());
    verify!(w.wait(&mut cx, 5000));
    verify2!(w.take().0.success, "replace");
    let m = app::notes_now();
    verify!(m.rows.len() == 2);
    compare!(m.assigns, 1);
    compare!(m.sets, 0);
    compare!(m.inserts, 0);
});

rdil_test!(QryAsync, into_model_reads_the_key_of_another_row_type, {
    let s = StoreOpen::new("model3");
    verify!(s.ok);
    let mut cx = cx();
    verify!(add("a", 0) && add("b", 0));

    let q = qry::Store::AllNotesCls::new();
    verify2!(q.run_here(&mut cx).success, "first");
    compare!(app::notes_cls_now().inserts, 2);
    app::notes_cls_now().reset();
    verify2!(q.run_here(&mut cx).success, "second");
    compare!(app::notes_cls_now().sets, 2); // matched by id -- nothing inserted
    compare!(app::notes_cls_now().inserts, 0);
});

rdil_test!(QryAsync, a_blocking_run_lands_the_rows_at_once_and_leaves_the_result_empty, {
    let s = StoreOpen::new("model4");
    verify!(s.ok);
    let mut cx = cx();
    verify!(add("a", 0) && add("b", 0));

    let q = qry::Store::AllNotes::new();
    let r = q.run_here(&mut cx);
    verify2!(r.success, r.summary());
    expect!(r.rows.is_empty());
    compare!(r.row_count, 2);
    verify!(app::notes_now().rows.len() == 2);

    // run_raw() reads without landing: the rows come back in the Result.
    app::notes_now().rows.clear();
    app::notes_now().reset();
    let raw = qry::store::with_connection(|c| q.run_raw(c));
    let Ok(raw) = raw else { fail!("a connection") };
    verify2!(raw.success, raw.summary());
    verify!(raw.rows.len() == 2);
    expect!(app::notes_now().rows.is_empty());
});

rdil_test!(QryAsync, a_failure_leaves_the_model_as_it_was, {
    let s = StoreOpen::new("model5");
    verify!(s.ok);
    let mut cx = cx();
    verify!(add("a", 1) && add("b", 2));

    let mut q = qry::Store::NotesWithStars::new();
    q.set_stars(0);
    verify2!(q.run_here(&mut cx).success, "seed the model");
    verify!(app::notes_now().rows.len() == 2);
    app::notes_now().reset();

    q.set_stars(-5); // `require` fails before anything is read
    expect!(!q.run_here(&mut cx).success);
    verify!(app::notes_now().rows.len() == 2);
    compare!(changed(&app::notes_now()), 0);

    let w = Waited::new();
    q.run_async_here(&mut cx, w.done());
    verify!(w.wait(&mut cx, 5000));
    expect!(!w.take().0.success);
    verify!(app::notes_now().rows.len() == 2);
    compare!(changed(&app::notes_now()), 0);
});

rdil_test!(QryAsync, a_cancelled_query_does_not_touch_the_model, {
    let s = StoreOpen::new("model6");
    verify!(s.ok);
    let mut cx = cx();
    verify!(add("a", 0));

    let h = qry::Store::AllNotes::new().run_async_here(&mut cx, |_, _| {});
    std::thread::sleep(Duration::from_millis(150)); // read, waiting for a frame
    h.cancel();
    spin(&mut cx, 100);
    expect!(app::notes_now().rows.is_empty());
    compare!(app::notes_now().inserts, 0);
});

//-----------------------------------------------------------------------------
// an app-handed database
//-----------------------------------------------------------------------------

rdil_test!(QryAsync, app_handed_run_async_opens_the_workers_own_connection_to_the_same_file, {
    let mut cx = cx();
    let f = TempFile::new("plain1");
    let mut db = Database::new();
    verify!(db.open(&f.path, Options::default()));
    verify2!(qry::plain::migrate(&mut db).success, "migrate");
    for t in ["one", "two"] {
        let mut add = qry::Plain::PlainAdd::new();
        add.set_title(t);
        verify2!(add.run(&mut db).success, "add");
    }
    app::notes_now().rows.clear();
    app::notes_now().reset();

    let w = Waited::new();
    qry::Plain::PlainAll::new().run_async(&mut cx, &db, w.done());
    verify!(w.wait(&mut cx, 5000));
    let (r, on) = w.take();
    verify2!(r.success, r.summary());
    verify!(app::notes_now().rows.len() == 2); // into model, on the frame thread
    expect!(on == std::thread::current().id());

    // A write from the worker is there for the app's own connection.
    let wa = Waited::new();
    let mut add = qry::Plain::PlainAdd::new();
    add.set_title("from the worker");
    add.run_async(&mut cx, &db, wa.done());
    verify!(wa.wait(&mut cx, 5000));
    verify2!(wa.take().0.success, "worker add");
    compare!(qry::Plain::PlainCount::new().run(&mut db).scalar, Some(3));
});

rdil_test!(QryAsync, app_handed_run_async_on_an_in_memory_database_fails_clearly, {
    let mut cx = cx();
    let mut db = Database::new();
    verify!(db.open(":memory:", Options { wal: false, ..Default::default() }));
    verify2!(qry::plain::migrate(&mut db).success, "migrate");

    let w = Waited::new();
    qry::Plain::PlainCount::new().run_async(&mut cx, &db, w.done());
    verify!(w.wait(&mut cx, 5000));
    let (r, _) = w.take();
    expect!(!r.success);
    compare!(r.failure, Failure::NotOpen);
    expect2!(r.message.contains("in-memory"), r.message);
    compare!(q::in_flight(), 0);
});

rdil_test!(QryAsync, release_connections_lets_a_file_be_replaced_while_the_worker_is_idle, {
    let mut cx = cx();
    let f = TempFile::new("plain3");
    {
        let mut db = Database::new();
        verify!(db.open(&f.path, Options::default()));
        verify2!(qry::plain::migrate(&mut db).success, "migrate");
        let w = Waited::new();
        qry::Plain::PlainCount::new().run_async(&mut cx, &db, w.done());
        verify!(w.wait(&mut cx, 5000));
        verify2!(w.take().0.success, "count");
    } // the app's connection is closed; the worker's is not, until told

    q::release_connections(Some(&f.path));
    verify2!(std::fs::remove_file(&f.path).is_ok(), "the file is free"); // fails on Windows while a connection holds it
    let _ = std::fs::remove_file(format!("{}-wal", f.path));
    let _ = std::fs::remove_file(format!("{}-shm", f.path));

    // A new file at the same path is opened afresh by the next query.
    let mut db2 = Database::new();
    verify!(db2.open(&f.path, Options::default()));
    verify2!(qry::plain::migrate(&mut db2).success, "migrate");
    let mut add = qry::Plain::PlainAdd::new();
    add.set_title("new file");
    verify2!(add.run(&mut db2).success, "add");
    let w2 = Waited::new();
    qry::Plain::PlainCount::new().run_async(&mut cx, &db2, w2.done());
    verify!(w2.wait(&mut cx, 5000));
    let (r, _) = w2.take();
    verify2!(r.success, r.summary());
    compare!(r.scalar, Some(1));
});

rdil_test!(QryAsync, the_apps_connection_is_never_used_on_another_thread, {
    let mut cx = cx();
    let f = TempFile::new("plain2");
    let mut db = Database::new();
    verify!(db.open(&f.path, Options::default()));
    verify2!(qry::plain::migrate(&mut db).success, "migrate");

    // The app holds a transaction open on its connection while the worker runs: the
    // worker's connection reads the committed state.
    verify!(db.begin());
    let mut add = qry::Plain::PlainAdd::new();
    add.set_title("uncommitted");
    verify2!(add.run(&mut db).success, "add");

    let w = Waited::new();
    qry::Plain::PlainCount::new().run_async(&mut cx, &db, w.done());
    verify!(w.wait(&mut cx, 5000));
    let (r, _) = w.take();
    verify2!(r.success, r.summary());
    compare!(r.scalar, Some(0));
    verify!(db.commit());
});

rdil_test_main!();
