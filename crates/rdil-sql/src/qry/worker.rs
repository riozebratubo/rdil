//! Threads (DIL's dil_sql_qry_async.cpp): a [`Home`] (a `connection: per_thread`
//! database: one connection for each thread that runs a query on it), and the workers
//! [`submit`] queues jobs on -- one thread for each database file, with a connection of its
//! own, closed when it has been idle a while. A job's `deliver` runs on the frame thread,
//! at the top of the next frame (the worker posts through the context's poster; a program
//! with no frame calls [`pump`]).

use super::{set_failure, Clock, Failure, Outcome};
use crate::{Database, Options};
use rdil_core::post::Poster;
use rdil_core::PostHost;
use rdil_ui::Cx;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

fn lock<T: ?Sized>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

// ---- a Home ----

static HOME_GENERATION: AtomicU64 = AtomicU64::new(0);
static HOME_IDS: AtomicU64 = AtomicU64::new(0);

#[derive(Default)]
struct HomeState {
    path: String,
    options: Options,
    open: bool,
    generation: u64,
}

/// Where a `connection: per_thread` database is, remembered once by open(), and one
/// connection for each thread that runs a query on it.
pub struct Home {
    id: u64,
    st: Mutex<HomeState>,
}

impl Default for Home {
    fn default() -> Self {
        Home::new()
    }
}

thread_local! {
    /// This thread's connections, by Home: (generation, connection).
    static THREAD_CONNS: std::cell::RefCell<HashMap<u64, (u64, Database)>> = std::cell::RefCell::new(HashMap::new());
}

impl Home {
    pub fn new() -> Home {
        Home { id: HOME_IDS.fetch_add(1, Ordering::Relaxed) + 1, st: Mutex::new(HomeState::default()) }
    }

    pub fn is_open(&self) -> bool {
        lock(&self.st).open
    }

    /// Where it is pointed, and how it was opened; None when it is not open.
    pub fn place(&self) -> Option<(String, Options)> {
        let s = lock(&self.st);
        s.open.then(|| (s.path.clone(), s.options))
    }

    /// This thread's connection, opened on first use, for the length of `f`.
    pub fn with_connection<R>(&self, f: impl FnOnce(&mut Database) -> R) -> Result<R, String> {
        let (path, options, generation) = {
            let s = lock(&self.st);
            if !s.open {
                return Err("the database is not open: call open(path) once first".into());
            }
            (s.path.clone(), s.options, s.generation)
        };
        THREAD_CONNS.with(|t| {
            let mut t = t.borrow_mut();
            let e = t.entry(self.id).or_insert_with(|| (0, Database::new()));
            if !(e.1.is_open() && e.0 == generation) {
                if !e.1.open(&path, options) {
                    return Err(format!("cannot open {path}: {}", e.1.error()));
                }
                e.0 = generation;
            }
            Ok(f(&mut e.1))
        })
    }

    /// Remembers the file and opens this thread's connection to it (so a bad path is said
    /// here). Calling it again re-points every thread.
    pub fn open(&self, path: &str, options: Options) -> Outcome {
        let mut o = Outcome::default();
        let clk = Clock::new();
        {
            let mut s = lock(&self.st);
            s.path = path.to_string();
            s.options = options;
            s.open = true;
            s.generation = HOME_GENERATION.fetch_add(1, Ordering::Relaxed) + 1;
        }
        if let Err(why) = self.with_connection(|_| ()) {
            lock(&self.st).open = false;
            set_failure(&mut o, &clk, Failure::NotOpen, why);
            return o;
        }
        o.success = true;
        o.elapsed_us = clk.elapsed_us();
        o
    }

    /// Forgets the file and closes this thread's connection; the others close theirs the
    /// next time they look.
    pub fn close(&self) {
        let was = {
            let mut s = lock(&self.st);
            let was = if s.open { s.path.clone() } else { String::new() };
            s.open = false;
            s.generation = HOME_GENERATION.fetch_add(1, Ordering::Relaxed) + 1;
            was
        };
        if !was.is_empty() {
            release_connections(Some(&was));
        }
        THREAD_CONNS.with(|t| {
            t.borrow_mut().remove(&self.id);
        });
    }
}

/// What a query is to run on: the file to open a connection to.
#[derive(Clone, Debug, Default)]
pub struct Target {
    pub path: String,
    pub options: Options,
    /// a per_thread database nobody has open()ed
    pub closed: bool,
}

impl Target {
    pub fn of(db: &Database) -> Target {
        Target { path: db.path().to_string(), options: *db.options(), closed: !db.is_open() }
    }
    pub fn of_home(h: &Home) -> Target {
        match h.place() {
            Some((path, options)) => Target { path, options, closed: false },
            None => Target { closed: true, ..Default::default() },
        }
    }
}

/// One unit of work for the worker.
pub struct Job {
    /// on the worker, on its connection
    pub work: Box<dyn FnOnce(&mut Database) + Send>,
    /// on the worker (or at once), when it has none to give
    pub fail: Box<dyn FnOnce(Failure, String) + Send>,
    /// on the frame thread, unless cancelled
    pub deliver: Box<dyn FnOnce(&mut Cx)>,
}

struct JobState {
    id: u64,
    worker: Mutex<Option<Arc<Worker>>>,
    cancelled: AtomicBool,
    /// counted out of in_flight(): delivered, dropped or cancelled
    retired: AtomicBool,
}

struct Queued {
    state: Arc<JobState>,
    work: Box<dyn FnOnce(&mut Database) + Send>,
    fail: Box<dyn FnOnce(Failure, String) + Send>,
    poster: Poster<Cx>,
}

#[derive(Default)]
struct WorkerState {
    queue: std::collections::VecDeque<Queued>,
    running: Option<u64>,
    running_interrupt: Option<crate::Interrupter>,
    alive: bool,
    drop_conn: bool,
}

struct Worker {
    st: Mutex<WorkerState>,
    cv: Condvar,
    path: String,
    options: Options,
}

static IN_FLIGHT: AtomicI32 = AtomicI32::new(0);
static IDLE_MS: AtomicI32 = AtomicI32::new(5000);
static JOB_IDS: AtomicU64 = AtomicU64::new(0);
static WORKERS: Mutex<Option<HashMap<String, Arc<Worker>>>> = Mutex::new(None);

fn retire(s: &JobState) {
    if !s.retired.swap(true, Ordering::AcqRel) {
        IN_FLIGHT.fetch_sub(1, Ordering::AcqRel);
    }
}

/// The frame thread's half: each job's deliver, by number.
/// What a delivery runs on the frame thread.
type Deliver = Box<dyn FnOnce(&mut Cx)>;

#[derive(Default)]
struct Deliveries {
    by_id: HashMap<u64, (Arc<JobState>, Deliver)>,
}

fn hand_over(poster: &Poster<Cx>, s: Arc<JobState>) {
    poster.post(move |cx: &mut Cx| {
        let entry = cx.module::<Deliveries>().by_id.remove(&s.id);
        if let Some((st, deliver)) = entry {
            if !st.cancelled.load(Ordering::Acquire) {
                deliver(cx);
            }
            retire(&st);
        }
    });
}

fn worker_loop(w: Arc<Worker>) {
    let mut conn = Database::new(); // this thread's, and nobody else's
    loop {
        let job = {
            let st = lock(&w.st);
            let (mut st, timed_out) = w.cv.wait_timeout_while(st, Duration::from_millis(IDLE_MS.load(Ordering::Relaxed) as u64), |s| s.queue.is_empty() && !s.drop_conn).unwrap_or_else(|p| p.into_inner());
            if timed_out.timed_out() && st.queue.is_empty() && !st.drop_conn {
                conn.close();
                st.alive = false;
                w.cv.notify_all();
                return;
            }
            if st.drop_conn {
                st.drop_conn = false;
                conn.close();
                w.cv.notify_all(); // release_connections() is waiting for this
            }
            let Some(job) = st.queue.pop_front() else { continue };
            if job.state.cancelled.load(Ordering::Acquire) {
                retire(&job.state);
                continue;
            }
            st.running = Some(job.state.id);
            job
        };
        let mut ready = conn.is_open();
        let mut why = String::new();
        if !ready {
            ready = conn.open(&w.path, w.options);
            if !ready {
                why = format!("the worker cannot open {}: {}", w.path, conn.error());
            }
        }
        let cancelled = {
            let mut st = lock(&w.st);
            st.running_interrupt = if ready { conn.interrupter() } else { None };
            job.state.cancelled.load(Ordering::Acquire)
        };
        let Queued { state, work, fail, poster } = job;
        if !cancelled {
            if ready {
                work(&mut conn);
            } else {
                fail(Failure::NotOpen, why);
            }
        }
        {
            let mut st = lock(&w.st);
            st.running = None;
            st.running_interrupt = None;
        }
        hand_over(&poster, state);
    }
}

/// Fills an outcome with a failure, for a job that never ran.
pub fn fail_outcome(o: &mut Outcome, why: Failure, message: impl Into<String>) {
    set_failure(o, &Clock::new(), why, message);
}

/// What submit() gives back.
#[derive(Clone, Default)]
pub struct Handle {
    s: Option<Arc<JobState>>,
}

impl std::fmt::Debug for Handle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Handle(active: {})", self.active())
    }
}

impl Handle {
    pub fn valid(&self) -> bool {
        self.s.is_some()
    }
    /// Submitted, and not yet delivered or cancelled.
    pub fn active(&self) -> bool {
        self.s.as_ref().is_some_and(|s| !s.retired.load(Ordering::Acquire) && !s.cancelled.load(Ordering::Acquire))
    }
    /// Drops the answer and, if the statement is running, interrupts it. Idempotent.
    pub fn cancel(&self) {
        let Some(s) = &self.s else { return };
        if s.cancelled.swap(true, Ordering::AcqRel) {
            return;
        }
        if let Some(w) = lock(&s.worker).clone() {
            let st = lock(&w.st);
            if st.running == Some(s.id)
                && let Some(i) = &st.running_interrupt
            {
                i.interrupt();
            }
        }
        retire(s);
    }
}

/// Queues `job` for the worker of `target`'s file.
pub fn submit(cx: &mut Cx, target: &Target, job: Job) -> Handle {
    let poster = cx.posted().poster();
    let state = Arc::new(JobState { id: JOB_IDS.fetch_add(1, Ordering::Relaxed) + 1, worker: Mutex::new(None), cancelled: AtomicBool::new(false), retired: AtomicBool::new(false) });
    IN_FLIGHT.fetch_add(1, Ordering::AcqRel);
    cx.module::<Deliveries>().by_id.insert(state.id, (state.clone(), job.deliver));
    let h = Handle { s: Some(state.clone()) };
    let memory = target.path.is_empty() || target.path == ":memory:" || target.path.starts_with("file::memory:");
    if target.closed || memory {
        let why = if target.closed { "the database is not open: call open(path) once first" } else { "run_async() needs a database file: every connection to an in-memory database is a different, empty one, so the worker's would see nothing" };
        (job.fail)(Failure::NotOpen, why.to_string());
        hand_over(&poster, state);
        return h;
    }
    let w = {
        let mut all = lock(&WORKERS);
        let key = format!("{}\n{}", target.path, if target.options.read_only { "ro" } else { "rw" });
        all.get_or_insert_with(HashMap::new).entry(key).or_insert_with(|| Arc::new(Worker { st: Mutex::new(WorkerState::default()), cv: Condvar::new(), path: target.path.clone(), options: target.options })).clone()
    };
    *lock(&state.worker) = Some(w.clone());
    let start = {
        let mut st = lock(&w.st);
        st.queue.push_back(Queued { state, work: job.work, fail: job.fail, poster });
        let start = !st.alive;
        st.alive = true;
        start
    };
    if start {
        let w2 = w.clone();
        let _ = std::thread::Builder::new().name("dil-qry-worker".into()).spawn(move || worker_loop(w2));
    } else {
        w.cv.notify_one();
    }
    h
}

/// Delivers what workers finished, on the calling thread (a program with no frame).
pub fn pump(cx: &mut Cx) {
    rdil_core::post::run_posted(cx);
}

/// Jobs submitted and neither delivered nor cancelled.
pub fn in_flight() -> i32 {
    IN_FLIGHT.load(Ordering::Acquire)
}

/// How long an idle worker waits before letting its connection go.
pub fn set_worker_idle_ms(ms: i32) {
    IDLE_MS.store(ms.max(1), Ordering::Relaxed);
}

/// Makes the workers let go of their connections to `path` (every file when None),
/// between jobs, and waits a moment for them to.
pub fn release_connections(path: Option<&str>) {
    let hit: Vec<Arc<Worker>> = lock(&WORKERS).as_ref().map_or_else(Vec::new, |all| all.values().filter(|w| path.is_none_or(|p| w.path == p)).cloned().collect());
    for w in hit {
        let mut st = lock(&w.st);
        if !st.alive {
            continue; // no thread, so no connection
        }
        st.drop_conn = true;
        w.cv.notify_all();
        let _ = w.cv.wait_timeout_while(st, Duration::from_millis(2000), |s| s.drop_conn && s.alive);
    }
}

/// The element behind DIL's `Query` (dil_query.h's QueryNode): what a screen reads while a
/// declared query runs on the worker. Only the plain facts a binding can follow are here;
/// the typed query and its Result live in the generated screen beside it. A completion
/// carries the number `begin()` gave it: one that comes back after a cancel() or a second
/// run() finds another and is dropped.
#[derive(Default)]
pub struct Node {
    token: u32,
    pub handle: Handle,
    busy: bool,
    success: bool,
    failure: i32,
    code: i32,
    message: String,
    changes: i32,
    last_rowid: i32,
    row_count: i32,
    elapsed: f32,
}

impl Node {
    /// Cancels whatever is in flight, clears the outcome and returns the number this run is
    /// known by.
    pub fn begin(&mut self) -> u32 {
        self.handle.cancel();
        self.handle = Handle::default();
        self.busy = true;
        (self.success, self.failure, self.code, self.changes, self.last_rowid, self.row_count, self.elapsed) = (false, 0, 0, 0, 0, 0, 0.0);
        self.message.clear();
        self.token = self.token.wrapping_add(1);
        self.token
    }

    pub fn current(&self, g: u32) -> bool {
        self.token == g
    }

    /// The answer landed. DIL's int is 32 bits: the rowid and the row count saturate.
    pub fn settle(&mut self, o: &super::Outcome) {
        let sat = |v: i64| v.clamp(i32::MIN as i64, i32::MAX as i64) as i32;
        self.busy = false;
        self.success = o.success;
        self.failure = o.failure as i32;
        self.code = o.sqlite_code;
        self.message = o.message.clone();
        self.changes = o.changes;
        self.last_rowid = sat(o.last_rowid);
        self.row_count = sat(o.row_count);
        self.elapsed = o.elapsed_us as f32 / 1000.0;
    }

    /// Idempotent. Nothing is reported for what it stops: a running statement is
    /// interrupted, a write already done is not undone.
    pub fn cancel(&mut self) {
        self.handle.cancel();
        self.handle = Handle::default();
        self.token = self.token.wrapping_add(1);
        self.busy = false;
    }

    pub fn busy(&self) -> bool {
        self.busy
    }
    pub fn success(&self) -> bool {
        self.success
    }
    pub fn failure(&self) -> i32 {
        self.failure
    }
    pub fn code(&self) -> i32 {
        self.code
    }
    pub fn message(&self) -> &String {
        &self.message
    }
    pub fn changes(&self) -> i32 {
        self.changes
    }
    pub fn last_rowid(&self) -> i32 {
        self.last_rowid
    }
    pub fn row_count(&self) -> i32 {
        self.row_count
    }
    /// milliseconds
    pub fn elapsed(&self) -> f32 {
        self.elapsed
    }
}

impl Drop for Node {
    fn drop(&mut self) {
        self.handle.cancel();
    }
}

/// The registry's run, on the worker (DIL's Q::run_async): the block registered under
/// `id`, filled from `params`, on the worker's connection to `db`'s file; `done` has the
/// answer on the frame thread. An unknown id answers NoQuery.
pub fn run_async(cx: &mut Cx, db: &Database, id: &str, params: super::Fields, done: impl FnOnce(&mut Cx, &super::TextResult) + 'static) -> Handle {
    let res: Arc<Mutex<super::TextResult>> = Default::default();
    let (r1, r2, r3) = (res.clone(), res.clone(), res);
    let id = id.to_string();
    let job = Job {
        work: Box::new(move |c: &mut Database| *lock(&r1) = super::run(c, &id, &params)),
        fail: Box::new(move |f, m| fail_outcome(&mut lock(&r2), f, m)),
        deliver: Box::new(move |cx: &mut Cx| {
            let r = std::mem::take(&mut *lock(&r3));
            done(cx, &r);
        }),
    };
    submit(cx, &Target::of(db), job)
}
