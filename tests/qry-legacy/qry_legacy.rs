//! DIL's tests/qry-legacy/qry_legacy_dtest.cpp: migrate() with an
//! app-owned counter, `ensure column` and a Baseline, on files of every age -- against
//! qry_legacy.qry.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-qry-legacy/qry_legacy

use rdil_sql::qry::Failure;
use rdil_sql::{Database, Options};
use rdil_test::*;
use rdil_test_qry_legacy::qry;

struct File {
    path: String,
    db: Database,
}

impl File {
    fn new(tag: &str) -> File {
        let dir = std::env::temp_dir().join("rdil-qry-legacy-test");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(format!("{tag}.db")).to_string_lossy().replace('\\', "/");
        let _ = std::fs::remove_file(&path);
        let mut db = Database::new();
        db.open(&path, Options::default());
        File { path, db }
    }
    fn run(&mut self, sql: &str) -> bool {
        self.db.exec(sql)
    }
    fn scalar(&mut self, sql: &str) -> i64 {
        let mut st = self.db.prepare(sql);
        if st.ok() && st.step() { st.int64(0) } else { -1 }
    }
    fn columns(&mut self, table: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut st = self.db.prepare(&format!("PRAGMA table_info({table})"));
        while st.ok() && st.step() {
            out.push(st.string(1));
        }
        out
    }
    fn has_column(&mut self, table: &str, column: &str) -> bool {
        self.columns(table).iter().any(|c| c == column)
    }
}

impl Drop for File {
    fn drop(&mut self) {
        self.db.close();
        for s in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{s}", self.path));
        }
    }
}

/// The layout before any counter: what a ported app at "version 0" left behind.
fn make_v0(f: &mut File, with_rows: bool) -> bool {
    f.run("CREATE TABLE item(id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT, kind TEXT)") && (!with_rows || f.run("INSERT INTO item(name, kind) VALUES ('a', 'red'), ('b', NULL), ('c', 'blue')"))
}

fn version(f: &mut File) -> Option<i64> {
    qry::Items::Version::new().run(&mut f.db).scalar
}

fn version_rows(f: &mut File) -> Option<i64> {
    qry::Items::VersionRows::new().run(&mut f.db).scalar
}

rdil_test!(QryLegacy, a_fresh_file_gets_the_baseline_stamped_at_its_version, {
    let mut f = File::new("fresh");
    let m = qry::legacy::migrate(&mut f.db);
    verify2!(m.success, m.summary());
    verify!(m.changes == 1);
    verify!(m.message.contains("baseline"));
    verify!(version(&mut f) == Some(3));
    verify!(version_rows(&mut f) == Some(1));
    // The Baseline's layout, not the chain's: no `kind`, weight before note.
    verify!(!f.has_column("item", "kind"));
    let cols = f.columns("item");
    verify!(cols.len() == 5 && cols[2] == "weight");
    verify!(f.scalar("SELECT count(*) FROM sqlite_master WHERE name = 'idx_item_name'") == 1);
    // Run again: up to date.
    let again = qry::legacy::migrate(&mut f.db);
    verify!(again.success && again.changes == 0);
    compare!(again.message, "up to date");
});

rdil_test!(QryLegacy, a_version_0_file_climbs_the_whole_chain, {
    let mut f = File::new("v0");
    verify!(make_v0(&mut f, true));
    let m = qry::legacy::migrate(&mut f.db);
    verify2!(m.success, m.summary());
    verify!(m.changes == 3);
    verify!(version(&mut f) == Some(3));
    verify!(version_rows(&mut f) == Some(1));
    verify!(f.has_column("item", "note") && f.has_column("item", "owner_kind") && f.has_column("item", "weight"));
    // The data move: kind went to owner_kind, and kind was emptied.
    let kinds = qry::Items::OwnerKinds::new().run(&mut f.db).values;
    compare!(kinds, vec!["red".to_string(), String::new(), "blue".to_string()]);
    verify!(f.scalar("SELECT count(*) FROM item WHERE kind IS NOT NULL") == 0);
    // The chain made schema_version in the app's own layout (applied_on).
    verify!(f.has_column("schema_version", "applied_on"));
    // An old file's counter row carries its default.
    verify!(f.scalar("SELECT count(*) FROM schema_version WHERE applied_on IS NOT NULL") == 1);
});

rdil_test!(QryLegacy, a_drift_column_already_there_is_left_alone, {
    let mut f = File::new("drift");
    verify!(make_v0(&mut f, true));
    verify!(f.run("ALTER TABLE item ADD COLUMN note TEXT"));
    verify!(f.run("UPDATE item SET note = 'kept'"));
    let m = qry::legacy::migrate(&mut f.db);
    verify2!(m.success, m.summary());
    verify!(f.scalar("SELECT count(*) FROM item WHERE note = 'kept'") == 3);
    verify!(version(&mut f) == Some(3));
});

rdil_test!(QryLegacy, a_file_stamped_by_another_app_runs_only_what_follows, {
    let mut f = File::new("stamped1");
    verify!(make_v0(&mut f, true));
    // A ported app's stamp 1 (one row), and the v1 table already.
    verify!(f.run("CREATE TABLE schema_version(version INTEGER PRIMARY KEY, applied_on DATETIME DEFAULT CURRENT_TIMESTAMP)"));
    verify!(f.run("INSERT INTO schema_version(version) VALUES (1)"));
    let m = qry::legacy::migrate(&mut f.db);
    verify2!(m.success, m.summary());
    verify!(m.changes == 2);
    verify!(version_rows(&mut f) == Some(1));
    verify!(f.scalar("SELECT version FROM schema_version LIMIT 1") == 3);
});

rdil_test!(QryLegacy, the_counter_is_the_max_of_several_rows, {
    let mut f = File::new("multirow");
    verify!(make_v0(&mut f, false));
    verify!(f.run("CREATE TABLE schema_version(version INTEGER PRIMARY KEY, applied_on DATETIME DEFAULT CURRENT_TIMESTAMP)"));
    verify!(f.run("ALTER TABLE item ADD COLUMN note TEXT"));
    verify!(f.run("ALTER TABLE item ADD COLUMN owner_kind TEXT"));
    verify!(f.run("CREATE TABLE owner(id INTEGER PRIMARY KEY, kind TEXT)"));
    verify!(f.run("INSERT INTO schema_version(version) VALUES (1), (2)"));
    let m = qry::legacy::migrate(&mut f.db);
    verify2!(m.success, m.summary());
    verify!(m.changes == 1); // only 3
    verify!(version_rows(&mut f) == Some(1));
    verify!(version(&mut f) == Some(3));
});

rdil_test!(QryLegacy, a_current_file_runs_nothing, {
    let mut f = File::new("current");
    verify!(qry::legacy::migrate(&mut f.db).success);
    verify!(f.run("INSERT INTO item(name) VALUES ('x')"));
    let m = qry::legacy::migrate(&mut f.db);
    verify!(m.success && m.changes == 0);
    verify!(f.scalar("SELECT count(*) FROM item") == 1);
});

rdil_test!(QryLegacy, a_failing_step_is_rolled_back_whole, {
    let mut f = File::new("rollback");
    verify!(make_v0(&mut f, false));
    // Two rows with one name: migration 3's unique index cannot be made.
    verify!(f.run("INSERT INTO item(name) VALUES ('dup'), ('dup')"));
    let m = qry::legacy::migrate(&mut f.db);
    verify!(!m.success);
    compare!(m.failure, Failure::Migration);
    expect2!(m.message.contains("migration 3"), m.message);
    // 1 and 2 stayed; 3's ensure column went with its transaction.
    verify!(version(&mut f) == Some(2));
    verify!(f.has_column("item", "note"));
    verify!(!f.has_column("item", "weight"));
    // Fixed, the next open finishes it.
    verify!(f.run("DELETE FROM item WHERE id = (SELECT MAX(id) FROM item)"));
    verify!(qry::legacy::migrate(&mut f.db).success);
    verify!(version(&mut f) == Some(3));
    verify!(f.has_column("item", "weight"));
});

rdil_test!(QryLegacy, ensure_column_on_a_missing_table_fails_the_step, {
    let mut f = File::new("notable");
    // A file stamped 2 that somehow has no `item` table.
    verify!(f.run("CREATE TABLE schema_version(version INTEGER PRIMARY KEY)"));
    verify!(f.run("INSERT INTO schema_version VALUES (2)"));
    let m = qry::legacy::migrate(&mut f.db);
    verify!(!m.success);
    expect2!(m.message.contains("there is no table item"), m.message);
    verify!(f.scalar("SELECT MAX(version) FROM schema_version") == 2);
});

rdil_test!(QryLegacy, the_runtime_makes_a_minimal_counter_table, {
    let mut f = File::new("mini");
    let m = qry::mini::migrate(&mut f.db);
    verify2!(m.success && m.changes == 2, m.summary());
    verify!(f.scalar("SELECT v FROM sv") == 2);
    verify!(f.scalar("SELECT count(*) FROM sv") == 1);
    compare!(f.columns("sv"), vec!["v".to_string()]);
    verify!(f.has_column("a", "y"));
});

rdil_test!(QryLegacy, a_baseline_on_user_version, {
    {
        let mut f = File::new("plain_fresh");
        let m = qry::plain::migrate(&mut f.db);
        verify2!(m.success && m.changes == 1, m.summary());
        verify!(f.db.user_version() == 2);
        verify!(f.has_column("p", "b"));
    }
    {
        let mut f = File::new("plain_old");
        verify!(f.run("CREATE TABLE p(a TEXT)"));
        let m = qry::plain::migrate(&mut f.db);
        verify2!(m.success && m.changes == 2, m.summary());
        verify!(!m.message.contains("baseline"));
        verify!(f.db.user_version() == 2);
        verify!(f.has_column("p", "b"));
    }
});

rdil_test!(QryLegacy, a_baseline_on_dils_own_versions_table, {
    let mut f = File::new("own_fresh");
    let m = qry::own::migrate(&mut f.db);
    verify2!(m.success && m.changes == 1, m.summary()); // the table migrate() makes first does not count
    verify!(m.message.contains("baseline"));
    verify!(f.scalar("SELECT version FROM dil_versions WHERE id = 1") == 2);
});

rdil_test_main!();
