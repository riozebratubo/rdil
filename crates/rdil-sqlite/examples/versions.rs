//! Both engines linked side by side: each opens an in-memory database, says its version,
//! and prepares a query only it knows (`RETURNING` is 3.35's).
//!   cargo run -p rdil-sqlite --all-features --example versions

use rdil_sqlite::{ANDROID, BUNDLED, Engine, SQLITE_ROW};

fn probe(name: &str, e: &'static Engine) {
    let db = e.open(b":memory:").expect("an in-memory database");
    let mut st = db.prepare(b"SELECT sqlite_version()").expect("prepares").expect("a statement");
    assert_eq!(st.step(), SQLITE_ROW);
    let v = String::from_utf8(st.column_text(0).unwrap_or_default()).unwrap_or_default();
    drop(st);
    db.exec(b"CREATE TABLE t (a INTEGER)").expect("creates");
    let returning = match db.prepare(b"INSERT INTO t (a) VALUES (1) RETURNING a") {
        Ok(_) => "takes RETURNING".to_string(),
        Err(_) => format!("refuses RETURNING: {}", db.errmsg()),
    };
    println!("{name}: {} ({}), sqlite_version() {v}, {returning}", e.version(), e.version_number());
}

fn main() {
    probe("bundled", &BUNDLED);
    probe("android", &ANDROID);
}
