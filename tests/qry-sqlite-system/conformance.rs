// DIL's tests/qry-sqlite-system/sqlsys_conformance_dtest.cpp: rdil-sql's own
// promises, the same on either engine. Included by this crate's desktop test (the bundled
// 3.51, or 3.22.0 with the feature `e322`) and by tests/android-device (the phone's own
// SQLite through JNI, rdil-sql's `system`): a check only one of them can pass is a
// difference between the backends, which is what this is here to find. What the engines
// may differ in -- the version, Android's auto_vacuum default -- is not asked.
//
// Files go into $SQLSYS_DIR (the device app points it at its files dir), else the temp
// folder.

use rdil_sql::{code, Database, Options, Statement, Transaction, Type};
use rdil_test::*;

fn dir() -> String {
    match std::env::var("SQLSYS_DIR") {
        Ok(d) if !d.is_empty() => d,
        // the app's files dir (the device app's temp folder is not its own)
        #[cfg(target_os = "android")]
        _ if rdil_sys::android::glue::activity().is_some() => rdil_sys::android::glue::activity().map(|a| a.internal.clone()).unwrap_or_default(),
        _ => {
            let d = std::env::temp_dir().join("rdil-sqlsys");
            let _ = std::fs::create_dir_all(&d);
            d.to_string_lossy().replace('\\', "/")
        }
    }
}

fn fresh(name: &str) -> String {
    let p = format!("{}/{name}", dir());
    for s in ["", "-wal", "-shm", "-journal"] {
        let _ = std::fs::remove_file(format!("{p}{s}"));
    }
    p
}

fn set_env(name: &str, value: &str) {
    // SAFETY: the suite runs its tests one at a time, on one thread; nothing else reads the
    // environment meanwhile.
    unsafe { std::env::set_var(name, value) };
}

fn scalar(db: &mut Database, sql: &str) -> i64 {
    let mut st = db.prepare(sql);
    if !st.ok() || !st.step() { -999 } else { st.int64(0) }
}

fn text_of(db: &mut Database, sql: &str) -> String {
    let mut st = db.prepare(sql);
    if !st.ok() || !st.step() { "<none>".into() } else { st.string(0) }
}

fn open_file(db: &mut Database, name: &str) -> bool {
    db.open(&fresh(name), Options::default())
}

fn memory() -> Database {
    let mut db = Database::new();
    db.open(":memory:", Options::default());
    db
}

rdil_test!(SqlSys, opens_a_file_with_the_options_it_was_given, {
    let mut db = Database::new();
    verify2!(open_file(&mut db, "sqlsys_open.db"), db.error().to_string());
    compare!(text_of(&mut db, "PRAGMA journal_mode"), "wal");
    compare!(scalar(&mut db, "PRAGMA synchronous"), 1);
    compare!(scalar(&mut db, "PRAGMA foreign_keys"), 1);
    compare!(scalar(&mut db, "PRAGMA busy_timeout"), 5000);
    // Android would write its own table into the file without NO_LOCALIZED_COLLATORS.
    verify!(db.exec("CREATE TABLE t(a)"));
    compare!(scalar(&mut db, "SELECT count(*) FROM sqlite_master WHERE name = 'android_metadata'"), 0);
    expect!(rdil_sql::version().len() >= 5);
});

// A Database is one connection, on a file in WAL mode too.
rdil_test!(SqlSys, a_file_in_wal_mode_is_still_one_connection, {
    let mut db = Database::new();
    verify!(open_file(&mut db, "sqlsys_one.db"));
    compare!(text_of(&mut db, "PRAGMA journal_mode"), "wal");
    verify!(db.exec("CREATE TABLE t(id INTEGER PRIMARY KEY, a); CREATE TEMP TABLE scratch(x)"));
    verify!(db.exec("INSERT INTO scratch VALUES (1), (2)"));
    compare!(scalar(&mut db, "SELECT count(*) FROM scratch"), 2);
    verify!(db.exec("PRAGMA foreign_keys=OFF"));
    compare!(scalar(&mut db, "PRAGMA foreign_keys"), 0);
    verify!(db.exec("PRAGMA foreign_keys=ON"));
    verify!(db.exec("INSERT INTO t(a) VALUES (1), (2), (3)"));
    compare!(db.changes(), 3);
    compare!(db.last_insert_rowid(), 3);
    let mut up = db.prepare("UPDATE t SET a = a + 1 WHERE id = ?1");
    verify!(up.bind_int(1, 2) && up.exec());
    compare!(db.changes(), 1);
    compare!(scalar(&mut db, "SELECT changes()"), 1);
});

rdil_test!(SqlSys, a_file_that_cannot_be_opened_says_so, {
    let mut db = Database::new();
    expect!(!db.open(&format!("{}/no/such/dir/x.db", dir()), Options::default()));
    compare!(db.error_code(), code::CANTOPEN);
    expect!(!db.error().is_empty());
});

rdil_test!(SqlSys, read_only_refuses_a_write, {
    let p = fresh("sqlsys_ro.db");
    {
        let mut w = Database::new();
        verify!(w.open(&p, Options::default()));
        verify!(w.exec("CREATE TABLE t(a); INSERT INTO t VALUES (1)"));
    }
    let mut db = Database::new();
    verify2!(db.open(&p, Options { read_only: true, ..Default::default() }), db.error().to_string());
    compare!(scalar(&mut db, "SELECT count(*) FROM t"), 1);
    expect!(!db.exec("INSERT INTO t VALUES (2)"));
    compare!(db.error_code(), code::READONLY);
});

rdil_test!(SqlSys, exec_runs_every_statement_in_the_text, {
    let mut db = memory();
    verify2!(
        db.exec(
            "CREATE TABLE t(id INTEGER PRIMARY KEY, s TEXT);\
             CREATE TABLE log(id INTEGER);\
             -- a comment; with a semicolon\n\
             CREATE TRIGGER tr AFTER INSERT ON t BEGIN \
               INSERT INTO log VALUES (new.id); \
               UPDATE t SET s = s || '!' WHERE id = new.id; \
             END;\
             INSERT INTO t(s) VALUES ('a;b');\
             /* and; another */ INSERT INTO t(s) VALUES ('c');"
        ),
        db.error().to_string()
    );
    compare!(scalar(&mut db, "SELECT count(*) FROM log"), 2);
    compare!(text_of(&mut db, "SELECT s FROM t WHERE id = 1"), "a;b!");
    // A failure part way stops there, and says which.
    expect!(!db.exec("INSERT INTO t(s) VALUES ('d'); INSERT INTO nope VALUES (1); INSERT INTO t(s) VALUES ('e')"));
    expect!(db.error().contains("no such table"));
    compare!(scalar(&mut db, "SELECT count(*) FROM t"), 3);
});

// Review 2026-11-02i: the system engine's statement scanner ended a trigger at a CASE's
// "END;", and took a table named `trigger` for CREATE TRIGGER.
rdil_test!(SqlSys, exec_keeps_a_trigger_whole_past_a_case_end, {
    let mut db = memory();
    verify2!(
        db.exec(
            "CREATE TABLE t(a INTEGER, b TEXT);\
             CREATE TEMP TRIGGER guard BEFORE INSERT ON t BEGIN \
               SELECT CASE WHEN new.a < 0 THEN RAISE(ABORT, 'negative') END; \
               SELECT CASE new.a WHEN 13 THEN RAISE(ABORT, 'unlucky') ELSE 0 END; \
             END;\
             INSERT INTO t VALUES (1, 'x');"
        ),
        db.error().to_string()
    );
    compare!(scalar(&mut db, "SELECT count(*) FROM t"), 1);
    expect!(!db.exec("INSERT INTO t VALUES (-1, 'y')"));
    expect!(db.error().contains("negative"));
    expect!(!db.exec("INSERT INTO t VALUES (13, 'z')"));
    expect!(db.error().contains("unlucky"));
    verify2!(db.exec("CREATE TABLE trigger(x); INSERT INTO trigger VALUES (7); INSERT INTO trigger VALUES (8);"), db.error().to_string());
    compare!(scalar(&mut db, "SELECT sum(x) FROM trigger"), 15);
});

rdil_test!(SqlSys, prepare_says_what_is_wrong, {
    let mut db = memory();
    let bad = db.prepare("SELEC 1");
    expect!(!bad.ok());
    expect2!(bad.error().contains("syntax error"), bad.error().to_string());
    compare!(bad.error_code(), code::ERROR);
    compare!(db.error_code(), code::ERROR);

    let missing = db.prepare("SELECT * FROM missing");
    expect!(!missing.ok());
    expect!(missing.error().contains("no such table"));

    let mut empty = db.prepare("  -- nothing\n");
    expect!(!empty.ok());
    compare!(empty.error_code(), code::MISUSE);
    expect!(!empty.step());
});

rdil_test!(SqlSys, parameters_are_numbered_as_sqlite_numbers_them, {
    let mut db = memory();
    let mut st = db.prepare("SELECT ?, ?5, :a, @b, :a, ?");
    verify2!(st.ok(), st.error().to_string());
    compare!(st.parameter_count(), 8);
    compare!(st.index_of(":a"), 6);
    compare!(st.index_of("@b"), 7);
    compare!(st.index_of(":zz"), 0);
    verify!(st.bind_int(1, 10));
    verify!(st.bind_int(5, 50));
    verify!(st.bind_text_named(":a", "A"));
    verify!(st.bind_real_named("@b", 2.5));
    verify!(st.bind_int(8, 80));
    expect!(!st.bind_int(9, 1));
    compare!(st.error_code(), code::RANGE);
    verify!(st.step());
    compare!(st.int64(0), 10);
    compare!(st.int64(1), 50);
    compare!(st.string(2), "A");
    compare!(st.real(3), 2.5);
    compare!(st.string(4), "A");
    compare!(st.int64(5), 80);
});

rdil_test!(SqlSys, values_come_back_as_they_went_in, {
    let mut db = memory();
    verify!(db.exec("CREATE TABLE v(k INTEGER PRIMARY KEY, x)"));
    let mut put = db.prepare("INSERT INTO v(k, x) VALUES (?1, ?2)");
    let (big, small) = (i64::MAX, i64::MIN);
    let nul_text = "a\0b";
    let bytes = [0u8, 1, 255, 0];
    let emoji = "h\u{e9}llo \u{1F600}";
    let row = |put: &mut Statement, k: i64, f: &dyn Fn(&mut Statement) -> bool| put.bind_int(1, k) && f(put) && put.exec() && put.reset();
    verify!(row(&mut put, 1, &|p| p.bind_int(2, big)));
    verify!(row(&mut put, 2, &|p| p.bind_int(2, small)));
    verify!(row(&mut put, 3, &|p| p.bind_real(2, 1.0)));
    verify!(row(&mut put, 4, &|p| p.bind_text(2, emoji)));
    verify!(row(&mut put, 5, &|p| p.bind_text(2, nul_text)));
    verify!(row(&mut put, 6, &|p| p.bind_blob(2, &bytes)));
    verify!(row(&mut put, 7, &|p| p.bind_blob(2, &[])));
    verify!(row(&mut put, 8, &|p| p.bind_null(2)));
    verify!(row(&mut put, 9, &|p| p.bind_text(2, "")));
    verify!(row(&mut put, 10, &|p| p.bind_text(2, "12abc")));

    let mut get = db.prepare("SELECT x, typeof(x) FROM v ORDER BY k");
    verify!(get.step());
    compare!(get.column_type(0), Type::Integer);
    compare!(get.int64(0), big);
    verify!(get.step());
    compare!(get.int64(0), small);
    verify!(get.step());
    compare!(get.column_type(0), Type::Real);
    compare!(get.real(0), 1.0);
    compare!(get.string(0), "1.0"); // as SQLite writes a real as text
    verify!(get.step());
    compare!(get.column_type(0), Type::Text);
    compare!(get.string(0), emoji);
    verify!(get.step());
    compare!(get.text_bytes(0).len(), 3);
    compare!(get.string(0), nul_text);
    verify!(get.step());
    compare!(get.column_type(0), Type::Blob);
    compare!(get.blob(0), bytes.to_vec());
    verify!(get.step());
    compare!(get.column_type(0), Type::Blob); // a zero-length blob, not NULL
    compare!(get.blob(0).len(), 0);
    verify!(get.step());
    compare!(get.column_type(0), Type::Null);
    expect!(get.is_null(0));
    verify!(get.step());
    compare!(get.column_type(0), Type::Text);
    compare!(get.string(0), "");
    verify!(get.step());
    compare!(get.int64(0), 12); // text read as a number: its leading digits
    compare!(get.string(1), "text");
    expect!(!get.step());
    expect!(!get.failed());

    compare!(text_of(&mut db, "SELECT 42"), "42");
    compare!(text_of(&mut db, "SELECT 2.5"), "2.5");
});

rdil_test!(SqlSys, columns_are_known_before_the_first_step, {
    let mut db = memory();
    let mut st = db.prepare("SELECT 1 AS one, 'x' AS two");
    compare!(st.column_count(), 2);
    compare!(st.column_name(0), "one");
    compare!(st.column_name(1), "two");
    verify!(st.step());
    compare!(st.column_count(), 2);
    let w = db.prepare("CREATE TABLE z(a)");
    compare!(w.column_count(), 0);
});

rdil_test!(SqlSys, stepping_on_after_the_end_starts_over, {
    let mut db = memory();
    verify!(db.exec("CREATE TABLE t(a); INSERT INTO t VALUES (1), (2), (3)"));
    let mut st = db.prepare("SELECT a FROM t ORDER BY a");
    verify!(st.step() && st.step() && st.step());
    compare!(st.int64(0), 3);
    expect!(!st.step());
    expect!(!st.failed());
    verify!(st.step());
    compare!(st.int64(0), 1);
    verify!(st.step());
    verify!(st.reset());
    verify!(st.step());
    compare!(st.int64(0), 1);
});

rdil_test!(SqlSys, a_long_result_comes_through_whole, {
    let mut db = memory();
    verify!(db.exec("CREATE TABLE t(i INTEGER, s TEXT)"));
    verify!(db.exec("WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c WHERE x < 20000) INSERT INTO t SELECT x, printf('row %08d and some padding to make it longer', x) FROM c"));
    let mut st = db.prepare("SELECT i, s FROM t ORDER BY i");
    let (mut n, mut sum, mut in_order) = (0i64, 0i64, true);
    while st.step() {
        n += 1;
        sum += st.int64(0);
        in_order = in_order && st.int64(0) == n;
        if n == 12345 {
            compare!(st.string(1), "row 00012345 and some padding to make it longer");
        }
    }
    expect!(!st.failed());
    compare!(n, 20000);
    compare!(sum, 20000 * 20001 / 2);
    expect!(in_order);
});

rdil_test!(SqlSys, a_row_bigger_than_any_buffer_comes_through, {
    let mut db = memory();
    verify!(db.exec("CREATE TABLE b(k INTEGER, v BLOB)"));
    // 1.5 MB: more than the transfer buffer; 3 MB: more than a 2 MB cursor window.
    verify!(db.exec("INSERT INTO b VALUES (1, randomblob(1536 * 1024)), (2, zeroblob(3 * 1024 * 1024)), (3, x'01020304')"));
    let mut st = db.prepare("SELECT k, v FROM b ORDER BY k");
    verify2!(st.step(), st.error().to_string());
    compare!(st.blob(1).len(), 1536 * 1024);
    verify2!(st.step(), st.error().to_string());
    compare!(st.blob(1).len(), 3 * 1024 * 1024);
    verify2!(st.step(), st.error().to_string());
    compare!(st.blob(1).len(), 4);
    expect!(!st.step());
    expect!(!st.failed());
    // ...and the connection reads on after it.
    compare!(scalar(&mut db, "SELECT count(*) FROM b"), 3);
});

rdil_test!(SqlSys, two_statements_read_side_by_side, {
    let mut db = memory();
    verify!(db.exec(
        "CREATE TABLE a(x); CREATE TABLE b(y);\
         WITH RECURSIVE c(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM c WHERE n < 5000) INSERT INTO a SELECT n FROM c;\
         WITH RECURSIVE c(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM c WHERE n < 5000) INSERT INTO b SELECT n * 10 FROM c"
    ));
    let mut s1 = db.prepare("SELECT x FROM a ORDER BY x");
    let mut s2 = db.prepare("SELECT y FROM b ORDER BY y");
    let (mut n, mut ok) = (0i64, true);
    while s1.step() && s2.step() {
        n += 1;
        ok = ok && s1.int64(0) == n && s2.int64(0) == n * 10;
    }
    expect!(ok);
    compare!(n, 5000);
});

rdil_test!(SqlSys, changes_rowid_and_totals_are_the_connections, {
    let mut db = memory();
    verify!(db.exec("CREATE TABLE t(id INTEGER PRIMARY KEY, a)"));
    let t0 = db.total_changes();
    verify!(db.exec("INSERT INTO t(a) VALUES (1)"));
    compare!(db.changes(), 1);
    compare!(db.last_insert_rowid(), 1);
    verify!(db.exec("INSERT INTO t(a) VALUES (2), (3), (4)"));
    compare!(db.changes(), 3);
    compare!(db.last_insert_rowid(), 4);
    verify!(db.exec("UPDATE t SET a = a + 1 WHERE id > 1"));
    compare!(db.changes(), 3);
    compare!(db.last_insert_rowid(), 4); // an UPDATE leaves it
    verify!(db.exec("CREATE TABLE u(b)"));
    compare!(db.changes(), 3); // so does DDL
    compare!(db.total_changes() - t0, 7);

    db.forget_last_insert_rowid();
    compare!(db.last_insert_rowid(), 0);
    verify!(db.exec("INSERT INTO t(a) SELECT 1 WHERE 0")); // inserts nothing
    compare!(db.last_insert_rowid(), 0);
    verify!(db.exec("INSERT INTO t(a) VALUES (9)"));
    compare!(db.last_insert_rowid(), 5);

    let mut st = db.prepare("INSERT INTO t(a) VALUES (?)");
    verify!(st.bind_int(1, 10) && st.exec());
    compare!(db.last_insert_rowid(), 6);
    compare!(db.changes(), 1);
});

rdil_test!(SqlSys, transactions_nest_and_roll_back_inner_ones, {
    let mut db = Database::new();
    verify!(open_file(&mut db, "sqlsys_tx.db"));
    verify!(db.exec("CREATE TABLE t(a)"));
    expect!(!db.in_transaction());
    verify!(db.begin());
    expect!(db.in_transaction());
    verify!(db.exec("INSERT INTO t VALUES (1)"));
    verify!(db.begin());
    verify!(db.exec("INSERT INTO t VALUES (2)"));
    verify!(db.rollback());
    expect!(db.in_transaction());
    verify!(db.exec("INSERT INTO t VALUES (3)"));
    verify!(db.commit());
    expect!(!db.in_transaction());
    compare!(scalar(&mut db, "SELECT group_concat(a) FROM t"), 1); // "1,3" read as a number
    compare!(text_of(&mut db, "SELECT group_concat(a) FROM t"), "1,3");
    {
        let mut t = Transaction::new(&mut db);
        verify!(t.ok());
        verify!(t.db().exec("INSERT INTO t VALUES (4)"));
    } // never committed
    compare!(scalar(&mut db, "SELECT count(*) FROM t"), 2);
    {
        let mut t = Transaction::new(&mut db);
        verify!(t.db().exec("INSERT INTO t VALUES (5)"));
        verify!(t.commit());
    }
    compare!(scalar(&mut db, "SELECT count(*) FROM t"), 3);
    verify!(db.begin());
    verify!(db.set_user_version(7));
    verify!(db.commit());
    compare!(db.user_version(), 7);
});

rdil_test!(SqlSys, a_broken_constraint_is_code_19, {
    let mut db = memory();
    verify!(db.exec("CREATE TABLE p(id INTEGER PRIMARY KEY, name TEXT UNIQUE); CREATE TABLE c(pid INTEGER REFERENCES p(id)); INSERT INTO p VALUES (1, 'a')"));
    let mut dup = db.prepare("INSERT INTO p VALUES (2, 'a')");
    expect!(!dup.step());
    expect!(dup.failed());
    compare!(dup.error_code(), code::CONSTRAINT);
    expect2!(dup.error().contains("UNIQUE constraint failed"), dup.error().to_string());
    expect!(!db.exec("INSERT INTO c VALUES (99)")); // foreign keys are on
    compare!(db.error_code(), code::CONSTRAINT);
    expect!(db.exec("INSERT INTO c VALUES (1)"));
});

rdil_test!(SqlSys, a_statement_outlives_its_database, {
    let mut st;
    {
        let mut db = memory();
        verify!(db.exec("CREATE TABLE t(a); INSERT INTO t VALUES (5)"));
        st = db.prepare("SELECT a FROM t");
        verify!(st.ok());
    }
    verify!(st.step());
    compare!(st.int64(0), 5);
});

rdil_test!(SqlSys, backup_copies_the_whole_database, {
    let mut db = Database::new();
    verify!(open_file(&mut db, "sqlsys_backup_src.db"));
    verify!(db.exec("CREATE TABLE t(a); WITH RECURSIVE c(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM c WHERE n < 1000) INSERT INTO t SELECT n FROM c"));
    for pass in 0..2 {
        // The second pass takes the copy-the-file way an engine older than 3.27 (Android 9
        // and 10) has to; the bundled engine has one way only.
        set_env("DIL_SQL_BACKUP_COPY", if pass == 1 { "1" } else { "0" });
        let dest = fresh(if pass == 1 { "sqlsys_backup_copy.db" } else { "sqlsys_backup.db" });
        verify2!(db.backup_to(&dest), db.error().to_string());
        let mut b = Database::new();
        verify2!(b.open(&dest, Options::default()), b.error().to_string());
        compare!(scalar(&mut b, "SELECT count(*) FROM t"), 1000);
        compare!(scalar(&mut b, "SELECT sum(a) FROM t"), 500500);
    }
    set_env("DIL_SQL_BACKUP_COPY", "0");
});

// A backup the source's lock keeps out is a failure, and leaves no file.
rdil_test!(SqlSys, backup_refused_by_a_lock_fails_and_leaves_no_file, {
    let o = Options { busy_timeout_ms: 50, wal: false, ..Default::default() }; // a rollback journal: an exclusive lock keeps readers out
    let mut db = Database::new();
    verify!(db.open(&fresh("sqlsys_backup_busy.db"), o));
    verify!(db.exec("CREATE TABLE t(a); INSERT INTO t VALUES (1), (2), (3)"));
    let mut other = Database::new();
    verify!(other.open(&format!("{}/sqlsys_backup_busy.db", dir()), o));
    verify2!(other.exec("BEGIN EXCLUSIVE; INSERT INTO t VALUES (4)"), other.error().to_string());
    let dest = fresh("sqlsys_backup_busy_copy.db");
    verify!(!db.backup_to(&dest));
    verify2!(db.error_code() == code::BUSY || db.error_code() == code::LOCKED, db.error().to_string());
    verify!(!std::path::Path::new(&dest).exists());
    verify!(other.exec("COMMIT"));
});

// Review 2026-11-04: a backup to the database's own path (or its -wal) deleted it.
rdil_test!(SqlSys, a_backup_onto_its_own_file_is_refused_and_the_database_kept, {
    let path = fresh("sqlsys_backup_self.db");
    {
        let mut db = Database::new();
        verify!(db.open(&path, Options::default()));
        verify!(db.exec("CREATE TABLE t(a); INSERT INTO t VALUES (1), (2), (3)"));
        verify!(!db.backup_to(&path));
        compare!(db.error_code(), code::MISUSE);
        verify!(!db.backup_to(&format!("{path}-wal")));
        compare!(scalar(&mut db, "SELECT count(*) FROM t"), 3);
    }
    let mut again = Database::new();
    verify2!(again.open(&path, Options::default()), again.error().to_string());
    compare!(scalar(&mut again, "SELECT count(*) FROM t"), 3);
});

rdil_test!(SqlSys, a_running_read_can_be_interrupted_from_another_thread, {
    let mut db = memory();
    let mut st = db.prepare("WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c WHERE x < 1000000000) SELECT count(*) FROM c");
    verify!(st.ok());
    let Some(stopper) = db.interrupter() else { fail!("an interrupter") };
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let s2 = stop.clone();
    let t = std::thread::spawn(move || {
        for i in 0..50 {
            if s2.load(std::sync::atomic::Ordering::Acquire) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
            if i >= 2 {
                stopper.interrupt();
            }
        }
    });
    let row = st.step();
    stop.store(true, std::sync::atomic::Ordering::Release);
    let _ = t.join();
    expect!(!row);
    expect!(st.failed());
    compare!(st.error_code(), code::INTERRUPT);
    // ...and the connection works on.
    let mut after = db.prepare("SELECT 1");
    verify2!(after.ok(), after.error().to_string());
    verify2!(after.step(), after.error().to_string());
    compare!(after.int64(0), 1);
});

// Paths are UTF-8, as SQLite takes them (review 2026-11-04d).
rdil_test!(SqlSys, a_utf8_path_is_the_file_sqlite_opened, {
    let src = fresh("sqlsys_caf\u{e9}-\u{20ac}.db");
    let mut db = Database::new();
    verify2!(db.open(&src, Options::default()), db.error().to_string());
    verify!(db.exec("CREATE TABLE IF NOT EXISTS t(a); INSERT INTO t VALUES (1)"));
    verify!(rdil_sql::is_sqlite_file(&src));
    let dest = fresh("sqlsys_caf\u{e9}-copy.db");
    verify2!(db.backup_to(&dest), db.error().to_string());
    verify!(rdil_sql::is_sqlite_file(&dest));
});
