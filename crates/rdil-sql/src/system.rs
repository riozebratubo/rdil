//! rdil-sql on Android's own SQLite (DIL's dil_sql_system.cpp): the feature
//! `system`, on Android. java/dil/DilSql.java is the Java half and has the layout of the
//! buffer read here.
//!
//! The same surface as the subset of rdil_sqlite lib.rs uses (Conn, OwnedStmt, the codes),
//! so lib.rs reads `lite::` either way:
//!
//!   * a Conn is a DilSql instance, one SQLiteDatabase on one connection;
//!   * an OwnedStmt is its SQL and its bindings, kept here. Each run sends the bindings in
//!     one byte[] and gets an answer -- the counters, a failure, or a batch of rows -- in
//!     the connection's direct buffer, which is copied into the statement (two statements
//!     may be read at once);
//!   * what SQLite would say about a statement before running it -- its kind, its
//!     parameters and their numbers, where it ends -- comes from a small scanner below, by
//!     SQLite's own rules, since Android answers none of it.
//!
//! Every JNI call may be on a worker thread the VM did not start (the .qry worker's):
//! rdil-sys's Env::here() attaches it, and every local reference is an Obj that deletes
//! itself.

use rdil_sys::android::jni::{take_thrown, Env, Global, Obj, Ref, Val};
use std::cell::RefCell;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

pub const SQLITE_OK: i32 = 0;
pub const SQLITE_ROW: i32 = 100;
pub const SQLITE_DONE: i32 = 101;
pub const SQLITE_INTEGER: i32 = 1;
pub const SQLITE_FLOAT: i32 = 2;
pub const SQLITE_TEXT: i32 = 3;
pub const SQLITE_BLOB: i32 = 4;
pub const SQLITE_NULL: i32 = 5;

use crate::code;

/// DilSql.java as dex (build.rs), or empty when there was no JDK.
static SQL_DEX: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/sql.dex"));

//-----------------------------------------------------------------------------
// The buffer DilSql answers in (DilSql.java has the layout)
//-----------------------------------------------------------------------------

const HEADER: usize = 64;
const OFF_STATUS: usize = 0;
const OFF_CODE: usize = 4;
const OFF_ROWS: usize = 8;
const OFF_MORE: usize = 12;
const OFF_COLUMNS: usize = 16;
const OFF_REPLACED: usize = 20;
const OFF_CHANGES: usize = 24;
const OFF_TOTAL: usize = 32;
const OFF_ROWID: usize = 40;
const OFF_COUNTED: usize = 48;
const OFF_ROWID_SET: usize = 52;

fn i32_at(p: &[u8], off: usize) -> i32 {
    p.get(off..off + 4).map_or(0, |b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn i64_at(p: &[u8], off: usize) -> i64 {
    p.get(off..off + 8).map_or(0, |b| i64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
}

/// What a statement is, as DilSql.java's KIND_* say. INSERT is sent for a write whose verb
/// is INSERT or REPLACE (Shape::inserts); a Shape never holds it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Kind {
    Read = 0,
    Rows = 1,
    Write = 2,
    #[default]
    Exec = 3,
}
const KIND_INSERT: i32 = 4;

//-----------------------------------------------------------------------------
// DilSql, looked up once a process (asked again while there is no activity yet)
//-----------------------------------------------------------------------------

fn class(env: &Env) -> Option<Obj> {
    static CLS: OnceLock<Mutex<Option<Option<Global>>>> = OnceLock::new();
    let m = CLS.get_or_init(Default::default);
    let mut c = m.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(g) = &*c {
        return g.as_ref().and_then(|g| env.local(g));
    }
    let a = rdil_sys::android::glue::activity()?; // no activity yet: asked again later
    if SQL_DEX.is_empty() {
        *c = Some(None);
        return None;
    }
    let cls = env.dex_class(&a.object, a.sdk, SQL_DEX, "dil.DilSql", "dil_sql.dex");
    *c = Some(cls.as_ref().and_then(|cl| env.global(cl)));
    cls
}

fn env() -> Option<Env> {
    Env::here()
}

/// A call the Java side did not catch (it catches everything SQLite throws: this is the
/// VM's own -- out of memory, a missing method).
fn vm_threw() -> bool {
    take_thrown().is_some()
}

const RUN: &std::ffi::CStr = c"(ILjava/lang/String;[BI)Ldil/DilSql$Run;";
const RUN_COMPILED: &std::ffi::CStr = c"(ILandroid/database/sqlite/SQLiteStatement;[BI)V";
const ON_RUN: &std::ffi::CStr = c"(Ldil/DilSql$Run;)V";

//-----------------------------------------------------------------------------
// A statement, as SQLite would read it
//-----------------------------------------------------------------------------
//
// Enough of SQLite's tokenizer to find a statement's first word (and, after a WITH clause,
// its verb), its parameters, and its end: strings, quoted names, comments and blobs are
// skipped whole, so nothing inside them counts.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum TokK {
    #[default]
    End,
    Word,
    Param,
    Semi,
    Open,
    Close,
    Other,
}

#[derive(Clone, Copy, Debug, Default)]
struct Tok {
    k: TokK,
    at: usize,
    len: usize,
}

fn ident_char(c: u8) -> bool {
    c == b'_' || c == b'$' || c.is_ascii_alphanumeric() || c >= 0x80
}

fn next_tok(s: &[u8], i: &mut usize) -> Tok {
    let n = s.len();
    loop {
        while *i < n && matches!(s[*i], b' ' | b'\t' | b'\n' | b'\r' | 0x0c) {
            *i += 1;
        }
        if *i + 1 < n && s[*i] == b'-' && s[*i + 1] == b'-' {
            while *i < n && s[*i] != b'\n' {
                *i += 1;
            }
            continue;
        }
        if *i + 1 < n && s[*i] == b'/' && s[*i + 1] == b'*' {
            *i += 2;
            while *i + 1 < n && !(s[*i] == b'*' && s[*i + 1] == b'/') {
                *i += 1;
            }
            *i = if *i + 1 < n { *i + 2 } else { n };
            continue;
        }
        break;
    }
    let mut t = Tok { at: *i, ..Tok::default() };
    if *i >= n {
        return t;
    }
    let c = s[*i];
    let quoted = |i: &mut usize, close: u8| {
        *i += 1;
        while *i < n {
            if s[*i] == close {
                if close != b']' && *i + 1 < n && s[*i + 1] == close {
                    *i += 2;
                    continue;
                }
                *i += 1;
                break;
            }
            *i += 1;
        }
    };
    if c == b'\'' || c == b'"' || c == b'`' {
        quoted(i, c);
        t.k = TokK::Other;
    } else if c == b'[' {
        quoted(i, b']');
        t.k = TokK::Other;
    } else if (c == b'x' || c == b'X') && *i + 1 < n && s[*i + 1] == b'\'' {
        *i += 1;
        quoted(i, b'\'');
        t.k = TokK::Other;
    } else if c == b'?' {
        *i += 1;
        while *i < n && s[*i].is_ascii_digit() {
            *i += 1;
        }
        t.k = TokK::Param;
    } else if c == b':' || c == b'@' || c == b'$' {
        *i += 1;
        while *i < n && ident_char(s[*i]) {
            *i += 1;
        }
        t.k = if *i - t.at > 1 { TokK::Param } else { TokK::Other };
    } else if c == b';' {
        *i += 1;
        t.k = TokK::Semi;
    } else if c == b'(' {
        *i += 1;
        t.k = TokK::Open;
    } else if c == b')' {
        *i += 1;
        t.k = TokK::Close;
    } else if ident_char(c) && !c.is_ascii_digit() {
        while *i < n && ident_char(s[*i]) {
            *i += 1;
        }
        t.k = TokK::Word;
    } else if c.is_ascii_digit() {
        while *i < n && (ident_char(s[*i]) || s[*i] == b'.') {
            *i += 1;
        }
        t.k = TokK::Other;
    } else {
        *i += 1;
        t.k = TokK::Other;
    }
    t.len = *i - t.at;
    t
}

fn is_word(s: &[u8], t: &Tok, w: &str) -> bool {
    t.k == TokK::Word && t.len == w.len() && s[t.at..t.at + t.len].eq_ignore_ascii_case(w.as_bytes())
}

#[derive(Clone, Debug, Default)]
struct Shape {
    /// the statement's text, its `;` left out
    begin: usize,
    end: usize,
    /// where the one after it starts
    next: usize,
    kind: Kind,
    /// an INSERT or REPLACE, at the top
    inserts: bool,
    /// nothing but white space and comments
    empty: bool,
    /// a RETURNING clause, at the top (see NO_RETURNING)
    returning: bool,
    /// sqlite3_bind_parameter_count()
    params: i32,
    /// ":x" -> its number
    named: Vec<(String, i32)>,
}

/// The statement starting at `from`. A CREATE TRIGGER's body has semicolons of its own:
/// there, as sqlite3_complete() has it, only `END ;` ends it.
fn shape(text: &str, from: usize) -> Shape {
    let s = text.as_bytes();
    let mut sh = Shape { begin: from, empty: true, ..Shape::default() };
    let mut i = from;
    let mut words: Vec<Tok> = Vec::new(); // the first few words, for the kind
    let (mut trigger, mut last_end) = (false, false);
    let (mut depth, mut case_depth) = (0i32, 0i32);
    let mut prev = Tok::default(); // the token before this one (RETURNING's test)
    loop {
        let t = next_tok(s, &mut i);
        if t.k == TokK::End {
            sh.end = s.len();
            sh.next = s.len();
            break;
        }
        if sh.empty {
            if t.k == TokK::Semi {
                sh.begin = i;
                continue;
            }
            sh.empty = false;
            sh.begin = t.at;
        }
        if t.k == TokK::Semi && (!trigger || last_end) {
            sh.end = t.at;
            sh.next = i;
            break;
        }
        if t.k == TokK::Word && words.len() < 3 {
            words.push(t);
            // CREATE [TEMP|TEMPORARY] TRIGGER, as sqlite3_complete() reads it: a TRIGGER
            // anywhere else is a name ("CREATE TABLE trigger(x)").
            let n = words.len();
            if !trigger && n >= 2 && is_word(s, &words[0], "CREATE") && is_word(s, &words[n - 1], "TRIGGER") && (n == 2 || is_word(s, &words[1], "TEMP") || is_word(s, &words[1], "TEMPORARY")) {
                trigger = true;
            }
        }
        // Inside a trigger's body a CASE's END is not the body's.
        if trigger && is_word(s, &t, "CASE") {
            case_depth += 1;
            last_end = false;
        } else if trigger && case_depth > 0 && is_word(s, &t, "END") {
            case_depth -= 1;
            last_end = false;
        } else {
            last_end = is_word(s, &t, "END");
        }
        // A RETURNING clause: in a write, where a clause can start, and not followed by an
        // operator. Android's 3.22 takes `returning` as a name (`UPDATE t SET returning =
        // 1`), which a bare word test refused (review 2026-11-03).
        if !trigger && depth == 0 && is_word(s, &t, "RETURNING") && !words.is_empty() && ["INSERT", "REPLACE", "UPDATE", "DELETE", "WITH"].iter().any(|w| is_word(s, &words[0], w)) {
            const BEFORE: [&str; 19] = ["SET", "WHERE", "AND", "OR", "NOT", "WHEN", "THEN", "ELSE", "ON", "BY", "IS", "IN", "LIKE", "SELECT", "DISTINCT", "AS", "INTO", "UPDATE", "FROM"];
            let mut name = prev.k == TokK::Word && BEFORE.iter().any(|w| is_word(s, &prev, w));
            // An operator or a comma before it; a string literal ends a value.
            if prev.k == TokK::Other && !matches!(s[prev.at], b'\'' | b'"' | b'`' | b'[') {
                name = true;
            }
            let mut peek = i;
            let after = next_tok(s, &mut peek);
            if after.k == TokK::Other && b"=<>!|+/%.".contains(&s[after.at]) {
                name = true;
            }
            if !name {
                sh.returning = true;
            }
        }
        prev = t;
        match t.k {
            TokK::Open => depth += 1,
            TokK::Close if depth > 0 => depth -= 1,
            TokK::Param => {
                if s[t.at] == b'?' {
                    if t.len == 1 {
                        sh.params += 1;
                    } else {
                        // ?NNN, held to SQLite's own largest (review 2026-11-05f)
                        let mut n = 0i32;
                        for d in &s[t.at + 1..t.at + t.len] {
                            if n > 32766 {
                                break;
                            }
                            n = n * 10 + (d - b'0') as i32;
                        }
                        sh.params = sh.params.max(n.min(32766));
                    }
                } else {
                    let name = String::from_utf8_lossy(&s[t.at..t.at + t.len]).into_owned();
                    if !sh.named.iter().any(|(n, _)| *n == name) {
                        sh.params += 1;
                        sh.named.push((name, sh.params));
                    }
                }
            }
            _ => {}
        }
    }
    // The verb: the first word, or after `WITH [RECURSIVE] x AS (...), ...` the first word
    // at depth 0 that is not part of the clause.
    let mut j = sh.begin;
    let first = next_tok(s, &mut j);
    let mut verb = first;
    if is_word(s, &first, "WITH") {
        let mut d = 0;
        loop {
            let t = next_tok(s, &mut j);
            if t.k == TokK::End || t.at >= sh.end {
                break;
            }
            match t.k {
                TokK::Open => d += 1,
                TokK::Close => d -= 1,
                _ if d == 0 && ["SELECT", "VALUES", "INSERT", "REPLACE", "UPDATE", "DELETE"].iter().any(|w| is_word(s, &t, w)) => {
                    verb = t;
                    break;
                }
                _ => {}
            }
        }
    }
    sh.kind = if is_word(s, &verb, "SELECT") || is_word(s, &verb, "VALUES") || is_word(s, &first, "EXPLAIN") {
        Kind::Read
    } else if is_word(s, &first, "PRAGMA") {
        Kind::Rows
    } else if ["INSERT", "REPLACE", "UPDATE", "DELETE"].iter().any(|w| is_word(s, &verb, w)) {
        Kind::Write
    } else {
        Kind::Exec
    };
    sh.inserts = is_word(s, &verb, "INSERT") || is_word(s, &verb, "REPLACE");
    sh
}

/// A write's RETURNING clause, which this engine cannot run: Android compiles a statement
/// that changes rows as one that reads none, and a cursor over it would run the write again
/// each time it refilled its window. Refused by name (review 2026-11-02i; the user's
/// decision). The bundled engine runs it.
const NO_RETURNING: &str = "RETURNING is not available with SQLITE system (Android's own SQLite): run the write, then a SELECT for what it wrote (last_insert_rowid() for an insert's key)";

/// "3.22.0" -> 3022000.
pub(crate) fn version_number(v: &str) -> i32 {
    let mut p = v.split('.').map(|x| x.parse::<i32>().unwrap_or(0));
    let (a, b, c) = (p.next().unwrap_or(0), p.next().unwrap_or(0), p.next().unwrap_or(0));
    a * 1_000_000 + b * 1000 + c
}

static VERSION: Mutex<String> = Mutex::new(String::new());

/// The phone's SQLite, e.g. "3.22.0" (an in-memory database is opened to ask, the first
/// time, before any other was).
pub fn version() -> String {
    {
        let v = VERSION.lock().unwrap_or_else(|p| p.into_inner());
        if !v.is_empty() {
            return v.clone();
        }
    }
    let _ = open(":memory:", &crate::Options::default());
    VERSION.lock().unwrap_or_else(|p| p.into_inner()).clone()
}

//-----------------------------------------------------------------------------
// The connection
//-----------------------------------------------------------------------------

/// What a connection keeps between calls, under its lock: the buffer, and the counters as
/// of the last statement that could change them.
#[derive(Debug, Default)]
struct State {
    /// the direct buffer's memory, and its size
    buf: usize,
    cap: usize,
    changes: i64,
    total: i64,
    rowid: i64,
    /// forget_last_insert_rowid(), until an insert
    forgotten: bool,
    /// the last failure's code and message
    code: i32,
    message: String,
}

impl State {
    fn header(&self) -> &[u8] {
        if self.buf == 0 {
            return &[];
        }
        // SAFETY: the DilSql's direct buffer, `cap` bytes, kept alive by the DilSql the
        // Conn holds; read only under the Conn's lock, between calls.
        unsafe { std::slice::from_raw_parts(self.buf as *const u8, self.cap) }
    }
    fn failed(&self) -> bool {
        i32_at(self.header(), OFF_STATUS) != 0
    }
}

/// One connection: a DilSql (dil/sql/android/dil/DilSql.java).
pub struct Conn {
    obj: Global,
    version: String,
    st: Mutex<State>,
    /// Statements alive, made from it (live_statements())
    statements: AtomicI32,
}

impl std::fmt::Debug for Conn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "system::Conn({})", self.version)
    }
}

impl Drop for Conn {
    fn drop(&mut self) {
        if let Some(env) = env() {
            env.void(&self.obj, c"close", c"()V", &[]);
            vm_threw();
        }
    }
}

/// The direct buffer's memory and size.
fn buffer_of(env: &Env, obj: &dyn Ref) -> (usize, usize) {
    let Some(b) = env.obj(obj, c"buffer", c"()Ljava/nio/ByteBuffer;", &[]) else { return (0, 0) };
    let cap = env.int(&b, c"capacity", c"()I", &[]).unwrap_or(0).max(0) as usize;
    (env.direct_buffer(&b) as usize, cap)
}

/// Opens `path` (":memory:" for one in memory) with everything the options say given to
/// Android at once, as DilSql.open does.
pub fn open(path: &str, options: &crate::Options) -> Result<Conn, (i32, String)> {
    let unreachable = || (code::CANTOPEN, "Android's SQLite is not reachable (no JNI, or DilSql was not built into this app)".to_string());
    let env = env().ok_or_else(unreachable)?;
    let cls = class(&env).ok_or_else(unreachable)?;
    let memory = path.is_empty() || path == ":memory:" || path.starts_with("file::memory:");
    let where_ = if memory { ":memory:" } else { path };
    // Always said, so Android's "compatibility WAL" never decides instead.
    let (journal, sync) = if !options.read_only && !memory { (Some(if options.wal { "WAL" } else { "DELETE" }), Some(if options.synchronous_normal { "NORMAL" } else { "FULL" })) } else { (None, None) };
    let jpath = env.jstring(where_).ok_or_else(unreachable)?;
    let jj = journal.and_then(|j| env.jstring(j));
    let js = sync.and_then(|s| env.jstring(s));
    fn arg(o: &Option<Obj>) -> Val<'_> {
        match o {
            Some(o) => Val::L(o),
            None => Val::Null,
        }
    }
    let obj = env.s_obj(
        &cls,
        c"open",
        c"(Ljava/lang/String;ZZLjava/lang/String;Ljava/lang/String;ZI)Ldil/DilSql;",
        &[Val::L(&jpath), Val::Z(options.read_only), Val::Z(options.create), arg(&jj), arg(&js), Val::Z(options.foreign_keys), Val::I(options.busy_timeout_ms)],
    );
    let vm = vm_threw();
    let Some(obj) = obj.filter(|_| !vm) else { return Err((code::CANTOPEN, format!("cannot open {path}"))) };
    let Some(g) = env.global(&obj) else { return Err((code::CANTOPEN, format!("cannot open {path}"))) };
    let (buf, cap) = buffer_of(&env, &g);
    if buf == 0 || cap < HEADER {
        return Err((code::NOMEM, format!("cannot open {path}: no buffer to read answers from")));
    }
    let st = State { buf, cap, ..State::default() };
    if st.failed() {
        let c = i32_at(st.header(), OFF_CODE);
        let m = env.obj(&g, c"message", c"()Ljava/lang/String;", &[]).map(|m| env.text(&m)).unwrap_or_default();
        env.void(&g, c"close", c"()V", &[]);
        return Err((if c != 0 { c } else { code::CANTOPEN }, m));
    }
    let version = env.obj(&g, c"version", c"()Ljava/lang/String;", &[]).map(|v| env.text(&v)).unwrap_or_default();
    {
        let mut v = VERSION.lock().unwrap_or_else(|p| p.into_inner());
        if v.is_empty() {
            v.clone_from(&version);
        }
    }
    Ok(Conn { obj: g, version, st: Mutex::new(st), statements: AtomicI32::new(0) })
}

impl Conn {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// After a call: the buffer may have been replaced (a row bigger than it), which the
    /// Java side says in the old one; then the counters, when the statement just run moved
    /// them (a write): the rowid only when an insert inserted something.
    fn settle(&self, env: &Env, st: &mut State) {
        if i32_at(st.header(), OFF_REPLACED) != 0 {
            let (b, c) = buffer_of(env, &self.obj);
            if b != 0 {
                (st.buf, st.cap) = (b, c);
            }
        }
        let h = st.header();
        if i32_at(h, OFF_COUNTED) != 0 {
            let (ch, tot, set, rid) = (i64_at(h, OFF_CHANGES), i64_at(h, OFF_TOTAL), i32_at(h, OFF_ROWID_SET) != 0, i64_at(h, OFF_ROWID));
            st.changes = ch;
            st.total = tot;
            if set {
                st.rowid = rid;
                st.forgotten = false;
            }
        }
    }

    /// The failure in the buffer (or the VM's), as the connection's last.
    fn note_failure(&self, env: &Env, st: &mut State, vm: bool) {
        if vm {
            st.code = code::ERROR;
            st.message = "the Java side failed".into();
            return;
        }
        let c = i32_at(st.header(), OFF_CODE);
        st.code = if c != 0 { c } else { code::ERROR };
        st.message = env.obj(&self.obj, c"message", c"()Ljava/lang/String;", &[]).map(|m| env.text(&m)).unwrap_or_else(|| "the Java side failed".into());
    }

    #[allow(clippy::too_many_arguments)]
    /// Runs one statement; when it reads rows and has some, the Run DilSql handed back
    /// (and the first batch is in the buffer). Err with the failure noted.
    fn run_statement(&self, env: &Env, st: &mut State, jsql: &dyn Ref, sh: &Shape, binds: &[Bind], compiled: Option<&Global>, want_run: bool) -> Result<Option<Global>, ()> {
        let bytes = if binds.is_empty() { None } else { env.bytes(&encode(binds)) };
        let len = bytes.as_ref().map_or(0, |_| encode_len(binds)) as i32;
        let kind = if sh.kind == Kind::Write && sh.inserts { KIND_INSERT } else { sh.kind as i32 };
        let barg = match &bytes {
            Some(b) => Val::L(b),
            None => Val::Null,
        };
        let r = match compiled {
            // kept since prepare(): re-bound and run, no compile
            Some(c) => {
                env.void(&self.obj, c"run", RUN_COMPILED, &[Val::I(kind), Val::L(c), barg, Val::I(len)]);
                None
            }
            None => env.obj(&self.obj, c"run", RUN, &[Val::I(kind), Val::L(jsql), barg, Val::I(len)]),
        };
        if vm_threw() {
            self.note_failure(env, st, true);
            return Err(());
        }
        self.settle(env, st);
        let run = match r {
            Some(r) if want_run => env.global(&r),
            Some(r) => {
                env.void(&self.obj, c"close", ON_RUN, &[Val::L(&r)]);
                vm_threw();
                None
            }
            None => None,
        };
        if st.failed() {
            self.note_failure(env, st, false);
            return Err(());
        }
        Ok(run)
    }

    pub fn errmsg(&self) -> String {
        self.lock().message.clone()
    }
    pub fn extended_errcode(&self) -> i32 {
        self.lock().code
    }
    pub fn last_insert_rowid(&self) -> i64 {
        let s = self.lock();
        if s.forgotten { 0 } else { s.rowid }
    }
    pub fn forget_last_insert_rowid(&self) -> bool {
        self.lock().forgotten = true;
        true
    }
    pub fn changes(&self) -> i32 {
        self.lock().changes as i32
    }
    pub fn total_changes(&self) -> i64 {
        self.lock().total
    }
    /// From any thread: DilSql.cancel() trips the running cursor's CancellationSignal.
    pub fn interrupt(&self) {
        if let Some(env) = env() {
            env.void(&self.obj, c"cancel", c"()V", &[]);
            vm_threw();
        }
    }
    pub fn autocommit(&self) -> bool {
        let Some(env) = env() else { return true };
        let r = env.boolean(&self.obj, c"inTransaction", c"()Z", &[]);
        !(r.unwrap_or(false) && !vm_threw())
    }
    pub fn live_statements(&self) -> i32 {
        self.statements.load(Ordering::Acquire)
    }
    /// Android's SQLiteDatabase has no way to register a function of the app's.
    pub fn create_function(&self, _: &str, _: i32, _: rdil_sqlite::AppFn) -> i32 {
        code::ERROR
    }
    /// ...nor a collation (beyond its own LOCALIZED and UNICODE).
    pub fn create_collation(&self, _: &str, _: rdil_sqlite::AppCollation) -> i32 {
        code::ERROR
    }

    /// One or more statements, no rows.
    pub fn exec(&self, sql: &str) -> Result<(), (i32, String)> {
        let env = env().ok_or((code::MISUSE, "no JNI on this thread".to_string()))?;
        let mut st = self.lock();
        let mut at = 0;
        while at < sql.len() {
            let sh = shape(sql, at);
            if sh.empty {
                break;
            }
            at = sh.next;
            if sh.returning {
                st.code = code::ERROR;
                st.message = NO_RETURNING.into();
                return Err((st.code, st.message.clone()));
            }
            let Some(js) = env.jstring(&sql[sh.begin..sh.end]) else { return Err((code::NOMEM, "out of memory".into())) };
            if self.run_statement(&env, &mut st, &js, &sh, &[], None, false).is_err() {
                return Err((st.code, st.message.clone()));
            }
        }
        st.code = 0;
        st.message.clear();
        Ok(())
    }

    /// The first statement of `sql`, compiled now so a mistake is the prepare's (as on the
    /// bundled engine). Ok(None): only a comment or white space.
    pub fn prepare(self: &Arc<Conn>, sql: &str) -> Result<Option<OwnedStmt>, i32> {
        let Some(env) = env() else { return Err(code::MISUSE) };
        let sh0 = shape(sql, 0);
        let mut st = self.lock();
        if sh0.returning {
            st.code = code::ERROR;
            st.message = NO_RETURNING.into();
            return Err(code::ERROR);
        }
        if sh0.empty {
            return Ok(None);
        }
        let text = sql[sh0.begin..sh0.end].to_string();
        let sh = shape(&text, 0);
        let jsql = env.jstring(&text).and_then(|j| env.global(&j)).ok_or(code::NOMEM)?;
        // One that reads no rows is kept compiled for every run (DilSql.compile); a query is
        // made a cursor at each run, so it is only checked here.
        let mut jst = None;
        let vm = if sh.kind != Kind::Read && sh.kind != Kind::Rows {
            let c = env.obj(&self.obj, c"compile", c"(Ljava/lang/String;)Landroid/database/sqlite/SQLiteStatement;", &[Val::L(&jsql)]);
            let vm = vm_threw();
            jst = c.and_then(|c| env.global(&c));
            vm
        } else {
            env.void(&self.obj, c"check", c"(Ljava/lang/String;)V", &[Val::L(&jsql)]);
            vm_threw()
        };
        if vm || st.failed() {
            self.note_failure(&env, &mut st, vm);
            if let Some(j) = jst {
                env.void(&self.obj, c"release", c"(Landroid/database/sqlite/SQLiteStatement;)V", &[Val::L(&j)]);
                vm_threw();
            }
            return Err(st.code);
        }
        st.code = 0;
        st.message.clear();
        drop(st);
        self.statements.fetch_add(1, Ordering::AcqRel);
        let n = sh.params.max(0) as usize;
        Ok(Some(OwnedStmt { conn: self.clone(), sql: text, jsql, jst, sh, binds: vec![Bind::Null; n], cols: RefCell::new(None), state: Run::Idle, run: None, more: false, batch: Vec::new(), batch_rows: 0, ncols: 0, row: -1, row_off: 0, cells: Vec::new() }))
    }

    /// VACUUM INTO needs 3.27 (Android 11): before it, the file itself, copied with the
    /// write lock held and the log checkpointed empty (DIL's backup_to on this engine).
    pub fn backup_file(&self, db_path: &str, dest: &str, in_transaction: bool) -> Result<(), (i32, String)> {
        let forced = std::env::var("DIL_SQL_BACKUP_COPY").is_ok_and(|v| v.starts_with('1')); // a test's way to the older path
        if version_number(&self.version) >= 3_027_000 && !forced {
            let q = format!("'{}'", dest.replace('\'', "''"));
            return self.exec(&format!("VACUUM INTO {q}")).inspect_err(|_| {
                let _ = std::fs::remove_file(dest);
            });
        }
        if in_transaction {
            return Err((code::MISUSE, "backup_to() cannot run inside a transaction on this phone's SQLite".into()));
        }
        for _ in 0..5 {
            let _ = self.exec("PRAGMA wal_checkpoint(TRUNCATE)");
            self.exec("BEGIN IMMEDIATE")?;
            // An empty (or absent) log: everything is in the file.
            if std::fs::metadata(format!("{db_path}-wal")).map_or(0, |m| m.len()) > 0 {
                let _ = self.exec("COMMIT");
                continue;
            }
            let ok = std::fs::copy(db_path, dest).is_ok();
            let _ = self.exec("COMMIT");
            if !ok {
                let _ = std::fs::remove_file(dest);
                return Err((code::IOERR, format!("could not copy the database to {dest}")));
            }
            return Ok(());
        }
        Err((code::BUSY, "the database's log never emptied (another connection keeps writing)".into()))
    }
}

//-----------------------------------------------------------------------------
// A statement
//-----------------------------------------------------------------------------

/// A bind, in DilSql's tags: 0 NULL, 1 int, 2 real, 3 text, 4 blob.
#[derive(Clone, Debug, Default)]
enum Bind {
    #[default]
    Null,
    Int(i64),
    Real(f64),
    Text(Vec<u8>),
    Blob(Vec<u8>),
}

/// The binds, little-endian (as is every Android ABI).
fn encode(binds: &[Bind]) -> Vec<u8> {
    let mut out = Vec::new();
    for b in binds {
        match b {
            Bind::Null => out.push(0),
            Bind::Int(i) => {
                out.push(1);
                out.extend_from_slice(&i.to_le_bytes());
            }
            Bind::Real(r) => {
                out.push(2);
                out.extend_from_slice(&r.to_le_bytes());
            }
            Bind::Text(s) | Bind::Blob(s) => {
                out.push(if matches!(b, Bind::Text(_)) { 3 } else { 4 });
                out.extend_from_slice(&(s.len() as i32).to_le_bytes());
                out.extend_from_slice(s);
            }
        }
    }
    out
}

fn encode_len(binds: &[Bind]) -> usize {
    binds.iter().map(|b| match b {
        Bind::Null => 1,
        Bind::Int(_) | Bind::Real(_) => 9,
        Bind::Text(s) | Bind::Blob(s) => 5 + s.len(),
    }).sum()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Run {
    Idle,
    Rows,
    Done,
}

/// A prepared statement on Android's SQLite.
pub struct OwnedStmt {
    conn: Arc<Conn>,
    /// the one statement, its `;` left out
    sql: String,
    jsql: Global,
    /// a statement that reads no rows, compiled once
    jst: Option<Global>,
    sh: Shape,
    binds: Vec<Bind>,
    cols: RefCell<Option<Vec<String>>>,
    state: Run,
    /// a DilSql.Run with rows left
    run: Option<Global>,
    more: bool,
    batch: Vec<u8>,
    batch_rows: i32,
    ncols: i32,
    row: i32,
    /// where the next row starts in `batch`
    row_off: usize,
    /// the current row's cells, one offset per column
    cells: Vec<usize>,
}

// SAFETY: the column-name cache (RefCell) is only touched through &self by the thread that
// holds the statement; a statement is moved between threads whole (the .qry cache), never
// shared.
unsafe impl Send for OwnedStmt {}

impl std::fmt::Debug for OwnedStmt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "system::OwnedStmt({:?})", self.sql)
    }
}

impl Drop for OwnedStmt {
    fn drop(&mut self) {
        if let Some(env) = env() {
            self.close_run(&env);
            if let Some(j) = self.jst.take() {
                env.void(&self.conn.obj, c"release", c"(Landroid/database/sqlite/SQLiteStatement;)V", &[Val::L(&j)]);
                vm_threw();
            }
        }
        self.conn.statements.fetch_sub(1, Ordering::AcqRel);
    }
}

fn cell_size(p: &[u8]) -> usize {
    match p.first() {
        Some(1 | 2) => 9,
        Some(3 | 4) => 5 + i32_at(p, 1).max(0) as usize,
        _ => 1,
    }
}

/// Whether text starts as SQLite reads a number: space, a sign, then a digit or a point and
/// a digit ("information", "Nancy" and "0x10" are 0 to SQLite).
fn numeric_text(t: &[u8]) -> bool {
    let mut i = 0;
    while i < t.len() && (t[i] == b' ' || (b'\t'..=b'\r').contains(&t[i])) {
        i += 1;
    }
    if i < t.len() && (t[i] == b'+' || t[i] == b'-') {
        i += 1;
    }
    if i + 1 < t.len() && t[i] == b'0' && (t[i + 1] == b'x' || t[i + 1] == b'X') {
        return false;
    }
    (i < t.len() && t[i].is_ascii_digit()) || (i + 1 < t.len() && t[i] == b'.' && t[i + 1].is_ascii_digit())
}

/// strtod's reading of the leading number (what is past it ignored).
fn leading_f64(t: &[u8]) -> f64 {
    let s = String::from_utf8_lossy(t);
    let s = s.trim_start();
    let mut end = 0;
    let b = s.as_bytes();
    let mut seen_e = false;
    while end < b.len() {
        let c = b[end];
        let ok = c.is_ascii_digit() || c == b'.' || ((c == b'+' || c == b'-') && (end == 0 || matches!(b[end - 1], b'e' | b'E'))) || ((c == b'e' || c == b'E') && !seen_e && end > 0);
        if !ok {
            break;
        }
        seen_e |= c == b'e' || c == b'E';
        end += 1;
    }
    let mut v = &s[..end];
    while !v.is_empty() && v.parse::<f64>().is_err() {
        v = &v[..v.len() - 1];
    }
    v.parse().unwrap_or(0.0)
}

/// SQLite's doubleToInt64: past either end of int64 the end (review 2026-11-05f).
fn real_to_int64(d: f64) -> i64 {
    if d.is_nan() {
        0
    } else if d <= -9223372036854775808.0 {
        i64::MIN
    } else if d >= 9223372036854775807.0 {
        i64::MAX
    } else {
        d as i64
    }
}

impl OwnedStmt {
    pub fn conn(&self) -> &Arc<Conn> {
        &self.conn
    }

    fn close_run(&mut self, env: &Env) {
        if let Some(r) = self.run.take() {
            env.void(&self.conn.obj, c"close", ON_RUN, &[Val::L(&r)]);
            vm_threw();
        }
    }

    /// The batch just answered, copied out of the connection's buffer.
    fn take_batch(&mut self, st: &State) {
        let b = st.header();
        self.batch_rows = i32_at(b, OFF_ROWS);
        self.more = i32_at(b, OFF_MORE) != 0;
        self.ncols = i32_at(b, OFF_COLUMNS);
        // Where the rows end: walk them (the Java side does not say).
        let mut at = HEADER;
        for _ in 0..self.batch_rows {
            for _ in 0..self.ncols {
                at += cell_size(b.get(at..).unwrap_or(&[]));
            }
        }
        self.batch = b.get(HEADER..at.min(b.len())).unwrap_or(&[]).to_vec();
        self.row = -1;
        self.row_off = 0;
    }

    /// The next row of the batch into `cells`; false when the batch is spent.
    fn next_row(&mut self) -> bool {
        if self.row + 1 >= self.batch_rows {
            return false;
        }
        self.row += 1;
        self.cells.clear();
        for _ in 0..self.ncols {
            self.cells.push(self.row_off);
            self.row_off += cell_size(self.batch.get(self.row_off..).unwrap_or(&[]));
        }
        true
    }

    fn cell(&self, c: i32) -> Option<&[u8]> {
        if self.state != Run::Rows || c < 0 {
            return None;
        }
        self.cells.get(c as usize).and_then(|&o| self.batch.get(o..))
    }

    fn slot(&mut self, i: i32) -> Option<&mut Bind> {
        if i >= 1 { self.binds.get_mut(i as usize - 1) } else { None }
    }

    fn put(&mut self, i: i32, b: Bind) -> i32 {
        match self.slot(i) {
            Some(s) => {
                *s = b;
                SQLITE_OK
            }
            None => code::RANGE,
        }
    }

    pub fn bind_null(&mut self, i: i32) -> i32 {
        self.put(i, Bind::Null)
    }
    pub fn bind_int(&mut self, i: i32, v: i64) -> i32 {
        self.put(i, Bind::Int(v))
    }
    pub fn bind_real(&mut self, i: i32, v: f64) -> i32 {
        self.put(i, Bind::Real(v))
    }
    pub fn bind_text(&mut self, i: i32, v: &str) -> i32 {
        self.put(i, Bind::Text(v.as_bytes().to_vec()))
    }
    pub fn bind_blob(&mut self, i: i32, v: &[u8]) -> i32 {
        self.put(i, Bind::Blob(v.to_vec()))
    }
    pub fn parameter_index(&self, name: &str) -> i32 {
        self.sh.named.iter().find(|(n, _)| n == name).map_or(0, |(_, i)| *i)
    }
    pub fn parameter_count(&self) -> i32 {
        self.sh.params
    }
    pub fn clear_bindings(&mut self) {
        self.binds.fill(Bind::Null);
    }
    pub fn readonly(&self) -> bool {
        self.sh.kind == Kind::Read
    }
    pub fn sql(&self) -> String {
        self.sql.clone()
    }

    /// SQLITE_ROW, SQLITE_DONE, or a failure's code (the message is the connection's).
    pub fn step(&mut self) -> i32 {
        let Some(env) = env() else { return code::MISUSE };
        // Done, as SQLite has it, means stepping again starts over.
        if self.state == Run::Done {
            self.state = Run::Idle;
        }
        let conn = self.conn.clone();
        if self.state == Run::Idle {
            let mut st = conn.lock();
            let rows = self.sh.kind == Kind::Read || self.sh.kind == Kind::Rows;
            match conn.run_statement(&env, &mut st, &self.jsql, &self.sh, &self.binds, self.jst.as_ref(), rows) {
                Err(()) => return st.code,
                Ok(run) => {
                    if !rows {
                        self.state = Run::Done;
                        return SQLITE_DONE;
                    }
                    self.run = run;
                    self.take_batch(&st);
                    self.state = Run::Rows;
                }
            }
        }
        if self.next_row() {
            return SQLITE_ROW;
        }
        if self.more
            && let Some(run) = self.run.as_ref()
        {
            let mut st = conn.lock();
            env.void(&conn.obj, c"next", ON_RUN, &[Val::L(run)]);
            // The buffer first: a row bigger than it has next() answer in a new one -- a
            // failure after that too (review 2026-11-06b).
            let vm = vm_threw();
            if !vm {
                conn.settle(&env, &mut st);
            }
            if vm || st.failed() {
                conn.note_failure(&env, &mut st, vm);
                let code = st.code;
                drop(st);
                self.close_run(&env);
                self.state = Run::Done;
                return code;
            }
            self.take_batch(&st);
            drop(st);
            if !self.more {
                self.close_run(&env); // the Java side let it go at the end already
            }
            if self.next_row() {
                return SQLITE_ROW;
            }
        }
        self.close_run(&env);
        self.state = Run::Done;
        self.cells.clear();
        SQLITE_DONE
    }

    pub fn reset(&mut self) -> i32 {
        if let Some(env) = env() {
            self.close_run(&env);
        }
        self.state = Run::Idle;
        self.cells.clear();
        SQLITE_OK
    }

    pub fn column_count(&self) -> i32 {
        if self.sh.kind != Kind::Read && self.sh.kind != Kind::Rows {
            return 0;
        }
        if self.state == Run::Rows {
            return self.ncols; // the run said
        }
        self.names();
        self.cols.borrow().as_ref().map_or(0, |c| c.len() as i32)
    }

    /// Asked of Android once per statement: the names do not change between runs.
    fn names(&self) {
        if self.cols.borrow().is_some() {
            return;
        }
        let mut out = Vec::new();
        if let Some(env) = env() {
            let _guard = self.conn.lock();
            if let Some(a) = env.obj(&self.conn.obj, c"columns", c"(Ljava/lang/String;)[Ljava/lang/String;", &[Val::L(&self.jsql)]) {
                for i in 0..env.array_len(&a) {
                    out.push(env.element(&a, i).map(|s| env.text(&s)).unwrap_or_default());
                }
            }
            vm_threw();
        }
        *self.cols.borrow_mut() = Some(out);
    }

    pub fn column_name(&self, i: i32) -> Option<String> {
        self.names();
        self.cols.borrow().as_ref().and_then(|c| c.get(usize::try_from(i).ok()?).cloned())
    }

    pub fn column_type(&self, i: i32) -> i32 {
        match self.cell(i).and_then(|p| p.first()) {
            Some(1) => SQLITE_INTEGER,
            Some(2) => SQLITE_FLOAT,
            Some(3) => SQLITE_TEXT,
            Some(4) => SQLITE_BLOB,
            _ => SQLITE_NULL,
        }
    }

    fn payload(p: &[u8]) -> &[u8] {
        let n = i32_at(p, 1).max(0) as usize;
        p.get(5..5 + n).unwrap_or(&[])
    }

    pub fn column_int64(&self, i: i32) -> i64 {
        let Some(p) = self.cell(i) else { return 0 };
        match p.first() {
            Some(1) => i64_at(p, 1),
            Some(2) => real_to_int64(f64::from_bits(i64_at(p, 1) as u64)),
            Some(3 | 4) => {
                // As SQLite reads text as a number: its leading numeric part, else 0.
                let t = Self::payload(p);
                if !numeric_text(t) {
                    return 0;
                }
                let d = leading_f64(t);
                let s = String::from_utf8_lossy(t);
                let digits: String = s.trim_start().chars().enumerate().take_while(|(k, c)| c.is_ascii_digit() || (*k == 0 && (*c == '-' || *c == '+'))).map(|(_, c)| c).collect();
                match digits.parse::<i64>() {
                    Ok(n) if n as f64 == d => n,
                    _ => real_to_int64(d),
                }
            }
            _ => 0,
        }
    }

    pub fn column_double(&self, i: i32) -> f64 {
        let Some(p) = self.cell(i) else { return 0.0 };
        match p.first() {
            Some(1) => i64_at(p, 1) as f64,
            Some(2) => f64::from_bits(i64_at(p, 1) as u64),
            Some(3 | 4) => {
                let t = Self::payload(p);
                if numeric_text(t) { leading_f64(t) } else { 0.0 }
            }
            _ => 0.0,
        }
    }

    /// As SQLite writes a number as text: an integer plainly, a real with 15 significant
    /// digits and always a point or an exponent.
    pub fn column_text(&self, i: i32) -> Vec<u8> {
        let Some(p) = self.cell(i) else { return Vec::new() };
        match p.first() {
            Some(3 | 4) => Self::payload(p).to_vec(),
            Some(1) => i64_at(p, 1).to_string().into_bytes(),
            Some(2) => {
                let d = f64::from_bits(i64_at(p, 1) as u64);
                let mut s = g15(d);
                if !s.contains(['.', 'e', 'E', 'n', 'i']) {
                    s.push_str(".0");
                }
                s.into_bytes()
            }
            _ => Vec::new(),
        }
    }

    pub fn column_blob(&self, i: i32) -> Vec<u8> {
        self.column_text(i)
    }
}

/// printf's %.15g.
fn g15(d: f64) -> String {
    if d.is_nan() {
        return "nan".into();
    }
    if d.is_infinite() {
        return if d > 0.0 { "inf".into() } else { "-inf".into() };
    }
    if d == 0.0 {
        return if d.is_sign_negative() { "-0".into() } else { "0".into() };
    }
    let exp = d.abs().log10().floor() as i32;
    let e = format!("{:.14e}", d);
    let (mant, ex) = e.split_once('e').unwrap_or((&e, "0"));
    let ex: i32 = ex.parse().unwrap_or(exp);
    if !(-4..15).contains(&ex) {
        let m = mant.trim_end_matches('0').trim_end_matches('.');
        format!("{m}e{}{:02}", if ex < 0 { '-' } else { '+' }, ex.abs())
    } else {
        let decimals = (14 - ex).max(0) as usize;
        let f = format!("{:.*}", decimals, d);
        if f.contains('.') { f.trim_end_matches('0').trim_end_matches('.').to_string() } else { f }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes() {
        let s = shape("  -- c\n SELECT ?, :a, :a, ?5 FROM t; INSERT INTO t VALUES(1)", 0);
        assert_eq!(s.kind, Kind::Read);
        assert_eq!(s.params, 5);
        assert_eq!(s.named, vec![(":a".to_string(), 2)]);
        let n = shape("  -- c\n SELECT ?, :a, :a, ?5 FROM t; INSERT INTO t VALUES(1)", s.next);
        assert_eq!(n.kind, Kind::Write);
        assert!(n.inserts);
        assert!(shape("UPDATE t SET returning = 1", 0).returning == false);
        assert!(shape("INSERT INTO t VALUES (1) RETURNING id", 0).returning);
        assert!(shape("CREATE TRIGGER x AFTER INSERT ON t BEGIN SELECT CASE WHEN 1 THEN 2 END; END; SELECT 1", 0).next > 60);
        assert_eq!(g15(0.5), "0.5");
        assert_eq!(g15(1e20), "1e+20");
        assert_eq!(g15(2.5), "2.5");
    }
}
