//! rdil's SQLite (DECISIONS.md D14): the engines build.rs compiles, behind one table of
//! entry points each (dilc's dilc_sqlite_api.h), and a thin safe surface over the calls rdil
//! makes. The bundled engine is SQLite 3.51 with DIL's -D list; `android322` adds 3.22.0,
//! Android 9's, under the rdil322_ prefix. A pointer from one engine is only ever handed
//! back to the same one: [`Db`] and [`Stmt`] remember their engine.
//!
//! FFI is unsafe by nature (UNSAFE_LEDGER.md): every `unsafe` here is a call into SQLite
//! with the pointers it handed out, kept alive by the wrapper that owns them.

#![allow(non_camel_case_types)]
// Built with no engine (rdil-sql's `system` on Android uses sql_gen and Value only).
#![cfg_attr(not(any(feature = "bundled", feature = "android322")), allow(unused))]

/// The statements a .qry writes from a table's columns (DIL's dil_sql_gen.h): shared by
/// rdilc's check and the runtime, so a form checked is the text run.
pub mod sql_gen;

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::marker::PhantomData;
use std::ptr;

pub const SQLITE_OK: i32 = 0;
pub const SQLITE_ROW: i32 = 100;
pub const SQLITE_DONE: i32 = 101;
pub const SQLITE_INTEGER: i32 = 1;
pub const SQLITE_FLOAT: i32 = 2;
pub const SQLITE_TEXT: i32 = 3;
pub const SQLITE_BLOB: i32 = 4;
pub const SQLITE_NULL: i32 = 5;
pub const SQLITE_UTF8: i32 = 1;
pub const SQLITE_OPEN_READONLY: i32 = 0x0000_0001;
pub const SQLITE_OPEN_READWRITE: i32 = 0x0000_0002;
pub const SQLITE_OPEN_CREATE: i32 = 0x0000_0004;
pub const SQLITE_OPEN_URI: i32 = 0x0000_0040;
pub const SQLITE_OPEN_MEMORY: i32 = 0x0000_0080;

#[repr(C)]
pub struct sqlite3 {
    _p: [u8; 0],
}
#[repr(C)]
pub struct sqlite3_stmt {
    _p: [u8; 0],
}
#[repr(C)]
pub struct sqlite3_context {
    _p: [u8; 0],
}
#[repr(C)]
pub struct sqlite3_value {
    _p: [u8; 0],
}

type ExecCb = Option<unsafe extern "C" fn(*mut c_void, c_int, *mut *mut c_char, *mut *mut c_char) -> c_int>;
type FuncCb = Option<unsafe extern "C" fn(*mut sqlite3_context, c_int, *mut *mut sqlite3_value)>;
type FinalCb = Option<unsafe extern "C" fn(*mut sqlite3_context)>;
type CollCb = Option<unsafe extern "C" fn(*mut c_void, c_int, *const c_void, c_int, *const c_void) -> c_int>;
type DestroyCb = Option<unsafe extern "C" fn(*mut c_void)>;

/// One engine's entry points (dilc's DilcSqlite).
#[derive(Debug)]
pub struct Raw {
    pub libversion: unsafe extern "C" fn() -> *const c_char,
    pub libversion_number: unsafe extern "C" fn() -> c_int,
    pub open: unsafe extern "C" fn(*const c_char, *mut *mut sqlite3) -> c_int,
    pub open_v2: unsafe extern "C" fn(*const c_char, *mut *mut sqlite3, c_int, *const c_char) -> c_int,
    pub close: unsafe extern "C" fn(*mut sqlite3) -> c_int,
    pub errmsg: unsafe extern "C" fn(*mut sqlite3) -> *const c_char,
    pub exec: unsafe extern "C" fn(*mut sqlite3, *const c_char, ExecCb, *mut c_void, *mut *mut c_char) -> c_int,
    pub free: unsafe extern "C" fn(*mut c_void),
    pub prepare_v2: unsafe extern "C" fn(*mut sqlite3, *const c_char, c_int, *mut *mut sqlite3_stmt, *mut *const c_char) -> c_int,
    pub step: unsafe extern "C" fn(*mut sqlite3_stmt) -> c_int,
    pub finalize: unsafe extern "C" fn(*mut sqlite3_stmt) -> c_int,
    pub bind_parameter_count: unsafe extern "C" fn(*mut sqlite3_stmt) -> c_int,
    pub sql: unsafe extern "C" fn(*mut sqlite3_stmt) -> *const c_char,
    pub column_count: unsafe extern "C" fn(*mut sqlite3_stmt) -> c_int,
    pub column_name: unsafe extern "C" fn(*mut sqlite3_stmt, c_int) -> *const c_char,
    pub column_table_name: Option<unsafe extern "C" fn(*mut sqlite3_stmt, c_int) -> *const c_char>,
    pub column_origin_name: Option<unsafe extern "C" fn(*mut sqlite3_stmt, c_int) -> *const c_char>,
    pub column_type: unsafe extern "C" fn(*mut sqlite3_stmt, c_int) -> c_int,
    pub column_int: unsafe extern "C" fn(*mut sqlite3_stmt, c_int) -> c_int,
    pub column_int64: unsafe extern "C" fn(*mut sqlite3_stmt, c_int) -> i64,
    pub column_text: unsafe extern "C" fn(*mut sqlite3_stmt, c_int) -> *const u8,
    pub create_function: unsafe extern "C" fn(*mut sqlite3, *const c_char, c_int, c_int, *mut c_void, FuncCb, FuncCb, FinalCb) -> c_int,
    pub create_collation: unsafe extern "C" fn(*mut sqlite3, *const c_char, c_int, *mut c_void, CollCb) -> c_int,
    pub result_null: unsafe extern "C" fn(*mut sqlite3_context),
    pub close_v2: unsafe extern "C" fn(*mut sqlite3) -> c_int,
    pub extended_errcode: unsafe extern "C" fn(*mut sqlite3) -> c_int,
    pub extended_result_codes: unsafe extern "C" fn(*mut sqlite3, c_int) -> c_int,
    pub busy_timeout: unsafe extern "C" fn(*mut sqlite3, c_int) -> c_int,
    pub last_insert_rowid: unsafe extern "C" fn(*mut sqlite3) -> i64,
    pub set_last_insert_rowid: Option<unsafe extern "C" fn(*mut sqlite3, i64)>,
    pub changes: unsafe extern "C" fn(*mut sqlite3) -> c_int,
    pub total_changes: unsafe extern "C" fn(*mut sqlite3) -> c_int,
    pub interrupt: unsafe extern "C" fn(*mut sqlite3),
    pub get_autocommit: unsafe extern "C" fn(*mut sqlite3) -> c_int,
    pub errstr: unsafe extern "C" fn(c_int) -> *const c_char,
    pub bind_null: unsafe extern "C" fn(*mut sqlite3_stmt, c_int) -> c_int,
    pub bind_int64: unsafe extern "C" fn(*mut sqlite3_stmt, c_int, i64) -> c_int,
    pub bind_double: unsafe extern "C" fn(*mut sqlite3_stmt, c_int, f64) -> c_int,
    pub bind_text: unsafe extern "C" fn(*mut sqlite3_stmt, c_int, *const c_char, c_int, isize) -> c_int,
    pub bind_blob: unsafe extern "C" fn(*mut sqlite3_stmt, c_int, *const c_void, c_int, isize) -> c_int,
    pub bind_parameter_index: unsafe extern "C" fn(*mut sqlite3_stmt, *const c_char) -> c_int,
    pub clear_bindings: unsafe extern "C" fn(*mut sqlite3_stmt) -> c_int,
    pub reset: unsafe extern "C" fn(*mut sqlite3_stmt) -> c_int,
    pub column_double: unsafe extern "C" fn(*mut sqlite3_stmt, c_int) -> f64,
    pub column_blob: unsafe extern "C" fn(*mut sqlite3_stmt, c_int) -> *const c_void,
    pub column_bytes: unsafe extern "C" fn(*mut sqlite3_stmt, c_int) -> c_int,
    pub stmt_readonly: unsafe extern "C" fn(*mut sqlite3_stmt) -> c_int,
    pub backup_init: unsafe extern "C" fn(*mut sqlite3, *const c_char, *mut sqlite3, *const c_char) -> *mut c_void,
    pub backup_step: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
    pub backup_finish: unsafe extern "C" fn(*mut c_void) -> c_int,
    pub create_function_v2: unsafe extern "C" fn(*mut sqlite3, *const c_char, c_int, c_int, *mut c_void, FuncCb, FuncCb, FinalCb, DestroyCb) -> c_int,
    pub create_collation_v2: unsafe extern "C" fn(*mut sqlite3, *const c_char, c_int, *mut c_void, CollCb, DestroyCb) -> c_int,
    pub user_data: unsafe extern "C" fn(*mut sqlite3_context) -> *mut c_void,
    pub value_type: unsafe extern "C" fn(*mut sqlite3_value) -> c_int,
    pub value_int64: unsafe extern "C" fn(*mut sqlite3_value) -> i64,
    pub value_double: unsafe extern "C" fn(*mut sqlite3_value) -> f64,
    pub value_text: unsafe extern "C" fn(*mut sqlite3_value) -> *const u8,
    pub value_blob: unsafe extern "C" fn(*mut sqlite3_value) -> *const c_void,
    pub value_bytes: unsafe extern "C" fn(*mut sqlite3_value) -> c_int,
    pub result_int64: unsafe extern "C" fn(*mut sqlite3_context, i64),
    pub result_double: unsafe extern "C" fn(*mut sqlite3_context, f64),
    pub result_text: unsafe extern "C" fn(*mut sqlite3_context, *const c_char, c_int, isize),
    pub result_blob: unsafe extern "C" fn(*mut sqlite3_context, *const c_void, c_int, isize),
    pub next_stmt: unsafe extern "C" fn(*mut sqlite3, *mut sqlite3_stmt) -> *mut sqlite3_stmt,
    #[allow(clippy::type_complexity)]
    pub table_column_metadata: Option<
        unsafe extern "C" fn(*mut sqlite3, *const c_char, *const c_char, *const c_char, *mut *const c_char, *mut *const c_char, *mut c_int, *mut c_int, *mut c_int) -> c_int,
    >,
}

/// The extern block of one engine: `$prefix` is what its exported names start with.
macro_rules! engine {
    ($modname:ident, $prefix:literal) => {
        mod $modname {
            use super::*;
            unsafe extern "C" {
                #[link_name = concat!($prefix, "sqlite3_libversion")]
                fn libversion() -> *const c_char;
                #[link_name = concat!($prefix, "sqlite3_libversion_number")]
                fn libversion_number() -> c_int;
                #[link_name = concat!($prefix, "sqlite3_open")]
                fn open(p: *const c_char, d: *mut *mut sqlite3) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_open_v2")]
                fn open_v2(p: *const c_char, d: *mut *mut sqlite3, f: c_int, v: *const c_char) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_close")]
                fn close(d: *mut sqlite3) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_errmsg")]
                fn errmsg(d: *mut sqlite3) -> *const c_char;
                #[link_name = concat!($prefix, "sqlite3_exec")]
                fn exec(d: *mut sqlite3, s: *const c_char, cb: ExecCb, a: *mut c_void, e: *mut *mut c_char) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_free")]
                fn free(p: *mut c_void);
                #[link_name = concat!($prefix, "sqlite3_prepare_v2")]
                fn prepare_v2(d: *mut sqlite3, s: *const c_char, n: c_int, st: *mut *mut sqlite3_stmt, t: *mut *const c_char) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_step")]
                fn step(s: *mut sqlite3_stmt) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_finalize")]
                fn finalize(s: *mut sqlite3_stmt) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_bind_parameter_count")]
                fn bind_parameter_count(s: *mut sqlite3_stmt) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_sql")]
                fn sql(s: *mut sqlite3_stmt) -> *const c_char;
                #[link_name = concat!($prefix, "sqlite3_column_count")]
                fn column_count(s: *mut sqlite3_stmt) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_column_name")]
                fn column_name(s: *mut sqlite3_stmt, i: c_int) -> *const c_char;
                #[link_name = concat!($prefix, "sqlite3_column_type")]
                fn column_type(s: *mut sqlite3_stmt, i: c_int) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_column_int")]
                fn column_int(s: *mut sqlite3_stmt, i: c_int) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_column_int64")]
                fn column_int64(s: *mut sqlite3_stmt, i: c_int) -> i64;
                #[link_name = concat!($prefix, "sqlite3_column_text")]
                fn column_text(s: *mut sqlite3_stmt, i: c_int) -> *const u8;
                #[link_name = concat!($prefix, "sqlite3_create_function")]
                fn create_function(d: *mut sqlite3, n: *const c_char, a: c_int, e: c_int, p: *mut c_void, f: FuncCb, s: FuncCb, fi: FinalCb) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_create_collation")]
                fn create_collation(d: *mut sqlite3, n: *const c_char, e: c_int, p: *mut c_void, c: CollCb) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_result_null")]
                fn result_null(c: *mut sqlite3_context);
                #[link_name = concat!($prefix, "sqlite3_close_v2")]
                fn close_v2(d: *mut sqlite3) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_extended_errcode")]
                fn extended_errcode(d: *mut sqlite3) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_extended_result_codes")]
                fn extended_result_codes(d: *mut sqlite3, on: c_int) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_busy_timeout")]
                fn busy_timeout(d: *mut sqlite3, ms: c_int) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_last_insert_rowid")]
                fn last_insert_rowid(d: *mut sqlite3) -> i64;
                #[link_name = concat!($prefix, "sqlite3_set_last_insert_rowid")]
                fn set_last_insert_rowid(d: *mut sqlite3, v: i64);
                #[link_name = concat!($prefix, "sqlite3_changes")]
                fn changes(d: *mut sqlite3) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_total_changes")]
                fn total_changes(d: *mut sqlite3) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_interrupt")]
                fn interrupt(d: *mut sqlite3);
                #[link_name = concat!($prefix, "sqlite3_get_autocommit")]
                fn get_autocommit(d: *mut sqlite3) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_errstr")]
                fn errstr(rc: c_int) -> *const c_char;
                #[link_name = concat!($prefix, "sqlite3_bind_null")]
                fn bind_null(s: *mut sqlite3_stmt, i: c_int) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_bind_int64")]
                fn bind_int64(s: *mut sqlite3_stmt, i: c_int, v: i64) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_bind_double")]
                fn bind_double(s: *mut sqlite3_stmt, i: c_int, v: f64) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_bind_text")]
                fn bind_text(s: *mut sqlite3_stmt, i: c_int, v: *const c_char, n: c_int, d: isize) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_bind_blob")]
                fn bind_blob(s: *mut sqlite3_stmt, i: c_int, v: *const c_void, n: c_int, d: isize) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_bind_parameter_index")]
                fn bind_parameter_index(s: *mut sqlite3_stmt, n: *const c_char) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_clear_bindings")]
                fn clear_bindings(s: *mut sqlite3_stmt) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_reset")]
                fn reset(s: *mut sqlite3_stmt) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_column_double")]
                fn column_double(s: *mut sqlite3_stmt, i: c_int) -> f64;
                #[link_name = concat!($prefix, "sqlite3_column_blob")]
                fn column_blob(s: *mut sqlite3_stmt, i: c_int) -> *const c_void;
                #[link_name = concat!($prefix, "sqlite3_column_bytes")]
                fn column_bytes(s: *mut sqlite3_stmt, i: c_int) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_stmt_readonly")]
                fn stmt_readonly(s: *mut sqlite3_stmt) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_backup_init")]
                fn backup_init(d: *mut sqlite3, dn: *const c_char, s: *mut sqlite3, sn: *const c_char) -> *mut c_void;
                #[link_name = concat!($prefix, "sqlite3_backup_step")]
                fn backup_step(b: *mut c_void, n: c_int) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_backup_finish")]
                fn backup_finish(b: *mut c_void) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_create_function_v2")]
                fn create_function_v2(d: *mut sqlite3, n: *const c_char, a: c_int, e: c_int, p: *mut c_void, f: FuncCb, s: FuncCb, fi: FinalCb, x: DestroyCb) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_create_collation_v2")]
                fn create_collation_v2(d: *mut sqlite3, n: *const c_char, e: c_int, p: *mut c_void, c: CollCb, x: DestroyCb) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_user_data")]
                fn user_data(c: *mut sqlite3_context) -> *mut c_void;
                #[link_name = concat!($prefix, "sqlite3_value_type")]
                fn value_type(v: *mut sqlite3_value) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_value_int64")]
                fn value_int64(v: *mut sqlite3_value) -> i64;
                #[link_name = concat!($prefix, "sqlite3_value_double")]
                fn value_double(v: *mut sqlite3_value) -> f64;
                #[link_name = concat!($prefix, "sqlite3_value_text")]
                fn value_text(v: *mut sqlite3_value) -> *const u8;
                #[link_name = concat!($prefix, "sqlite3_value_blob")]
                fn value_blob(v: *mut sqlite3_value) -> *const c_void;
                #[link_name = concat!($prefix, "sqlite3_value_bytes")]
                fn value_bytes(v: *mut sqlite3_value) -> c_int;
                #[link_name = concat!($prefix, "sqlite3_result_int64")]
                fn result_int64(c: *mut sqlite3_context, v: i64);
                #[link_name = concat!($prefix, "sqlite3_result_double")]
                fn result_double(c: *mut sqlite3_context, v: f64);
                #[link_name = concat!($prefix, "sqlite3_result_text")]
                fn result_text(c: *mut sqlite3_context, t: *const c_char, n: c_int, d: isize);
                #[link_name = concat!($prefix, "sqlite3_result_blob")]
                fn result_blob(c: *mut sqlite3_context, t: *const c_void, n: c_int, d: isize);
                #[link_name = concat!($prefix, "sqlite3_next_stmt")]
                fn next_stmt(d: *mut sqlite3, s: *mut sqlite3_stmt) -> *mut sqlite3_stmt;
            }
            #[cfg(feature = "column-metadata")]
            unsafe extern "C" {
                #[link_name = concat!($prefix, "sqlite3_column_table_name")]
                fn column_table_name(s: *mut sqlite3_stmt, i: c_int) -> *const c_char;
                #[link_name = concat!($prefix, "sqlite3_column_origin_name")]
                fn column_origin_name(s: *mut sqlite3_stmt, i: c_int) -> *const c_char;
                #[link_name = concat!($prefix, "sqlite3_table_column_metadata")]
                fn table_column_metadata(
                    d: *mut sqlite3,
                    db: *const c_char,
                    t: *const c_char,
                    c: *const c_char,
                    ty: *mut *const c_char,
                    co: *mut *const c_char,
                    nn: *mut c_int,
                    pk: *mut c_int,
                    ai: *mut c_int,
                ) -> c_int;
            }
            pub static RAW: Raw = Raw {
                libversion,
                libversion_number,
                open,
                open_v2,
                close,
                errmsg,
                exec,
                free,
                prepare_v2,
                step,
                finalize,
                bind_parameter_count,
                sql,
                column_count,
                column_name,
                #[cfg(feature = "column-metadata")]
                column_table_name: Some(column_table_name),
                #[cfg(not(feature = "column-metadata"))]
                column_table_name: None,
                #[cfg(feature = "column-metadata")]
                column_origin_name: Some(column_origin_name),
                #[cfg(not(feature = "column-metadata"))]
                column_origin_name: None,
                column_type,
                column_int,
                column_int64,
                column_text,
                create_function,
                create_collation,
                result_null,
                close_v2,
                extended_errcode,
                extended_result_codes,
                busy_timeout,
                last_insert_rowid,
                set_last_insert_rowid: Some(set_last_insert_rowid),
                changes,
                total_changes,
                interrupt,
                get_autocommit,
                errstr,
                bind_null,
                bind_int64,
                bind_double,
                bind_text,
                bind_blob,
                bind_parameter_index,
                clear_bindings,
                reset,
                column_double,
                column_blob,
                column_bytes,
                stmt_readonly,
                backup_init,
                backup_step,
                backup_finish,
                create_function_v2,
                create_collation_v2,
                user_data,
                value_type,
                value_int64,
                value_double,
                value_text,
                value_blob,
                value_bytes,
                result_int64,
                result_double,
                result_text,
                result_blob,
                next_stmt,
                #[cfg(feature = "column-metadata")]
                table_column_metadata: Some(table_column_metadata),
                #[cfg(not(feature = "column-metadata"))]
                table_column_metadata: None,
            };
        }
    };
}

#[cfg(feature = "bundled")]
engine!(bundled_engine, "");
#[cfg(feature = "android322")]
engine!(android_engine, "rdil322_");

/// An engine: its entry points.
#[derive(Debug)]
pub struct Engine {
    pub raw: &'static Raw,
}

#[cfg(feature = "bundled")]
pub static BUNDLED: Engine = Engine { raw: &bundled_engine::RAW };
#[cfg(feature = "android322")]
pub static ANDROID: Engine = Engine { raw: &android_engine::RAW };

/// A C string from SQLite as bytes; None for NULL.
///
/// # Safety
/// `p` is NULL or a NUL-terminated string SQLite keeps alive for the borrow.
unsafe fn bytes<'a>(p: *const c_char) -> Option<&'a [u8]> {
    if p.is_null() {
        None
    } else {
        // SAFETY: the caller says p is a live NUL-terminated string.
        Some(unsafe { CStr::from_ptr(p) }.to_bytes())
    }
}

/// `s` as C sees it after `.c_str()`: up to its first NUL.
fn c_text(s: &[u8]) -> CString {
    let end = s.iter().position(|&b| b == 0).unwrap_or(s.len());
    CString::new(&s[..end]).expect("no NUL before end")
}

fn lossy(b: Option<&[u8]>) -> String {
    b.map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default()
}

impl Engine {
    /// "3.51.2"
    pub fn version(&self) -> String {
        // SAFETY: sqlite3_libversion returns a static string.
        lossy(unsafe { bytes((self.raw.libversion)()) })
    }
    /// 3051002
    pub fn version_number(&self) -> i32 {
        // SAFETY: no arguments, no state.
        unsafe { (self.raw.libversion_number)() }
    }

    /// sqlite3_open: Ok, or the code and (when SQLite made a handle) its message. A
    /// failed open's handle is closed here.
    pub fn open(&'static self, path: &[u8]) -> Result<Db, (i32, String)> {
        let p = c_text(path);
        let mut db = ptr::null_mut();
        // SAFETY: p is a valid C string; db receives a handle (or NULL).
        let rc = unsafe { (self.raw.open)(p.as_ptr(), &mut db) };
        self.opened(rc, db)
    }

    /// sqlite3_open_v2 with `flags` and the default VFS.
    pub fn open_v2(&'static self, path: &[u8], flags: i32) -> Result<Db, (i32, String)> {
        let p = c_text(path);
        let mut db = ptr::null_mut();
        // SAFETY: as open(), with a NULL VFS name (the default).
        let rc = unsafe { (self.raw.open_v2)(p.as_ptr(), &mut db, flags, ptr::null()) };
        self.opened(rc, db)
    }

    fn opened(&'static self, rc: i32, db: *mut sqlite3) -> Result<Db, (i32, String)> {
        let d = Db { e: self, db };
        if rc != SQLITE_OK {
            let msg = if db.is_null() { String::new() } else { d.errmsg() };
            return Err((rc, msg)); // d closes it
        }
        Ok(d)
    }
}

/// A connection; closed when dropped.
#[derive(Debug)]
pub struct Db {
    e: &'static Engine,
    db: *mut sqlite3,
}

impl Drop for Db {
    fn drop(&mut self) {
        if !self.db.is_null() {
            // SAFETY: db is this wrapper's own handle; every Stmt borrowing it is gone.
            unsafe { (self.e.raw.close)(self.db) };
        }
    }
}

/// dilc's stub_collation: bytes compared, the shorter first on a tie.
unsafe extern "C" fn stub_collation(_: *mut c_void, an: c_int, a: *const c_void, bn: c_int, b: *const c_void) -> c_int {
    let n = an.min(bn).max(0) as usize;
    // SAFETY: SQLite passes two buffers of an and bn bytes.
    let (x, y) = unsafe { (std::slice::from_raw_parts(a as *const u8, n), std::slice::from_raw_parts(b as *const u8, n)) };
    match x.cmp(y) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Greater => 1,
        std::cmp::Ordering::Equal => an - bn,
    }
}

/// What table_column_metadata says of a column.
#[derive(Clone, Debug, Default)]
pub struct ColumnMeta {
    pub data_type: String,
    pub coll_seq: String,
    pub not_null: bool,
    pub primary_key: bool,
    pub autoinc: bool,
}

impl Db {
    pub fn engine(&self) -> &'static Engine {
        self.e
    }

    /// sqlite3_errmsg, as its bytes
    pub fn errmsg_bytes(&self) -> Vec<u8> {
        // SAFETY: db is live; the message lives until the next call on it.
        unsafe { bytes((self.e.raw.errmsg)(self.db)) }.unwrap_or_default().to_vec()
    }

    /// sqlite3_errmsg
    pub fn errmsg(&self) -> String {
        // SAFETY: db is live; the message lives until the next call on it.
        lossy(unsafe { bytes((self.e.raw.errmsg)(self.db)) })
    }

    /// sqlite3_exec with no callback: Ok, or the code and the message exec wrote (None
    /// when it wrote none).
    pub fn exec(&self, sql: &[u8]) -> Result<(), (i32, Option<String>)> {
        let s = c_text(sql);
        let mut err: *mut c_char = ptr::null_mut();
        // SAFETY: db is live, s a valid C string, err receives a message SQLite allocated.
        let rc = unsafe { (self.e.raw.exec)(self.db, s.as_ptr(), None, ptr::null_mut(), &mut err) };
        // SAFETY: err is NULL or SQLite's own string.
        let msg = unsafe { bytes(err) }.map(|b| String::from_utf8_lossy(b).into_owned());
        if !err.is_null() {
            // SAFETY: err was allocated by this engine's sqlite3_malloc.
            unsafe { (self.e.raw.free)(err as *mut c_void) };
        }
        if rc == SQLITE_OK { Ok(()) } else { Err((rc, msg)) }
    }

    /// sqlite3_prepare_v2 of `sql` (up to its first NUL): the statement, or the code. A
    /// statement of nothing but space and comments prepares to None.
    pub fn prepare(&self, sql: &[u8]) -> Result<Option<Stmt<'_>>, i32> {
        self.prepare_tail(sql).map(|(st, _)| st)
    }

    /// The same, with where the first statement ends: the byte offset of SQLite's `tail`
    /// into `sql`.
    pub fn prepare_tail(&self, sql: &[u8]) -> Result<(Option<Stmt<'_>>, usize), i32> {
        let s = c_text(sql);
        let mut st = ptr::null_mut();
        let mut tail: *const c_char = ptr::null();
        // SAFETY: db is live, s a valid C string; st receives the statement or NULL, tail a
        // pointer into s.
        let rc = unsafe { (self.e.raw.prepare_v2)(self.db, s.as_ptr(), -1, &mut st, &mut tail) };
        let stmt = if st.is_null() { None } else { Some(Stmt { e: self.e, st, _db: PhantomData }) };
        if rc != SQLITE_OK {
            return Err(rc); // stmt (if any) finalizes
        }
        let at = if tail.is_null() { s.as_bytes().len() } else { tail as usize - s.as_ptr() as usize };
        Ok((stmt, at))
    }

    /// A function of `name` taking `nargs` that answers NULL: what the check registers for
    /// the app's own functions, so a query calling one prepares.
    pub fn create_null_function(&self, name: &str, nargs: i32) -> i32 {
        let n = c_text(name.as_bytes());
        // SAFETY: db is live; the callback ignores its arguments.
        unsafe { (self.e.raw.create_function)(self.db, n.as_ptr(), nargs, SQLITE_UTF8, ptr::null_mut(), Some(null_result_for(self.e)), None, None) }
    }

    /// A collation of `name` comparing bytes (dilc's stub_collation).
    pub fn create_byte_collation(&self, name: &str) -> i32 {
        let n = c_text(name.as_bytes());
        // SAFETY: db is live; the comparison reads only the buffers it is given.
        unsafe { (self.e.raw.create_collation)(self.db, n.as_ptr(), SQLITE_UTF8, ptr::null_mut(), Some(stub_collation)) }
    }

    /// sqlite3_table_column_metadata in database `schema` (None: every attached one, as a
    /// NULL name asks): the column's facts, or the code. Needs `column-metadata`.
    pub fn table_column_metadata(&self, schema: Option<&str>, table: &str, column: &str) -> Result<ColumnMeta, i32> {
        let f = self.e.raw.table_column_metadata.expect("built with column-metadata");
        let (t, c) = (c_text(table.as_bytes()), c_text(column.as_bytes()));
        let m = schema.map(|m| c_text(m.as_bytes()));
        let (mut ty, mut co) = (ptr::null(), ptr::null());
        let (mut nn, mut pk, mut ai) = (0, 0, 0);
        // SAFETY: db is live, the names valid C strings, the outputs ours.
        let rc = unsafe { f(self.db, m.as_ref().map_or(ptr::null(), |m| m.as_ptr()), t.as_ptr(), c.as_ptr(), &mut ty, &mut co, &mut nn, &mut pk, &mut ai) };
        if rc != SQLITE_OK {
            return Err(rc);
        }
        // SAFETY: ty and co are NULL or strings SQLite keeps until the next call.
        let (ty, co) = unsafe { (lossy(bytes(ty)), lossy(bytes(co))) };
        Ok(ColumnMeta { data_type: ty, coll_seq: co, not_null: nn != 0, primary_key: pk != 0, autoinc: ai != 0 })
    }
}

/// The NULL-answering callback for an engine: each engine's result_null, since a context
/// from one may only go back to the same one.
fn null_result_for(e: &'static Engine) -> unsafe extern "C" fn(*mut sqlite3_context, c_int, *mut *mut sqlite3_value) {
    #[cfg(feature = "android322")]
    if std::ptr::eq(e, &ANDROID) {
        return null_android;
    }
    let _ = e;
    null_bundled
}

unsafe extern "C" fn null_bundled(ctx: *mut sqlite3_context, _: c_int, _: *mut *mut sqlite3_value) {
    #[cfg(feature = "bundled")]
    // SAFETY: a context the bundled engine passed in.
    unsafe {
        (BUNDLED.raw.result_null)(ctx)
    };
    let _ = ctx;
}

#[cfg(feature = "android322")]
unsafe extern "C" fn null_android(ctx: *mut sqlite3_context, _: c_int, _: *mut *mut sqlite3_value) {
    // SAFETY: a context the 3.22 engine passed in.
    unsafe { (ANDROID.raw.result_null)(ctx) };
}

/// A prepared statement; finalized when dropped.
#[derive(Debug)]
pub struct Stmt<'d> {
    e: &'static Engine,
    st: *mut sqlite3_stmt,
    _db: PhantomData<&'d Db>,
}

impl Drop for Stmt<'_> {
    fn drop(&mut self) {
        // SAFETY: st is this wrapper's own statement, its connection still open.
        unsafe { (self.e.raw.finalize)(self.st) };
    }
}

impl Stmt<'_> {
    /// sqlite3_step: SQLITE_ROW, SQLITE_DONE or an error code.
    pub fn step(&mut self) -> i32 {
        // SAFETY: st is live.
        unsafe { (self.e.raw.step)(self.st) }
    }
    pub fn bind_parameter_count(&self) -> i32 {
        // SAFETY: st is live.
        unsafe { (self.e.raw.bind_parameter_count)(self.st) }
    }
    /// The statement's text, through its own engine.
    pub fn sql(&self) -> Vec<u8> {
        // SAFETY: st is live; the text lives as long as it.
        unsafe { bytes((self.e.raw.sql)(self.st)) }.unwrap_or_default().to_vec()
    }
    pub fn column_count(&self) -> i32 {
        // SAFETY: st is live.
        unsafe { (self.e.raw.column_count)(self.st) }
    }
    pub fn column_name(&self, i: i32) -> Option<String> {
        // SAFETY: st is live; the name lives until the statement changes.
        unsafe { bytes((self.e.raw.column_name)(self.st, i)) }.map(|b| String::from_utf8_lossy(b).into_owned())
    }
    /// Needs `column-metadata`.
    pub fn column_table_name(&self, i: i32) -> Option<String> {
        let f = self.e.raw.column_table_name.expect("built with column-metadata");
        // SAFETY: st is live.
        unsafe { bytes(f(self.st, i)) }.map(|b| String::from_utf8_lossy(b).into_owned())
    }
    /// Needs `column-metadata`.
    pub fn column_origin_name(&self, i: i32) -> Option<String> {
        let f = self.e.raw.column_origin_name.expect("built with column-metadata");
        // SAFETY: st is live.
        unsafe { bytes(f(self.st, i)) }.map(|b| String::from_utf8_lossy(b).into_owned())
    }
    pub fn column_type(&self, i: i32) -> i32 {
        // SAFETY: st is live.
        unsafe { (self.e.raw.column_type)(self.st, i) }
    }
    pub fn column_int(&self, i: i32) -> i32 {
        // SAFETY: st is live.
        unsafe { (self.e.raw.column_int)(self.st, i) }
    }
    pub fn column_int64(&self, i: i32) -> i64 {
        // SAFETY: st is live.
        unsafe { (self.e.raw.column_int64)(self.st, i) }
    }
    /// The column's text (None for NULL).
    pub fn column_text(&self, i: i32) -> Option<Vec<u8>> {
        // SAFETY: st is live; the text lives until the next step.
        let p = unsafe { (self.e.raw.column_text)(self.st, i) };
        // SAFETY: p is NULL or a NUL-terminated string.
        unsafe { bytes(p as *const c_char) }.map(|b| b.to_vec())
    }
}

// ---- the runtime's connection and statements (rdil-sql, R14b) ----------------------------
//
// DIL's dil::sql::Database and Statement are movable and independent: a statement may be
// kept (a cached query) while its connection is open, and a connection is shared with the
// .qry worker. So the runtime's are owned: a [`Conn`] is opened SQLITE_OPEN_FULLMUTEX (any
// thread may call it) and shared through an Arc, and an [`OwnedStmt`] holds that Arc, so the
// connection outlives every statement of it. close_v2 lets a statement still alive keep the
// connection until it is finalized.

/// SQLITE_TRANSIENT: SQLite copies what is bound.
const TRANSIENT: isize = -1;
pub const SQLITE_OPEN_FULLMUTEX: i32 = 0x0001_0000;

/// An open connection.
#[derive(Debug)]
pub struct Conn {
    e: &'static Engine,
    db: *mut sqlite3,
}

// SAFETY: the connection is opened SQLITE_OPEN_FULLMUTEX (open() adds it): SQLite serializes
// every call on it, from any thread.
unsafe impl Send for Conn {}
// SAFETY: as above.
unsafe impl Sync for Conn {}

impl Drop for Conn {
    fn drop(&mut self) {
        // SAFETY: the connection's own handle; close_v2 waits for statements still alive.
        unsafe { (self.e.raw.close_v2)(self.db) };
    }
}

impl Engine {
    /// sqlite3_open_v2 in serialized mode: the connection, or the code and the message.
    pub fn connect(&'static self, path: &str, flags: i32) -> Result<Conn, (i32, String)> {
        let p = c_text(path.as_bytes());
        let mut db = ptr::null_mut();
        // SAFETY: a valid C string; db receives a handle or NULL.
        let rc = unsafe { (self.raw.open_v2)(p.as_ptr(), &mut db, flags | SQLITE_OPEN_FULLMUTEX, ptr::null()) };
        if rc != SQLITE_OK {
            let msg = if db.is_null() {
                self.errstr(rc)
            } else {
                // SAFETY: the failed handle has the message; it is closed right after.
                let m = lossy(unsafe { bytes((self.raw.errmsg)(db)) });
                // SAFETY: as above.
                unsafe { (self.raw.close_v2)(db) };
                m
            };
            return Err((rc, msg));
        }
        Ok(Conn { e: self, db })
    }

    /// SQLite's text for a result code.
    pub fn errstr(&self, rc: i32) -> String {
        // SAFETY: a static string for any code.
        lossy(unsafe { bytes((self.raw.errstr)(rc)) })
    }
}

impl Conn {
    pub fn engine(&self) -> &'static Engine {
        self.e
    }

    /// The statements prepared on the connection and not finalized yet.
    pub fn live_statements(&self) -> i32 {
        let mut n = 0;
        let mut s = ptr::null_mut();
        loop {
            // SAFETY: a live connection; s is NULL or a statement it just handed out.
            s = unsafe { (self.e.raw.next_stmt)(self.db, s) };
            if s.is_null() {
                return n;
            }
            n += 1;
        }
    }

    /// An SQL function of the app's (sqlite3_create_function_v2): `f` is handed the
    /// arguments and answers the result; SQLite drops it with the connection or when the
    /// name is registered again. `nargs` -1: any number.
    pub fn create_function(&self, name: &str, nargs: i32, f: AppFn) -> i32 {
        let n = c_text(name.as_bytes());
        let data = Box::into_raw(Box::new(AppFunction { f }));
        // SAFETY: db is live; data is a Box SQLite hands back to app_function and frees
        // through drop_app_function (also when registering fails).
        unsafe { (self.e.raw.create_function_v2)(self.db, n.as_ptr(), nargs, SQLITE_UTF8, data.cast(), Some(app_function_for(self.e)), None, None, Some(drop_app_function)) }
    }

    /// A collation of the app's (sqlite3_create_collation_v2), comparing the two texts'
    /// bytes.
    pub fn create_collation(&self, name: &str, f: AppCollation) -> i32 {
        let n = c_text(name.as_bytes());
        let data = Box::into_raw(Box::new(f));
        // SAFETY: db is live; data is a Box SQLite hands back to app_collation and frees
        // through drop_app_collation. (On failure SQLite does not call the destructor of a
        // collation: it is freed here.)
        let rc = unsafe { (self.e.raw.create_collation_v2)(self.db, n.as_ptr(), SQLITE_UTF8, data.cast(), Some(app_collation), Some(drop_app_collation)) };
        if rc != SQLITE_OK {
            // SAFETY: not taken by SQLite.
            drop(unsafe { Box::from_raw(data) });
        }
        rc
    }
    pub fn errmsg(&self) -> String {
        // SAFETY: a live connection; the message lives until its next call.
        lossy(unsafe { bytes((self.e.raw.errmsg)(self.db)) })
    }
    pub fn extended_errcode(&self) -> i32 {
        // SAFETY: a live connection.
        unsafe { (self.e.raw.extended_errcode)(self.db) }
    }
    pub fn extended_result_codes(&self, on: bool) {
        // SAFETY: a live connection.
        unsafe { (self.e.raw.extended_result_codes)(self.db, on as c_int) };
    }
    pub fn busy_timeout(&self, ms: i32) {
        // SAFETY: a live connection.
        unsafe { (self.e.raw.busy_timeout)(self.db, ms) };
    }
    pub fn last_insert_rowid(&self) -> i64 {
        // SAFETY: a live connection.
        unsafe { (self.e.raw.last_insert_rowid)(self.db) }
    }
    /// sqlite3_set_last_insert_rowid(0); without it, a statement that sets it to 0.
    pub fn forget_last_insert_rowid(&self) -> bool {
        match self.e.raw.set_last_insert_rowid {
            // SAFETY: a live connection.
            Some(f) => unsafe { f(self.db, 0) },
            None => return false,
        }
        true
    }
    pub fn changes(&self) -> i32 {
        // SAFETY: a live connection.
        unsafe { (self.e.raw.changes)(self.db) }
    }
    pub fn total_changes(&self) -> i64 {
        // SAFETY: a live connection.
        unsafe { (self.e.raw.total_changes)(self.db) as i64 }
    }
    /// From any thread.
    pub fn interrupt(&self) {
        // SAFETY: a live connection; interrupt is safe from another thread.
        unsafe { (self.e.raw.interrupt)(self.db) };
    }
    pub fn autocommit(&self) -> bool {
        // SAFETY: a live connection.
        unsafe { (self.e.raw.get_autocommit)(self.db) != 0 }
    }
    /// sqlite3_exec with no callback.
    pub fn exec(&self, sql: &str) -> Result<(), (i32, String)> {
        let s = c_text(sql.as_bytes());
        let mut err: *mut c_char = ptr::null_mut();
        // SAFETY: a live connection, a valid C string; err receives SQLite's own message.
        let rc = unsafe { (self.e.raw.exec)(self.db, s.as_ptr(), None, ptr::null_mut(), &mut err) };
        // SAFETY: err is NULL or SQLite's string.
        let msg = unsafe { bytes(err) }.map(|b| String::from_utf8_lossy(b).into_owned());
        if !err.is_null() {
            // SAFETY: allocated by this engine.
            unsafe { (self.e.raw.free)(err as *mut c_void) };
        }
        if rc == SQLITE_OK { Ok(()) } else { Err((rc, msg.unwrap_or_else(|| self.errmsg()))) }
    }
    /// The first statement of `sql`; Ok(None) for nothing but space and comments.
    pub fn prepare(self: &std::sync::Arc<Conn>, sql: &str) -> Result<Option<OwnedStmt>, i32> {
        let mut st = ptr::null_mut();
        // SAFETY: a live connection; the text and its length; st receives the statement.
        let rc = unsafe { (self.e.raw.prepare_v2)(self.db, sql.as_ptr() as *const c_char, sql.len() as c_int, &mut st, ptr::null_mut()) };
        let stmt = (!st.is_null()).then(|| OwnedStmt { c: self.clone(), st });
        if rc != SQLITE_OK {
            return Err(rc);
        }
        Ok(stmt)
    }
    /// Copies the whole database into `dest` (a file path): Ok, or the code and the message.
    pub fn backup_to(&self, dest: &Conn) -> Result<(), (i32, String)> {
        let main = c_text(b"main");
        // SAFETY: two live connections of the same engine; the backup is finished below.
        unsafe {
            let b = (self.e.raw.backup_init)(dest.db, main.as_ptr(), self.db, main.as_ptr());
            if b.is_null() {
                return Err((dest.extended_errcode() & 0xFF, dest.errmsg()));
            }
            let step = (self.e.raw.backup_step)(b, -1);
            let fin = (self.e.raw.backup_finish)(b);
            if step != SQLITE_DONE {
                return Err((step & 0xFF, self.e.errstr(step)));
            }
            if fin != SQLITE_OK {
                return Err((fin & 0xFF, dest.errmsg()));
            }
        }
        Ok(())
    }
}

/// A statement that keeps its connection alive.
#[derive(Debug)]
pub struct OwnedStmt {
    c: std::sync::Arc<Conn>,
    st: *mut sqlite3_stmt,
}

// SAFETY: its connection is serialized (Conn), and a statement is used by one thread at a
// time (it is not Sync).
unsafe impl Send for OwnedStmt {}

impl Drop for OwnedStmt {
    fn drop(&mut self) {
        // SAFETY: the statement's own handle, its connection alive (the Arc).
        unsafe { (self.c.e.raw.finalize)(self.st) };
    }
}

impl OwnedStmt {
    fn r(&self) -> &'static Raw {
        self.c.e.raw
    }
    pub fn conn(&self) -> &std::sync::Arc<Conn> {
        &self.c
    }
    pub fn step(&mut self) -> i32 {
        // SAFETY: a live statement.
        unsafe { (self.r().step)(self.st) }
    }
    pub fn reset(&mut self) -> i32 {
        // SAFETY: a live statement.
        unsafe { (self.r().reset)(self.st) }
    }
    pub fn clear_bindings(&mut self) {
        // SAFETY: a live statement.
        unsafe { (self.r().clear_bindings)(self.st) };
    }
    pub fn readonly(&self) -> bool {
        // SAFETY: a live statement.
        unsafe { (self.r().stmt_readonly)(self.st) != 0 }
    }
    pub fn bind_null(&mut self, i: i32) -> i32 {
        // SAFETY: a live statement; SQLite checks the index.
        unsafe { (self.r().bind_null)(self.st, i) }
    }
    pub fn bind_int(&mut self, i: i32, v: i64) -> i32 {
        // SAFETY: as above.
        unsafe { (self.r().bind_int64)(self.st, i, v) }
    }
    pub fn bind_real(&mut self, i: i32, v: f64) -> i32 {
        // SAFETY: as above.
        unsafe { (self.r().bind_double)(self.st, i, v) }
    }
    pub fn bind_text(&mut self, i: i32, v: &str) -> i32 {
        // SAFETY: as above; SQLite copies the bytes (SQLITE_TRANSIENT).
        unsafe { (self.r().bind_text)(self.st, i, v.as_ptr() as *const c_char, v.len() as c_int, TRANSIENT) }
    }
    pub fn bind_blob(&mut self, i: i32, v: &[u8]) -> i32 {
        // SAFETY: as above; SQLite copies the bytes.
        unsafe { (self.r().bind_blob)(self.st, i, v.as_ptr() as *const c_void, v.len() as c_int, TRANSIENT) }
    }
    /// 0 when the statement has no parameter of that name.
    pub fn parameter_index(&self, name: &str) -> i32 {
        let n = c_text(name.as_bytes());
        // SAFETY: a live statement, a valid C string.
        unsafe { (self.r().bind_parameter_index)(self.st, n.as_ptr()) }
    }
    pub fn parameter_count(&self) -> i32 {
        // SAFETY: a live statement.
        unsafe { (self.r().bind_parameter_count)(self.st) }
    }
    pub fn column_count(&self) -> i32 {
        // SAFETY: a live statement.
        unsafe { (self.r().column_count)(self.st) }
    }
    pub fn column_name(&self, i: i32) -> Option<String> {
        // SAFETY: a live statement; the name lives until it changes.
        unsafe { bytes((self.r().column_name)(self.st, i)) }.map(|b| String::from_utf8_lossy(b).into_owned())
    }
    pub fn column_type(&self, i: i32) -> i32 {
        // SAFETY: a live statement.
        unsafe { (self.r().column_type)(self.st, i) }
    }
    pub fn column_int64(&self, i: i32) -> i64 {
        // SAFETY: a live statement.
        unsafe { (self.r().column_int64)(self.st, i) }
    }
    pub fn column_double(&self, i: i32) -> f64 {
        // SAFETY: a live statement.
        unsafe { (self.r().column_double)(self.st, i) }
    }
    /// The column's text as its bytes (empty for NULL).
    pub fn column_text(&self, i: i32) -> Vec<u8> {
        // SAFETY: a live statement; the text and its length are read before anything else
        // touches the row.
        unsafe {
            let p = (self.r().column_text)(self.st, i);
            let n = (self.r().column_bytes)(self.st, i).max(0) as usize;
            if p.is_null() { Vec::new() } else { std::slice::from_raw_parts(p, n).to_vec() }
        }
    }
    pub fn column_blob(&self, i: i32) -> Vec<u8> {
        // SAFETY: as column_text.
        unsafe {
            let p = (self.r().column_blob)(self.st, i) as *const u8;
            let n = (self.r().column_bytes)(self.st, i).max(0) as usize;
            if p.is_null() { Vec::new() } else { std::slice::from_raw_parts(p, n).to_vec() }
        }
    }
    pub fn sql(&self) -> String {
        // SAFETY: a live statement; its text lives as long as it.
        lossy(unsafe { bytes((self.r().sql)(self.st)) })
    }
}

/// An SQL value, as a function of the app's sees an argument and answers.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Int(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

/// A collation of the app's: the order of two texts' bytes.
pub type AppCollation = Box<dyn Fn(&[u8], &[u8]) -> std::cmp::Ordering + Send + Sync>;

/// An SQL function of the app's: the arguments to the result.
pub type AppFn = Box<dyn Fn(&[Value]) -> Value + Send + Sync>;

struct AppFunction {
    f: AppFn,
}


/// A call of an app function, on the engine whose connection registered it.
///
/// # Safety
/// SQLite passes the context of a function registered by create_function with an
/// AppFunction as its data; argv holds argc live values for the call.
unsafe fn app_function_on(raw: &Raw, ctx: *mut sqlite3_context, argc: c_int, argv: *mut *mut sqlite3_value) {
    // SAFETY: as the caller says.
    unsafe {
        let app = &*((raw.user_data)(ctx) as *const AppFunction);
        let mut args = Vec::with_capacity(argc.max(0) as usize);
        for i in 0..argc.max(0) as usize {
            let v = *argv.add(i);
            args.push(match (raw.value_type)(v) {
                SQLITE_INTEGER => Value::Int((raw.value_int64)(v)),
                SQLITE_FLOAT => Value::Real((raw.value_double)(v)),
                SQLITE_TEXT => {
                    let p = (raw.value_text)(v);
                    let n = (raw.value_bytes)(v).max(0) as usize;
                    Value::Text(if p.is_null() { String::new() } else { String::from_utf8_lossy(std::slice::from_raw_parts(p, n)).into_owned() })
                }
                SQLITE_BLOB => {
                    let p = (raw.value_blob)(v) as *const u8;
                    let n = (raw.value_bytes)(v).max(0) as usize;
                    Value::Blob(if p.is_null() { Vec::new() } else { std::slice::from_raw_parts(p, n).to_vec() })
                }
                _ => Value::Null,
            });
        }
        match (app.f)(&args) {
            Value::Null => (raw.result_null)(ctx),
            Value::Int(i) => (raw.result_int64)(ctx, i),
            Value::Real(r) => (raw.result_double)(ctx, r),
            Value::Text(t) => (raw.result_text)(ctx, t.as_ptr().cast(), t.len() as c_int, TRANSIENT),
            Value::Blob(b) => (raw.result_blob)(ctx, b.as_ptr().cast(), b.len() as c_int, TRANSIENT),
        }
    }
}

#[cfg(feature = "bundled")]
unsafe extern "C" fn app_function_bundled(ctx: *mut sqlite3_context, argc: c_int, argv: *mut *mut sqlite3_value) {
    // SAFETY: registered on a bundled connection; SQLite's own arguments.
    unsafe { app_function_on(BUNDLED.raw, ctx, argc, argv) }
}

#[cfg(feature = "android322")]
unsafe extern "C" fn app_function_android(ctx: *mut sqlite3_context, argc: c_int, argv: *mut *mut sqlite3_value) {
    // SAFETY: registered on an android322 connection; SQLite's own arguments.
    unsafe { app_function_on(ANDROID.raw, ctx, argc, argv) }
}

fn app_function_for(e: &'static Engine) -> unsafe extern "C" fn(*mut sqlite3_context, c_int, *mut *mut sqlite3_value) {
    #[cfg(feature = "android322")]
    if std::ptr::eq(e, &ANDROID) {
        return app_function_android;
    }
    let _ = e;
    #[cfg(feature = "bundled")]
    return app_function_bundled;
    #[cfg(not(feature = "bundled"))]
    unreachable!("an engine is built")
}

unsafe extern "C" fn drop_app_function(p: *mut c_void) {
    // SAFETY: the Box create_function leaked.
    drop(unsafe { Box::from_raw(p as *mut AppFunction) });
}

unsafe extern "C" fn app_collation(p: *mut c_void, an: c_int, a: *const c_void, bn: c_int, b: *const c_void) -> c_int {
    // SAFETY: p is the AppCollation create_collation leaked; a and b are buffers of an and
    // bn bytes.
    unsafe {
        let f = &*(p as *const AppCollation);
        let x = if a.is_null() { &[][..] } else { std::slice::from_raw_parts(a as *const u8, an.max(0) as usize) };
        let y = if b.is_null() { &[][..] } else { std::slice::from_raw_parts(b as *const u8, bn.max(0) as usize) };
        match f(x, y) {
            std::cmp::Ordering::Less => -1,
            std::cmp::Ordering::Equal => 0,
            std::cmp::Ordering::Greater => 1,
        }
    }
}

unsafe extern "C" fn drop_app_collation(p: *mut c_void) {
    // SAFETY: the Box create_collation leaked.
    drop(unsafe { Box::from_raw(p as *mut AppCollation) });
}
