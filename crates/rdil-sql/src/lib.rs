//! rdil's SQL (DIL's dil/sql, dil_sql.h): a [`Database`] on one SQLite connection, the
//! [`Statement`]s prepared on it and a [`Transaction`] (savepoints when nested), over the
//! bundled engine of rdil-sqlite -- or, with the feature `system` on Android, the phone's own
//! SQLite through JNI (src/system.rs, DIL's SQLITE system). [`qry`] is the runtime under a
//! compiled .qry file.
//!
//! Nothing panics on a database's account: every call answers a bool (or a value), and the
//! database or statement keeps the code and the message of what went wrong
//! ([`Database::error`], [`Database::error_code`]), as DIL's does.
//!
//! Pay for use: an app that names no query file and opens no database links none of this,
//! nor SQLite (it is the rdil-sqlite crate, which nothing else pulls in).

pub mod qry;

pub use rdil_sqlite::Value;

#[cfg(all(target_os = "android", feature = "system"))]
mod system;
#[cfg(all(target_os = "android", feature = "system"))]
use system as lite;
#[cfg(not(all(target_os = "android", feature = "system")))]
use rdil_sqlite as lite;
use std::sync::Arc;

/// Whether this build runs on Android's own SQLite (DIL's SQLITE system).
pub const SYSTEM: bool = cfg!(all(target_os = "android", feature = "system"));

/// A column's storage class.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Type {
    #[default]
    Null,
    Integer,
    Real,
    Text,
    Blob,
}

/// SQLite's primary result codes, as DIL's `dil::sql::code`.
pub mod code {
    pub const OK: i32 = 0;
    pub const ERROR: i32 = 1;
    pub const INTERNAL: i32 = 2;
    pub const PERM: i32 = 3;
    pub const ABORT: i32 = 4;
    pub const BUSY: i32 = 5;
    pub const LOCKED: i32 = 6;
    pub const NOMEM: i32 = 7;
    pub const READONLY: i32 = 8;
    pub const INTERRUPT: i32 = 9;
    pub const IOERR: i32 = 10;
    pub const CORRUPT: i32 = 11;
    pub const FULL: i32 = 13;
    pub const CANTOPEN: i32 = 14;
    pub const SCHEMA: i32 = 17;
    pub const TOOBIG: i32 = 18;
    pub const CONSTRAINT: i32 = 19;
    pub const MISMATCH: i32 = 20;
    pub const MISUSE: i32 = 21;
    pub const RANGE: i32 = 25;
    pub const NOTADB: i32 = 26;
}

/// How a database is opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// an existing file, for reading only
    pub read_only: bool,
    /// create the file if it is not there
    pub create: bool,
    /// journal_mode=WAL (not for :memory:, not read-only)
    pub wal: bool,
    /// synchronous=NORMAL, the right pairing with WAL
    pub synchronous_normal: bool,
    /// foreign_keys=ON, which SQLite leaves off
    pub foreign_keys: bool,
    /// how long a locked database is waited for
    pub busy_timeout_ms: i32,
}

impl Default for Options {
    fn default() -> Self {
        Options { read_only: false, create: true, wal: true, synchronous_normal: true, foreign_keys: true, busy_timeout_ms: 5000 }
    }
}

#[cfg(not(all(target_os = "android", feature = "system")))]
fn engine() -> &'static lite::Engine {
    #[cfg(feature = "engine322")]
    return &lite::ANDROID;
    #[cfg(not(feature = "engine322"))]
    &lite::BUNDLED
}

/// "3.51.2"
pub fn version() -> String {
    #[cfg(all(target_os = "android", feature = "system"))]
    return system::version();
    #[cfg(not(all(target_os = "android", feature = "system")))]
    engine().version()
}

/// Whether the file starts with SQLite's header.
pub fn is_sqlite_file(path: &str) -> bool {
    use std::io::Read;
    let mut h = [0u8; 16];
    std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut h)).is_ok() && &h[..15] == b"SQLite format 3" && h[15] == 0
}

/// Whether `dest` is the database's own file (or its journal, WAL or shared memory).
pub(crate) fn same_file_as(dest: &str, db_path: &str) -> bool {
    if dest.is_empty() || db_path.is_empty() || db_path == ":memory:" {
        return false;
    }
    let norm = |s: &str| if cfg!(windows) { s.replace('\\', "/").to_ascii_lowercase() } else { s.to_string() };
    let d = norm(dest);
    ["", "-journal", "-wal", "-shm"].iter().any(|t| d == norm(&format!("{db_path}{t}")))
}

/// One connection, and what it last said.
#[derive(Default)]
pub struct Database {
    conn: Option<Arc<lite::Conn>>,
    path: String,
    options: Options,
    error: String,
    code: i32,
    /// open savepoints below the outermost transaction
    depth: i32,
    extra: Option<Box<dyn std::any::Any + Send>>,
}

impl std::fmt::Debug for Database {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Database({:?}, open: {})", self.path, self.conn.is_some())
    }
}

impl Database {
    pub fn new() -> Database {
        Database::default()
    }

    fn misuse(&mut self, why: &str) -> bool {
        self.code = code::MISUSE;
        self.error = why.to_string();
        false
    }

    fn fail_from_db(&mut self) -> bool {
        match &self.conn {
            Some(c) => {
                self.code = c.extended_errcode() & 0xFF;
                self.error = c.errmsg();
            }
            None => {
                self.code = code::MISUSE;
                self.error = "the database is not open".into();
            }
        }
        false
    }

    fn ok(&mut self) -> bool {
        self.error.clear();
        self.code = 0;
        true
    }

    /// Opens (or creates) the file; `:memory:` is a database of its own in memory.
    #[allow(clippy::needless_return)] // one engine's arm returns, the other's is the tail
    pub fn open(&mut self, path: &str, options: Options) -> bool {
        self.close();
        self.error.clear();
        self.code = 0;
        self.path = path.to_string();
        self.options = options;
        // Android's: everything the options say is given at once (DilSql.open)
        #[cfg(all(target_os = "android", feature = "system"))]
        {
            return match system::open(path, &options) {
                Err((rc, msg)) => {
                    self.code = rc & 0xFF;
                    self.error = msg;
                    false
                }
                Ok(c) => {
                    self.conn = Some(Arc::new(c));
                    self.ok()
                }
            };
        }
        #[cfg(not(all(target_os = "android", feature = "system")))]
        self.open_bundled(path, options)
    }

    #[cfg(not(all(target_os = "android", feature = "system")))]
    fn open_bundled(&mut self, path: &str, options: Options) -> bool {
        let flags = if options.read_only { lite::SQLITE_OPEN_READONLY } else { lite::SQLITE_OPEN_READWRITE | if options.create { lite::SQLITE_OPEN_CREATE } else { 0 } };
        match engine().connect(path, flags) {
            Err((rc, msg)) => {
                self.code = rc & 0xFF;
                self.error = msg;
                return false;
            }
            Ok(c) => {
                c.extended_result_codes(true);
                c.busy_timeout(options.busy_timeout_ms);
                self.conn = Some(Arc::new(c));
            }
        }
        let memory = path.is_empty() || path == ":memory:" || path.starts_with("file::memory:");
        let mut ok = true;
        if options.wal && !options.read_only && !memory {
            // The switch to WAL takes the file exclusively and answers BUSY without asking
            // the busy handler; on Windows a file just made can be held for a moment by
            // what scans new files (an app's tests met it about once in twenty runs). So
            // a BUSY is tried again for a while, as the busy timeout would have.
            let tries = (options.busy_timeout_ms / 25).clamp(1, 40);
            for attempt in 0..tries {
                let mut mode = self.prepare("PRAGMA journal_mode=WAL");
                ok = mode.ok() && (mode.step() || !mode.failed());
                if ok {
                    break;
                }
                // a failed step's reason is the statement's: the open says it
                if mode.failed() {
                    (self.error, self.code) = (mode.error().to_string(), mode.error_code());
                }
                if self.code & 0xFF != code::BUSY || attempt + 1 == tries {
                    break;
                }
                drop(mode);
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
        }
        if ok && options.synchronous_normal && !options.read_only {
            ok = self.exec("PRAGMA synchronous=NORMAL");
        }
        if ok && options.foreign_keys {
            ok = self.exec("PRAGMA foreign_keys=ON");
        }
        if !ok {
            let (message, code) = (self.error.clone(), self.code);
            self.close();
            self.error = message;
            self.code = code;
            return false;
        }
        self.ok()
    }

    pub fn close(&mut self) {
        self.extra = None;
        self.conn = None;
        self.depth = 0;
    }

    pub fn is_open(&self) -> bool {
        self.conn.is_some()
    }
    pub fn path(&self) -> &str {
        &self.path
    }
    pub fn options(&self) -> &Options {
        &self.options
    }
    pub fn error(&self) -> &str {
        &self.error
    }
    pub fn error_code(&self) -> i32 {
        self.code
    }

    /// One or more statements, no rows.
    pub fn exec(&mut self, sql: &str) -> bool {
        let Some(c) = &self.conn else { return self.misuse("the database is not open") };
        match c.exec(sql) {
            Ok(()) => self.ok(),
            Err((rc, msg)) => {
                self.code = rc & 0xFF;
                self.error = msg;
                false
            }
        }
    }

    /// The first statement of `sql`; a failure is in the statement (and here).
    pub fn prepare(&mut self, sql: &str) -> Statement {
        let mut st = Statement::default();
        let Some(c) = self.conn.clone() else {
            self.misuse("the database is not open");
            (st.error, st.code, st.failed) = (self.error.clone(), self.code, true);
            return st;
        };
        match c.prepare(sql) {
            Err(_) => {
                self.fail_from_db();
                (st.error, st.code, st.failed) = (self.error.clone(), self.code, true);
            }
            Ok(None) => {
                self.code = code::MISUSE;
                self.error = "there is no statement to prepare (only a comment or white space)".into();
                (st.error, st.code, st.failed) = (self.error.clone(), self.code, true);
            }
            Ok(Some(s)) => {
                self.ok();
                st.st = Some(s);
            }
        }
        st
    }

    pub fn last_insert_rowid(&self) -> i64 {
        self.conn.as_ref().map_or(0, |c| c.last_insert_rowid())
    }
    pub fn changes(&self) -> i32 {
        self.conn.as_ref().map_or(0, |c| c.changes())
    }
    pub fn total_changes(&self) -> i64 {
        self.conn.as_ref().map_or(0, |c| c.total_changes())
    }
    pub fn forget_last_insert_rowid(&self) {
        if let Some(c) = &self.conn {
            c.forget_last_insert_rowid();
        }
    }
    /// From any thread (through [`Database::interrupter`]); here, from this one.
    pub fn interrupt(&self) {
        if let Some(c) = &self.conn {
            c.interrupt();
        }
    }
    /// An SQL function of the app's on this connection (DIL: sqlite3_create_function on
    /// db.native()). False when not open or SQLite refused.
    pub fn create_function(&mut self, name: &str, nargs: i32, f: impl Fn(&[Value]) -> Value + Send + Sync + 'static) -> bool {
        let Some(c) = &self.conn else { return false };
        c.create_function(name, nargs, Box::new(f)) == 0
    }

    /// A collation of the app's on this connection: compares two texts' bytes.
    pub fn create_collation(&mut self, name: &str, f: impl Fn(&[u8], &[u8]) -> std::cmp::Ordering + Send + Sync + 'static) -> bool {
        let Some(c) = &self.conn else { return false };
        c.create_collation(name, Box::new(f)) == 0
    }

    /// The statements prepared and not finalized (the cache's among them).
    pub fn live_statements(&self) -> i32 {
        self.conn.as_ref().map_or(0, |c| c.live_statements())
    }

    /// What interrupts this connection from another thread.
    pub fn interrupter(&self) -> Option<Interrupter> {
        self.conn.clone().map(Interrupter)
    }

    pub fn user_version(&mut self) -> i64 {
        let mut st = self.prepare("PRAGMA user_version");
        if st.ok() && st.step() { st.int64(0) } else { 0 }
    }
    pub fn set_user_version(&mut self, v: i64) -> bool {
        self.exec(&format!("PRAGMA user_version={v}"))
    }

    pub fn in_transaction(&self) -> bool {
        self.conn.as_ref().is_some_and(|c| !c.autocommit())
    }

    /// BEGIN IMMEDIATE, or a savepoint inside a transaction already open.
    pub fn begin(&mut self) -> bool {
        if self.conn.is_none() {
            return self.misuse("the database is not open");
        }
        if !self.in_transaction() {
            self.depth = 0;
            return self.exec("BEGIN IMMEDIATE");
        }
        if !self.exec(&format!("SAVEPOINT dil_sp{}", self.depth + 1)) {
            return false;
        }
        self.depth += 1;
        true
    }

    pub fn commit(&mut self) -> bool {
        if self.depth > 0 && !self.in_transaction() {
            self.depth = 0; // SQLite rolled it back itself: nothing of it is left to release
        }
        if self.depth > 0 {
            if !self.exec(&format!("RELEASE dil_sp{}", self.depth)) {
                return false;
            }
            self.depth -= 1;
            return true;
        }
        self.exec("COMMIT")
    }

    pub fn rollback(&mut self) -> bool {
        if self.depth > 0 && !self.in_transaction() {
            self.depth = 0;
        }
        if self.depth > 0 {
            let n = self.depth;
            self.depth -= 1;
            return self.exec(&format!("ROLLBACK TO dil_sp{n}")) && self.exec(&format!("RELEASE dil_sp{n}"));
        }
        self.exec("ROLLBACK")
    }

    /// Something of the app's kept with the connection (the .qry worker's statement cache).
    pub fn set_extra(&mut self, v: Option<Box<dyn std::any::Any + Send>>) {
        self.extra = v;
    }
    pub fn extra_mut(&mut self) -> Option<&mut (dyn std::any::Any + Send)> {
        self.extra.as_deref_mut()
    }

    /// A copy of the whole database in a new file.
    #[allow(clippy::needless_return)] // one engine's arm returns, the other's is the tail
    pub fn backup_to(&mut self, dest_path: &str) -> bool {
        let Some(c) = self.conn.clone() else { return self.misuse("the database is not open") };
        if same_file_as(dest_path, &self.path) {
            return self.misuse("backup_to(): the destination is the database's own file");
        }
        let _ = std::fs::remove_file(dest_path);
        #[cfg(all(target_os = "android", feature = "system"))]
        {
            let in_tx = self.in_transaction();
            return match c.backup_file(&self.path, dest_path, in_tx) {
                Ok(()) => self.ok(),
                Err((rc, msg)) => {
                    self.code = rc & 0xFF;
                    self.error = msg;
                    false
                }
            };
        }
        #[cfg(not(all(target_os = "android", feature = "system")))]
        self.backup_bundled(&c, dest_path)
    }

    #[cfg(not(all(target_os = "android", feature = "system")))]
    fn backup_bundled(&mut self, c: &lite::Conn, dest_path: &str) -> bool {
        let give_up = |this: &mut Database, rc: i32, msg: String| {
            this.code = rc & 0xFF;
            this.error = msg;
            let _ = std::fs::remove_file(dest_path);
            let _ = std::fs::remove_file(format!("{dest_path}-journal"));
            false
        };
        let dest = match engine().connect(dest_path, lite::SQLITE_OPEN_READWRITE | lite::SQLITE_OPEN_CREATE) {
            Ok(d) => d,
            Err((rc, msg)) => return give_up(self, rc, if msg.is_empty() { "could not create the backup file".into() } else { msg }),
        };
        dest.busy_timeout(self.options.busy_timeout_ms);
        if let Err((rc, msg)) = c.backup_to(&dest) {
            drop(dest);
            return give_up(self, rc, msg);
        }
        drop(dest);
        self.ok()
    }

}

/// Interrupts a connection's running statement from another thread.
#[derive(Clone, Debug)]
pub struct Interrupter(Arc<lite::Conn>);

impl Interrupter {
    pub fn interrupt(&self) {
        self.0.interrupt();
    }
}

/// A prepared statement: bound, stepped, read; finalized when dropped.
#[derive(Debug, Default)]
pub struct Statement {
    st: Option<lite::OwnedStmt>,
    error: String,
    code: i32,
    failed: bool,
}

impl Statement {
    pub fn ok(&self) -> bool {
        self.st.is_some()
    }
    pub fn error(&self) -> &str {
        &self.error
    }
    pub fn error_code(&self) -> i32 {
        self.code
    }
    pub fn failed(&self) -> bool {
        self.failed
    }

    fn code(&mut self, rc: i32) -> bool {
        if matches!(rc, lite::SQLITE_OK | lite::SQLITE_ROW | lite::SQLITE_DONE) {
            return true;
        }
        self.failed = true;
        self.code = rc & 0xFF;
        self.error = self.st.as_ref().map_or_else(|| "the statement did not compile".to_string(), |s| s.conn().errmsg());
        false
    }

    pub fn bind_null(&mut self, index: i32) -> bool {
        let Some(rc) = self.st.as_mut().map(|s| s.bind_null(index)) else { return false };
        self.code(rc)
    }
    pub fn bind_int(&mut self, index: i32, v: i64) -> bool {
        let Some(rc) = self.st.as_mut().map(|s| s.bind_int(index, v)) else { return false };
        self.code(rc)
    }
    pub fn bind_real(&mut self, index: i32, v: f64) -> bool {
        let Some(rc) = self.st.as_mut().map(|s| s.bind_real(index, v)) else { return false };
        self.code(rc)
    }
    pub fn bind_text(&mut self, index: i32, v: &str) -> bool {
        let Some(rc) = self.st.as_mut().map(|s| s.bind_text(index, v)) else { return false };
        self.code(rc)
    }
    pub fn bind_blob(&mut self, index: i32, v: &[u8]) -> bool {
        let Some(rc) = self.st.as_mut().map(|s| s.bind_blob(index, v)) else { return false };
        self.code(rc)
    }
    /// By name (":id", "$id", "@id"); a name the statement does not have binds nothing.
    pub fn bind_int_named(&mut self, name: &str, v: i64) -> bool {
        let i = self.index_of(name);
        self.bind_int(i, v)
    }
    pub fn bind_text_named(&mut self, name: &str, v: &str) -> bool {
        let i = self.index_of(name);
        self.bind_text(i, v)
    }
    pub fn bind_real_named(&mut self, name: &str, v: f64) -> bool {
        let i = self.index_of(name);
        self.bind_real(i, v)
    }
    pub fn bind_null_named(&mut self, name: &str) -> bool {
        let i = self.index_of(name);
        self.bind_null(i)
    }
    /// 0 if the statement has no such parameter.
    pub fn index_of(&self, name: &str) -> i32 {
        self.st.as_ref().map_or(0, |s| s.parameter_index(name))
    }
    pub fn parameter_count(&self) -> i32 {
        self.st.as_ref().map_or(0, |s| s.parameter_count())
    }
    pub fn clear_bindings(&mut self) {
        if let Some(s) = self.st.as_mut() {
            s.clear_bindings();
        }
    }

    /// The next row: true while there is one; false at the end or on a failure
    /// ([`Statement::failed`] says which).
    pub fn step(&mut self) -> bool {
        let Some(s) = self.st.as_mut() else {
            self.failed = true;
            return false;
        };
        self.failed = false;
        self.error.clear();
        self.code = 0;
        let rc = s.step();
        if rc == lite::SQLITE_ROW {
            return true;
        }
        if rc != lite::SQLITE_DONE {
            self.code(rc);
        }
        false
    }

    /// Every row stepped past: true unless it failed.
    pub fn exec(&mut self) -> bool {
        while self.step() {}
        !self.failed
    }

    pub fn reset(&mut self) -> bool {
        let Some(s) = self.st.as_mut() else { return false };
        s.reset();
        self.failed = false;
        self.error.clear();
        self.code = 0;
        true
    }

    pub fn column_count(&self) -> i32 {
        self.st.as_ref().map_or(0, |s| s.column_count())
    }
    pub fn column_name(&self, i: i32) -> String {
        self.st.as_ref().and_then(|s| s.column_name(i)).unwrap_or_default()
    }
    pub fn column_type(&self, i: i32) -> Type {
        match self.st.as_ref().map_or(lite::SQLITE_NULL, |s| s.column_type(i)) {
            lite::SQLITE_INTEGER => Type::Integer,
            lite::SQLITE_FLOAT => Type::Real,
            lite::SQLITE_TEXT => Type::Text,
            lite::SQLITE_BLOB => Type::Blob,
            _ => Type::Null,
        }
    }
    pub fn is_null(&self, i: i32) -> bool {
        self.column_type(i) == Type::Null
    }
    pub fn int64(&self, i: i32) -> i64 {
        self.st.as_ref().map_or(0, |s| s.column_int64(i))
    }
    pub fn int32(&self, i: i32) -> i32 {
        self.int64(i) as i32
    }
    pub fn real(&self, i: i32) -> f64 {
        self.st.as_ref().map_or(0.0, |s| s.column_double(i))
    }
    /// The column's text (lossy UTF-8).
    pub fn string(&self, i: i32) -> String {
        String::from_utf8_lossy(&self.text_bytes(i)).into_owned()
    }
    pub fn text_bytes(&self, i: i32) -> Vec<u8> {
        self.st.as_ref().map_or_else(Vec::new, |s| s.column_text(i))
    }
    pub fn blob(&self, i: i32) -> Vec<u8> {
        self.st.as_ref().map_or_else(Vec::new, |s| s.column_blob(i))
    }
    /// The statement's text.
    pub fn sql(&self) -> String {
        self.st.as_ref().map_or_else(String::new, |s| s.sql())
    }
    pub fn readonly(&self) -> bool {
        self.st.as_ref().is_some_and(|s| s.readonly())
    }
}

/// A transaction rolled back unless committed (or a savepoint, nested).
pub struct Transaction<'d> {
    db: &'d mut Database,
    open: bool,
}

impl<'d> Transaction<'d> {
    pub fn new(db: &'d mut Database) -> Transaction<'d> {
        let open = db.begin();
        Transaction { db, open }
    }
    pub fn ok(&self) -> bool {
        self.open
    }
    /// The database, for the statements inside it.
    pub fn db(&mut self) -> &mut Database {
        self.db
    }
    /// A commit that fails rolls back, and the commit's message is what stays.
    pub fn commit(mut self) -> bool {
        if !self.open {
            return false;
        }
        self.open = false;
        if self.db.commit() {
            return true;
        }
        let (message, code) = (self.db.error.clone(), self.db.code);
        self.db.rollback();
        self.db.error = message;
        self.db.code = code;
        false
    }
    pub fn rollback(mut self) {
        self.roll_back();
    }
    fn roll_back(&mut self) {
        if self.open {
            self.open = false;
            self.db.rollback();
        }
    }
}

impl Drop for Transaction<'_> {
    fn drop(&mut self) {
        self.roll_back();
    }
}
