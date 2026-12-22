//! rdil-process: a program started and talked to (DIL's dil/process; the app's PROCESS,
//! the facade's `process` feature), and the `Process { }` element's class
//! ([`object::ProcessClient`], controls/common/process.dil).
//!
//! One shape on every desktop, as DIL's: a thread per output pipe reads chunks and posts
//! them to the frame thread; a writer thread feeds standard input from a queue; a waiter
//! thread waits for the program without reaping it, collects its code under the lock a
//! kill() takes (so a kill never reaches a pid handed on), gives the readers a moment to
//! drain, and posts the exit after what the program wrote. A program's own child that
//! holds the pipes open does not hold the exit back.
//!
//! - Windows: std's CreateProcessW (no window, no search of the current directory: a
//!   bare name is resolved by find_program first), in a kill-on-close job. A batch file's
//!   argument holding `"`, `%` or a line break is refused (cmd.exe would run it).
//! - Linux: PR_SET_PDEATHSIG (the *thread* that started it ending kills it); macOS: none.
//! - Android, iOS: start() fails.

#![cfg_attr(any(target_os = "android", target_os = "ios"), allow(dead_code))]

pub mod object;

use rdil_core::post::Poster;
use rdil_ui::Cx;
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    /// a path, or a name looked up on PATH (Windows adds ".exe")
    pub program: String,
    /// not including the program itself
    pub args: Vec<String>,
    /// where it starts; empty is this process's own current directory
    pub cwd: String,
    /// changes to the environment it inherits: a pair sets a variable, a pair with an
    /// empty value removes it
    pub env: Vec<(String, String)>,
    /// standard error down the standard output's pipe, interleaved as written
    pub merge_stderr: bool,
    /// dies with this process (Linux: with the thread that started it)
    pub kill_with_parent: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options { program: String::new(), args: Vec::new(), cwd: String::new(), env: Vec::new(), merge_stderr: false, kill_with_parent: true }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunResult {
    /// false: `error` says why
    pub started: bool,
    pub error: String,
    /// both streams, as the pieces arrived
    pub output: String,
    /// -1 when it had not exited
    pub exit_code: i32,
    pub timed_out: bool,
}

/// What a waiter thread hands on.
enum Event {
    Out(bool, String),
    Exit(i32),
}

type Deliver = Box<dyn Fn(Event) + Send>;

/// Shared by the handle and the threads; outlives the handle while they run.
struct State {
    pid: u32,
    child: Mutex<Option<Child>>,
    running: AtomicBool,
    exit_code: AtomicI32,
    /// the program has exited (the waiter's; `running` goes false as on_exit is called)
    exited: Mutex<bool>,
    exited_cv: Condvar,
    stdin: Mutex<Option<Sender<Vec<u8>>>>,
    deliver: Mutex<Option<Deliver>>,
    detached: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl State {
    fn send(&self, e: Event) {
        if let Some(d) = lock(&self.deliver).as_ref() {
            d(e);
        }
    }

    fn kill_now(&self) {
        // under the lock the reap takes: never a pid handed on
        if let Some(c) = lock(&self.child).as_mut() {
            let _ = c.kill();
        }
    }
}

// ---- the command line, Windows' rules (what split/join offer everywhere) ----

/// Arguments from `quote_from` on are quoted whatever they hold (cmd.exe's own `&`...).
fn join_quoted(argv: &[String], quote_from: usize) -> String {
    let mut out = String::new();
    for (i, a) in argv.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        if i < quote_from && !a.is_empty() && !a.contains([' ', '\t', '\n', '\x0b', '"']) {
            out.push_str(a);
            continue;
        }
        out.push('"');
        let mut slashes = 0;
        for c in a.chars() {
            if c == '\\' {
                slashes += 1;
                continue;
            }
            out.push_str(&"\\".repeat(if c == '"' { slashes * 2 + 1 } else { slashes }));
            slashes = 0;
            out.push(c);
        }
        out.push_str(&"\\".repeat(slashes * 2));
        out.push('"');
    }
    out
}

/// The quoting CommandLineToArgvW and the CRT undo.
pub fn join_command_line(argv: &[String]) -> String {
    join_quoted(argv, argv.len())
}

/// Windows' rules for one command line, read back into its arguments.
pub fn split_command_line(line: &str) -> Vec<String> {
    let b: Vec<char> = line.chars().collect();
    let n = b.len();
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        while i < n && (b[i] == ' ' || b[i] == '\t') {
            i += 1;
        }
        if i >= n {
            break;
        }
        let mut a = String::new();
        let mut quoted = false;
        while i < n && (quoted || (b[i] != ' ' && b[i] != '\t')) {
            let mut slashes = 0;
            while i < n && b[i] == '\\' {
                slashes += 1;
                i += 1;
            }
            if i < n && b[i] == '"' {
                a.push_str(&"\\".repeat(slashes / 2));
                if slashes % 2 == 1 {
                    a.push('"');
                    i += 1;
                } else if quoted && i + 1 < n && b[i + 1] == '"' {
                    // "" inside quotes is a quote
                    a.push('"');
                    i += 2;
                } else {
                    quoted = !quoted;
                    i += 1;
                }
                continue;
            }
            a.push_str(&"\\".repeat(slashes));
            if i < n && (quoted || (b[i] != ' ' && b[i] != '\t')) {
                a.push(b[i]);
                i += 1;
            }
        }
        out.push(a);
    }
    out
}

/// Whether Windows would run it through cmd.exe.
fn is_batch_file(program: &str) -> bool {
    let p = program.trim_end_matches([' ', '.']).to_ascii_lowercase();
    p.ends_with(".bat") || p.ends_with(".cmd")
}

/// A bare name as a full path, looked for where CreateProcessW would (this exe's
/// folder, the system folders, then PATH's absolute entries) but never in the current
/// directory; a path is answered when the file is there. "" when there is none.
pub fn find_program(name: &str) -> String {
    if name.is_empty() {
        return String::new();
    }
    #[cfg(windows)]
    {
        if name.contains(['\\', '/', ':']) {
            return if std::path::Path::new(name).is_file() { name.to_string() } else { String::new() };
        }
        let file = if name.contains('.') { name.to_string() } else { format!("{name}.exe") };
        let mut dirs = Vec::new();
        if let Some(d) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_string_lossy().into_owned())) {
            dirs.push(d);
        }
        if let Ok(root) = std::env::var("SystemRoot") {
            dirs.push(format!("{root}\\System32"));
            dirs.push(root);
        }
        for d in std::env::var("PATH").unwrap_or_default().split(';') {
            let d = d.trim_matches('"');
            // a relative entry (".", "bin") is the current directory again
            let b = d.as_bytes();
            if b.len() >= 3 && ((b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')) || d.starts_with("\\\\")) {
                dirs.push(d.to_string());
            }
        }
        for d in dirs {
            let full = format!("{}\\{file}", d.trim_end_matches(['\\', '/']));
            if std::path::Path::new(&full).is_file() {
                return full;
            }
        }
        String::new()
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let runs = |p: &std::path::Path| std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0);
        if name.contains('/') {
            return if runs(std::path::Path::new(name)) { name.to_string() } else { String::new() };
        }
        for d in std::env::var("PATH").unwrap_or_default().split(':').filter(|d| !d.is_empty()) {
            let full = std::path::Path::new(d).join(name);
            if runs(&full) {
                return full.to_string_lossy().into_owned();
            }
        }
        String::new()
    }
    #[cfg(not(any(windows, unix)))]
    String::new()
}

// ---- starting ----

/// Bytes into text a chunk at a time: a character split across two reads waits for its
/// second half.
#[derive(Default)]
struct Utf8Carry(Vec<u8>);

impl Utf8Carry {
    fn push(&mut self, bytes: &[u8]) -> String {
        self.0.extend_from_slice(bytes);
        let keep = match std::str::from_utf8(&self.0) {
            Ok(_) => 0,
            // an incomplete sequence at the end waits (at most 3 bytes)
            Err(e) if e.error_len().is_none() => self.0.len() - e.valid_up_to(),
            Err(_) => 0,
        };
        let tail = self.0.split_off(self.0.len() - keep);
        let text = String::from_utf8_lossy(&self.0).into_owned();
        self.0 = tail;
        text
    }
}

fn reader(st: Arc<State>, mut pipe: impl Read, err: bool, done: Sender<()>) {
    let mut buf = vec![0u8; 65536];
    let mut carry = Utf8Carry::default();
    loop {
        match pipe.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let text = carry.push(&buf[..n]);
                if !text.is_empty() {
                    st.send(Event::Out(err, text));
                }
            }
        }
    }
    let _ = done.send(());
}

fn spawn(o: &Options, deliver: Option<Deliver>) -> Result<Arc<State>, String> {
    if cfg!(any(target_os = "android", target_os = "ios")) {
        return Err(format!("could not start {}: this system starts no programs", o.program));
    }
    if o.program.is_empty() {
        return Err("no program to start".into());
    }
    if is_batch_file(&o.program) && o.args.iter().any(|a| a.contains(['"', '%', '\r', '\n'])) {
        return Err(format!("could not start {}: a batch file's argument cannot hold a \", a % or a line break -- cmd.exe would read it as part of the command", o.program));
    }
    // a bare name resolved here: what runs is never one in the current directory
    let mut program = o.program.clone();
    if cfg!(windows) && !program.contains(['\\', '/', ':']) {
        program = find_program(&o.program);
        if program.is_empty() {
            return Err(format!("could not start {}: not found on PATH", o.program));
        }
    }
    let mut cmd = Command::new(&program);
    cmd.stdin(Stdio::piped());
    #[cfg(windows)]
    if is_batch_file(&o.program) {
        // a batch file's arguments are all quoted (cmd.exe's own `&`, `|`, `<`, `>`, `^`
        // are text there); what quoting cannot make safe was refused above
        use std::os::windows::process::CommandExt;
        if !o.args.is_empty() {
            cmd.raw_arg(join_quoted(&o.args, 0));
        }
    } else {
        cmd.args(&o.args);
    }
    #[cfg(not(windows))]
    cmd.args(&o.args);
    if !o.cwd.is_empty() {
        cmd.current_dir(&o.cwd);
    }
    for (k, v) in &o.env {
        if v.is_empty() {
            cmd.env_remove(k);
        } else {
            cmd.env(k, v);
        }
    }
    let merged = if o.merge_stderr {
        let (r, w) = std::io::pipe().map_err(|e| format!("could not start {}: {e}", o.program))?;
        let w2 = w.try_clone().map_err(|e| format!("could not start {}: {e}", o.program))?;
        cmd.stdout(w).stderr(w2);
        Some(r)
    } else {
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        None
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW
        cmd.creation_flags(0x0800_0000);
    }
    #[cfg(target_os = "linux")]
    if o.kill_with_parent {
        rdil_sys::process::die_with_parent(&mut cmd);
    }
    let mut child = cmd.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound { format!("could not start {}: not found", o.program) } else { format!("could not start {}: {e}", o.program) }
    })?;
    // the writer ends of the merged pipe are the child's now
    drop(cmd);
    #[cfg(windows)]
    let job = if o.kill_with_parent { rdil_sys::process::KillJob::holding(&child) } else { None };
    let stdin = child.stdin.take();
    let out = child.stdout.take();
    let err = child.stderr.take();
    let (tx_in, rx_in) = channel::<Vec<u8>>();
    let st = Arc::new(State {
        pid: child.id(),
        child: Mutex::new(None),
        running: AtomicBool::new(true),
        exit_code: AtomicI32::new(-1),
        exited: Mutex::new(false),
        exited_cv: Condvar::new(),
        stdin: Mutex::new(Some(tx_in)),
        deliver: Mutex::new(deliver),
        detached: AtomicBool::new(false),
    });
    // the waiter's own handle on the process (a duplicate: the Child keeps its own)
    #[cfg(windows)]
    let handle = {
        use std::os::windows::io::AsHandle;
        child.as_handle().try_clone_to_owned().map_err(|e| format!("could not start {}: {e}", o.program))?
    };
    *lock(&st.child) = Some(child);
    // the writer: a queue, so a write never waits for the program to read
    if let Some(mut pipe) = stdin {
        std::thread::Builder::new()
            .name("rdil-process-in".into())
            .spawn(move || {
                for chunk in rx_in {
                    if pipe.write_all(&chunk).and_then(|()| pipe.flush()).is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| e.to_string())?;
    }
    let (done_tx, done_rx) = channel::<()>();
    let mut readers = 0;
    let named = |n: &str| std::thread::Builder::new().name(n.into());
    if let Some(r) = merged {
        let (s, d) = (st.clone(), done_tx.clone());
        named("rdil-process-out").spawn(move || reader(s, r, false, d)).map_err(|e| e.to_string())?;
        readers += 1;
    }
    if let Some(r) = out {
        let (s, d) = (st.clone(), done_tx.clone());
        named("rdil-process-out").spawn(move || reader(s, r, false, d)).map_err(|e| e.to_string())?;
        readers += 1;
    }
    if let Some(r) = err {
        let (s, d) = (st.clone(), done_tx.clone());
        named("rdil-process-err").spawn(move || reader(s, r, true, d)).map_err(|e| e.to_string())?;
        readers += 1;
    }
    drop(done_tx);
    let s = st.clone();
    named("rdil-process-wait")
        .spawn(move || {
            #[cfg(windows)]
            let _job = job;
            // the end, waited for without reaping
            #[cfg(windows)]
            rdil_sys::process::wait_handle(&handle, u32::MAX);
            #[cfg(unix)]
            rdil_sys::process::wait_exited_nowait(s.pid);
            let code = {
                let mut c = lock(&s.child);
                let status = c.as_mut().and_then(|c| c.wait().ok());
                *c = None;
                status.map_or(-1, exit_code_of)
            };
            // the readers drain what it wrote (a grandchild may hold the pipes for long:
            // not waited for past a moment)
            let until = std::time::Instant::now() + Duration::from_millis(300);
            for _ in 0..readers {
                let left = until.saturating_duration_since(std::time::Instant::now());
                if done_rx.recv_timeout(left).is_err() {
                    break;
                }
            }
            *lock(&s.stdin) = None;
            s.exit_code.store(code, Ordering::Release);
            // the exit after every chunk; what comes later is dropped
            let d = lock(&s.deliver).take();
            match d {
                Some(d) => d(Event::Exit(code)),
                None => s.running.store(false, Ordering::Release),
            }
            *lock(&s.exited) = true;
            s.exited_cv.notify_all();
        })
        .map_err(|e| e.to_string())?;
    Ok(st)
}

fn exit_code_of(s: std::process::ExitStatus) -> i32 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = s.signal() {
            return 128 + sig;
        }
    }
    s.code().unwrap_or(-1)
}

// ---- the frame thread's side ----

type OnText = Box<dyn FnMut(&mut Cx, &str)>;
type OnExit = Box<dyn FnMut(&mut Cx, i32)>;

#[derive(Default)]
struct Callbacks {
    out: Option<OnText>,
    err: Option<OnText>,
    exit: Option<OnExit>,
    state: Option<std::sync::Weak<State>>,
}

thread_local! {
    static CALLBACKS: RefCell<HashMap<u64, Callbacks>> = RefCell::new(HashMap::new());
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// On the frame thread: one event of process `id`.
fn dispatch(cx: &mut Cx, id: u64, e: Event) {
    let taken = CALLBACKS.with(|c| c.borrow_mut().get_mut(&id).map(std::mem::take));
    let Some(mut cbs) = taken else { return };
    match &e {
        Event::Out(false, t) => {
            if let Some(f) = cbs.out.as_mut() {
                f(cx, t);
            }
        }
        Event::Out(true, t) => {
            if let Some(f) = cbs.err.as_mut() {
                f(cx, t);
            }
        }
        Event::Exit(code) => {
            if let Some(st) = cbs.state.as_ref().and_then(std::sync::Weak::upgrade) {
                st.running.store(false, Ordering::Release);
            }
            if let Some(f) = cbs.exit.as_mut() {
                f(cx, *code);
            }
        }
    }
    // put back, unless the handle went (or a callback replaced them) meanwhile
    CALLBACKS.with(|c| {
        if let Some(slot) = c.borrow_mut().get_mut(&id) {
            if slot.out.is_none() {
                slot.out = cbs.out;
            }
            if slot.err.is_none() {
                slot.err = cbs.err;
            }
            if slot.exit.is_none() {
                slot.exit = cbs.exit;
            }
            if slot.state.is_none() {
                slot.state = cbs.state;
            }
        }
    });
}

/// A started program. Dropping the handle kills it and stops its callbacks (detach()
/// first to let it live).
pub struct Process {
    st: Option<Arc<State>>,
    id: u64,
    error: String,
}

impl Default for Process {
    fn default() -> Process {
        Process { st: None, id: 0, error: String::new() }
    }
}

impl Process {
    /// Starts it; on_* callbacks run on the frame thread. Not valid() (and error() says
    /// why) when it could not.
    pub fn start(cx: &mut Cx, options: &Options) -> Process {
        let poster: Poster<Cx> = rdil_core::PostHost::posted(cx).poster();
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let deliver: Deliver = Box::new(move |e| poster.post(move |cx| dispatch(cx, id, e)));
        match spawn(options, Some(deliver)) {
            Ok(st) => {
                CALLBACKS.with(|c| c.borrow_mut().insert(id, Callbacks { state: Some(Arc::downgrade(&st)), ..Default::default() }));
                Process { st: Some(st), id, error: String::new() }
            }
            Err(e) => Process { st: None, id: 0, error: e },
        }
    }

    pub fn valid(&self) -> bool {
        self.st.as_ref().is_some_and(|s| s.pid > 0)
    }

    /// Why start() failed, or "".
    pub fn error(&self) -> &str {
        &self.error
    }

    pub fn pid(&self) -> u32 {
        self.st.as_ref().map_or(0, |s| s.pid)
    }

    /// From start until on_exit has been called back.
    pub fn running(&self) -> bool {
        self.st.as_ref().is_some_and(|s| s.running.load(Ordering::Acquire))
    }

    /// What it exited with, once it has (-1 before; a killed program: 1 on Windows,
    /// 128 + the signal elsewhere).
    pub fn exit_code(&self) -> i32 {
        self.st.as_ref().map_or(-1, |s| s.exit_code.load(Ordering::Acquire))
    }

    /// Queued for its standard input; false once the input is closed or it has gone.
    pub fn write(&self, bytes: &[u8]) -> bool {
        let Some(st) = &self.st else { return false };
        lock(&st.stdin).as_ref().is_some_and(|tx| tx.send(bytes.to_vec()).is_ok())
    }

    pub fn close_stdin(&self) {
        if let Some(st) = &self.st {
            *lock(&st.stdin) = None;
        }
    }

    /// Ends it now; on_exit still follows.
    pub fn kill(&self) {
        if let Some(st) = &self.st {
            st.kill_now();
        }
    }

    /// Asks it to end (SIGTERM); false on Windows, which has no such request for a
    /// program without a window.
    pub fn terminate(&self) -> bool {
        #[cfg(unix)]
        if let Some(st) = &self.st {
            let c = lock(&st.child);
            return c.is_some() && rdil_sys::process::terminate(st.pid);
        }
        false
    }

    /// Blocks until it has exited, `timeout_ms` at most: true when it has (or was never
    /// started). on_exit still comes, posted.
    pub fn wait_for_exit(&self, timeout_ms: u32) -> bool {
        let Some(st) = &self.st else { return true };
        let g = lock(&st.exited);
        let (g, _) = st.exited_cv.wait_timeout_while(g, Duration::from_millis(u64::from(timeout_ms)), |e| !*e).unwrap_or_else(|e| e.into_inner());
        *g
    }

    /// Gives it up: no callback runs again and it is not killed when the handle goes;
    /// what it still writes is read and dropped. One started with kill_with_parent still
    /// dies with this process.
    pub fn detach(&mut self) {
        if let Some(st) = &self.st {
            st.detached.store(true, Ordering::Release);
            *lock(&st.deliver) = None;
        }
        CALLBACKS.with(|c| c.borrow_mut().remove(&self.id));
    }

    fn with_callbacks(&self, f: impl FnOnce(&mut Callbacks)) {
        CALLBACKS.with(|c| {
            if let Some(cb) = c.borrow_mut().get_mut(&self.id) {
                f(cb);
            }
        });
    }

    /// Each replaces the last of its kind. Frame thread only.
    pub fn on_stdout(&self, f: impl FnMut(&mut Cx, &str) + 'static) {
        self.with_callbacks(|c| c.out = Some(Box::new(f)));
    }

    pub fn on_stderr(&self, f: impl FnMut(&mut Cx, &str) + 'static) {
        self.with_callbacks(|c| c.err = Some(Box::new(f)));
    }

    pub fn on_exit(&self, f: impl FnMut(&mut Cx, i32) + 'static) {
        self.with_callbacks(|c| c.exit = Some(Box::new(f)));
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if let Some(st) = &self.st
            && !st.detached.load(Ordering::Acquire)
        {
            *lock(&st.deliver) = None;
            st.kill_now();
            CALLBACKS.with(|c| c.borrow_mut().remove(&self.id));
        }
    }
}

/// Runs it to the end (`timeout_ms` at most) and collects both streams, on the calling
/// thread (any thread). On a timeout it is killed, or with `kill_on_timeout` false walked
/// away from.
pub fn run(options: &Options, timeout_ms: u32, kill_on_timeout: bool) -> RunResult {
    struct Ctx {
        out: String,
        code: Option<i32>,
    }
    let ctx = Arc::new((Mutex::new(Ctx { out: String::new(), code: None }), Condvar::new()));
    let c2 = ctx.clone();
    let deliver: Deliver = Box::new(move |e| {
        let mut g = lock(&c2.0);
        match e {
            // 16 MB is far past any answer a question to a tool has
            Event::Out(_, t) if g.out.len() < 16 << 20 => g.out.push_str(&t),
            Event::Out(..) => {}
            Event::Exit(code) => {
                g.code = Some(code);
                c2.1.notify_all();
            }
        }
    });
    let st = match spawn(options, Some(deliver)) {
        Ok(st) => st,
        Err(e) => return RunResult { error: e, exit_code: -1, ..Default::default() },
    };
    *lock(&st.stdin) = None;
    let mut r = RunResult { started: true, exit_code: -1, ..Default::default() };
    let g = lock(&ctx.0);
    let (mut g, _) = ctx.1.wait_timeout_while(g, Duration::from_millis(u64::from(timeout_ms)), |c| c.code.is_none()).unwrap_or_else(|e| e.into_inner());
    if g.code.is_none() {
        r.timed_out = true;
        if kill_on_timeout {
            drop(g);
            st.kill_now();
            g = lock(&ctx.0);
            g = ctx.1.wait_timeout_while(g, Duration::from_secs(2), |c| c.code.is_none()).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
    r.output = g.out.clone();
    r.exit_code = g.code.unwrap_or(-1);
    if g.code.is_none() {
        // still running: walked away from (its output dropped from now on)
        st.detached.store(true, Ordering::Release);
        *lock(&st.deliver) = None;
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_line_quoting_round_trips() {
        let cases: Vec<Vec<String>> = vec![
            vec!["a".into(), "b c".into(), "".into()],
            vec!["say \"hi\"".into(), "C:\\path with\\".into(), "back\\\\slash".into()],
            vec!["tab\there".into(), "trail\\".into()],
        ];
        for argv in cases {
            assert_eq!(split_command_line(&join_command_line(&argv)), argv);
        }
        assert_eq!(split_command_line("a \"b \"\"c\"\" d\""), vec!["a", "b \"c\" d"]);
        assert_eq!(join_quoted(&["x&y".into()], 0), "\"x&y\"");
    }

    #[test]
    fn text_arrives_whole_across_chunks() {
        let mut c = Utf8Carry::default();
        let b = "aé€".as_bytes();
        let mut got = String::new();
        for x in b {
            got.push_str(&c.push(&[*x]));
        }
        assert_eq!(got, "aé€");
    }

    #[test]
    fn batch_files_are_known() {
        assert!(is_batch_file("x.BAT"));
        assert!(is_batch_file("C:\\a\\x.cmd. "));
        assert!(!is_batch_file("x.exe"));
    }
}
