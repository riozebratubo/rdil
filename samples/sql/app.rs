//! The C++ namespace `app` of sql, converted by dil2rdil (D77): what it could not
//! translate is `rdil::todo_cxx!` with the C++ above it, and dil2rdil-report.md lists it.

#![allow(dead_code, unused_imports, unused_parens, unused_assignments, non_snake_case, non_upper_case_globals, clippy::all)]

// (finished by hand: the database is one thread-local the functions borrow whole, a
// statement at a time; the C++'s `db()` opens it the first time it is asked)

/// C++: `app::::default_dir`: the desktop's answer, for the preview; main.rs replaces it
/// on the phone.
pub fn default_dir() -> String {
    let var = |n: &str| std::env::var(n).ok().filter(|v| !v.is_empty());
    var("TEMP").or_else(|| var("TMPDIR")).unwrap_or_else(|| ".".to_string())
}

thread_local! {
    pub static DIR: std::cell::RefCell<String> = std::cell::RefCell::new(crate::app::default_dir());
    /// the one connection, opened the first time something needs it
    pub static DB: std::cell::RefCell<rdil_sql::Database> = std::cell::RefCell::new(rdil_sql::Database::default());
    static RUNS: std::cell::Cell<i64> = const { std::cell::Cell::new(-1) };
}

fn now_ms() -> f64 {
    thread_local! {
        static T0: std::time::Instant = std::time::Instant::now();
    }
    T0.with(|t0| t0.elapsed().as_secs_f64() * 1000.0)
}

/// C++: `app::::db`: the connection, opened (and the schema made) the first time. It is
/// used from the frame thread only, so it needs no lock; an app with a second thread opens
/// a second connection for it, which is what WAL is for.
fn with_db<R>(f: impl FnOnce(&mut rdil_sql::Database) -> R) -> R {
    DB.with_borrow_mut(|database| {
        if !database.is_open() {
            let path = DIR.with_borrow(|dir| format!("{dir}/sql-sample.db"));
            if database.open(&path, rdil_sql::Options::default()) {
                database.exec("CREATE TABLE IF NOT EXISTS readings( id    INTEGER PRIMARY KEY, name  TEXT NOT NULL, value REAL NOT NULL, at    TEXT NOT NULL DEFAULT (datetime('now')))");
                database.exec("CREATE INDEX IF NOT EXISTS readings_name ON readings(name)");
                database.exec("CREATE TABLE IF NOT EXISTS kv(k TEXT PRIMARY KEY, v INTEGER NOT NULL)");
            }
        }
        f(database)
    })
}

/// The number a one-row, one-column query answers with.
fn scalar(d: &mut rdil_sql::Database, sql: &str) -> i64 {
    let mut st = d.prepare(sql);
    if st.step() { st.int64(0) } else { 0 }
}

fn failure(d: &rdil_sql::Database) -> String {
    format!("SQLite said: {}", d.error())
}

pub fn info() -> String {
    with_db(|d| {
        if !d.is_open() {
            return failure(d);
        }
        // An upsert with RETURNING: the count of starts is one statement.
        if RUNS.with(std::cell::Cell::get) < 0 {
            let mut st = d.prepare("INSERT INTO kv(k, v) VALUES('runs', 1) ON CONFLICT(k) DO UPDATE SET v = v + 1 RETURNING v");
            RUNS.with(|r| r.set(if st.step() { st.int64(0) } else { 0 }));
        }
        let mut mode = String::new();
        {
            let mut st = d.prepare("PRAGMA journal_mode");
            if st.step() {
                mode = st.string(0);
            }
        }
        let dir = DIR.with_borrow(|d| d.clone());
        format!(
            "SQLite {}, journal mode {mode}\n{dir}/sql-sample.db\nstarted {} time(s)\n{} rows",
            rdil_sql::version(),
            RUNS.with(std::cell::Cell::get),
            scalar(d, "SELECT count(*) FROM readings")
        )
    })
}

pub fn insert_rows(count: i32) -> String {
    with_db(|d| {
        if !d.is_open() {
            return failure(d);
        }
        let started = now_ms();
        {
            let mut tx = rdil_sql::Transaction::new(d);
            let mut st = tx.db().prepare("INSERT INTO readings(name, value) VALUES(?1, ?2)");
            for i in 0..count {
                st.bind_text(1, &format!("sensor-{:02}", i % 17));
                st.bind_real(2, i as f64 * 0.37);
                if !st.exec() {
                    let e = st.error().to_string();
                    drop(st);
                    return format!("{}\n{e}", failure(tx.db()));
                }
                st.reset();
            }
            drop(st);
            if !tx.commit() {
                return failure(d);
            }
        }
        let ms = now_ms() - started;
        format!("inserted {count} rows in one transaction\n{:.1} ms, {:.0} rows a second", ms, if ms > 0.0 { count as f64 * 1000.0 / ms } else { 0.0 })
    })
}

pub fn summarize() -> String {
    with_db(|d| {
        if !d.is_open() {
            return failure(d);
        }
        let started = now_ms();
        let mut out = String::new();
        {
            let mut st = d.prepare("SELECT name, count(*), round(avg(value), 2), max(value) FROM readings GROUP BY name ORDER BY name LIMIT 8");
            if !st.ok() {
                return st.error().to_string();
            }
            out.push_str("per sensor (first 8):\n");
            while st.step() {
                out.push_str(&format!("  {}  n={}  mean={:.2}  max={:.2}\n", st.string(0), st.int64(1), st.real(2), st.real(3)));
            }
        }
        {
            // A window function: a running sum over the last three readings.
            let mut st = d.prepare("SELECT id, value, sum(value) OVER (ORDER BY id ROWS BETWEEN 2 PRECEDING AND CURRENT ROW) FROM readings ORDER BY id DESC LIMIT 3");
            if !st.ok() {
                return st.error().to_string();
            }
            out.push_str("newest three, with a running sum of three:\n");
            while st.step() {
                out.push_str(&format!("  #{}  {:.2}  sum {:.2}\n", st.int64(0), st.real(1), st.real(2)));
            }
        }
        {
            // A date function: SQLite works out the span of the rows' timestamps.
            let mut st = d.prepare("SELECT min(at), max(at), round((julianday(max(at)) - julianday(min(at))) * 86400) FROM readings");
            if st.ok() && st.step() && !st.is_null(0) {
                out.push_str(&format!("from {} to {} UTC ({:.0} s)\n", st.string(0), st.string(1), st.real(2)));
            }
        }
        out.push_str(&format!("queried in {:.1} ms", now_ms() - started));
        out
    })
}

pub fn clear_rows() -> String {
    with_db(|d| {
        if !d.is_open() {
            return failure(d);
        }
        let started = now_ms();
        if !d.exec("DELETE FROM readings") || !d.exec("VACUUM") {
            return failure(d);
        }
        format!("cleared in {:.1} ms", now_ms() - started)
    })
}
