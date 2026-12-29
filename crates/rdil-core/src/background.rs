//! Slow work off the frame thread, its answer back on it (DIL's `dil::async` and
//! `dil::Alive`).
//!
//! ```ignore
//! // work: a background thread.  done: the frame thread, with what work returned.
//! background::run(cx, move || count_words(&path), |cx, words| Stats::set_words(cx, words));
//!
//! // With an owner: no answer once the owner has gone.
//! background::run_owned(cx, &self.alive, move || load_profile(id), |cx, p| show(cx, p));
//!
//! // In order, on a worker of the app's own (one database connection, one device).
//! background::run_on(cx, &mut db_worker, move || read_row(id), |cx, row| { /* ... */ });
//! ```
//!
//! What it stands for: a thread, a `Poster::post` back, and the question of whether what
//! the answer is for still exists. `work` runs on a background thread for as long as it
//! needs and returns anything `Send`; `done` is called with it on the frame thread, at
//! the top of a frame, with the context. `done` never leaves the frame thread, so it may
//! hold `Rc`s and anything else that is not `Send`: only the result travels.
//!
//! An owner is an [`Alive`], a field of what the answer is for. When it has been dropped
//! by the time the answer arrives, `done` is dropped unrun, there on the frame thread.
//! The work itself is not interrupted; work that should stop early reads a flag of the
//! app's own. For work that reports as it goes, `alive.post(&poster, f)` from the
//! worker is a post that is dropped the same way.
//!
//! Without a worker the work runs on a small pool every call shares: threads started as
//! work arrives (one per core, eight at most), each ending when there is no more, so an
//! idle app holds none and nothing waits to be joined when the program ends. Work starts
//! in the order given and ends in any order; for work that must run in order, name a
//! `SerialWorker`.
//!
//! Call the `run*` functions from the frame thread: that is where `done` is kept.

use crate::hash::FxHashMap;
use crate::post::{PostHost, Poster};
use crate::worker::SerialWorker;
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};

type Task = Box<dyn FnOnce() + Send>;

// ---- the pool --------------------------------------------------------------------------

struct Pool {
    state: Mutex<PoolState>,
    most: usize,
}

#[derive(Default)]
struct PoolState {
    waiting: VecDeque<Task>,
    threads: usize,
}

fn pool() -> &'static Pool {
    static POOL: OnceLock<Pool> = OnceLock::new();
    POOL.get_or_init(|| {
        let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
        Pool { state: Mutex::new(PoolState::default()), most: cores.clamp(2, 8) }
    })
}

fn guard<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // (a task is taken or added under the lock and run outside it: a panic in one leaves
    // the queue whole)
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// A pool thread's whole life: work while there is some, then gone. No condition to wait
/// on, so nothing to wake or join when the program ends.
fn drain() {
    let p = pool();
    loop {
        let task = {
            let mut s = guard(&p.state);
            match s.waiting.pop_front() {
                Some(t) => t,
                None => {
                    s.threads -= 1;
                    return;
                }
            }
        };
        task();
    }
}

fn on_pool(task: Task) {
    let p = pool();
    let start = {
        let mut s = guard(&p.state);
        s.waiting.push_back(task);
        // one more thread while there are fewer than may be: a thread about to end holds
        // this lock when it finds the queue empty, so it cannot have missed this task
        let start = s.threads < p.most;
        if start {
            s.threads += 1;
        }
        start
    };
    if start && std::thread::Builder::new().name("rdil-background".into()).spawn(drain).is_err() {
        // (no thread to be had: the task waits for one that is running, or for the next call)
        guard(&p.state).threads -= 1;
    }
}

/// How many of the pool's threads are alive now, and how much work waits for one: for a
/// test, or an app that says "busy".
pub fn running() -> usize {
    guard(&pool().state).threads
}

pub fn waiting() -> usize {
    guard(&pool().state).waiting.len()
}

// ---- what waits on the frame thread ----------------------------------------------------

thread_local! {
    /// Each call's `done`, by its number, until its answer arrives: on the frame thread,
    /// so it need not be `Send`.
    static DONE: RefCell<FxHashMap<u64, Box<dyn Any>>> = RefCell::new(FxHashMap::default());
    static NEXT: Cell<u64> = const { Cell::new(1) };
}

type Done<C, R> = Box<dyn FnOnce(&mut C, R)>;

fn keep<C: 'static, R: 'static>(done: Done<C, R>) -> u64 {
    let id = NEXT.with(|n| n.replace(n.get() + 1));
    DONE.with(|d| d.borrow_mut().insert(id, Box::new(done)));
    id
}

fn take<C: 'static, R: 'static>(id: u64) -> Option<Done<C, R>> {
    // (taken out before it is called: `done` may start more work)
    let boxed = DONE.with(|d| d.borrow_mut().remove(&id))?;
    boxed.downcast::<Done<C, R>>().ok().map(|b| *b)
}

fn start<C, R>(cx: &mut C, run: impl FnOnce(Task), owner: Option<Weak<()>>, work: impl FnOnce() -> R + Send + 'static, done: impl FnOnce(&mut C, R) + 'static)
where
    C: PostHost,
    R: Send + 'static,
{
    let id = keep::<C, R>(Box::new(done));
    let poster = cx.posted().poster();
    run(Box::new(move || {
        let result = work();
        poster.post(move |cx: &mut C| {
            let Some(done) = take::<C, R>(id) else { return };
            // (an owner gone: `done` is dropped here, unrun)
            if owner.is_none_or(|o| o.upgrade().is_some()) {
                done(cx, result);
            }
        });
    }));
}

/// `work()` on a background thread, then `done(cx, what it returned)` on the frame thread.
pub fn run<C, R>(cx: &mut C, work: impl FnOnce() -> R + Send + 'static, done: impl FnOnce(&mut C, R) + 'static)
where
    C: PostHost,
    R: Send + 'static,
{
    start(cx, on_pool, None, work, done);
}

/// ...and `done` only while `owner` lives.
pub fn run_owned<C, R>(cx: &mut C, owner: &Alive, work: impl FnOnce() -> R + Send + 'static, done: impl FnOnce(&mut C, R) + 'static)
where
    C: PostHost,
    R: Send + 'static,
{
    start(cx, on_pool, Some(owner.mark()), work, done);
}

/// The same, the work on `worker`'s own thread, after what was posted to it before.
pub fn run_on<C, R>(cx: &mut C, worker: &mut SerialWorker, work: impl FnOnce() -> R + Send + 'static, done: impl FnOnce(&mut C, R) + 'static)
where
    C: PostHost,
    R: Send + 'static,
{
    start(cx, |t| worker.post(t), None, work, done);
}

pub fn run_on_owned<C, R>(cx: &mut C, worker: &mut SerialWorker, owner: &Alive, work: impl FnOnce() -> R + Send + 'static, done: impl FnOnce(&mut C, R) + 'static)
where
    C: PostHost,
    R: Send + 'static,
{
    start(cx, |t| worker.post(t), Some(owner.mark()), work, done);
}

// ---- Alive -----------------------------------------------------------------------------

/// A mark that its owner is still there, for what another thread hands back to it: a
/// field of the object the answers are for. Cloning one gives the clone a life of its own.
#[derive(Debug)]
pub struct Alive(Arc<()>);

impl Default for Alive {
    fn default() -> Self {
        Alive(Arc::new(()))
    }
}

impl Clone for Alive {
    fn clone(&self) -> Self {
        Alive::default()
    }
}

impl Alive {
    pub fn new() -> Self {
        Self::default()
    }

    /// What `post` checks, for a callback the app carries further itself:
    /// `if mark.upgrade().is_some() { ... }`.
    pub fn mark(&self) -> Weak<()> {
        Arc::downgrade(&self.0)
    }

    /// Something a worker can post through: it holds only the mark.
    pub fn poster<C: 'static>(&self, poster: &Poster<C>) -> AlivePoster<C> {
        AlivePoster { mark: self.mark(), poster: poster.clone() }
    }

    /// From the thread that holds the owner: `f` on the frame thread at the top of the
    /// next frame, unless this has been dropped by then.
    pub fn post<C: 'static>(&self, poster: &Poster<C>, f: impl FnOnce(&mut C) + Send + 'static) {
        self.poster(poster).post(f);
    }
}

/// An [`Alive`]'s mark and a `Poster`, for a worker: Clone + Send.
pub struct AlivePoster<C> {
    mark: Weak<()>,
    poster: Poster<C>,
}

impl<C> Clone for AlivePoster<C> {
    fn clone(&self) -> Self {
        AlivePoster { mark: self.mark.clone(), poster: self.poster.clone() }
    }
}

impl<C: 'static> AlivePoster<C> {
    /// From any thread: `f` on the frame thread, if the owner is still there then.
    pub fn post(&self, f: impl FnOnce(&mut C) + Send + 'static) {
        let mark = self.mark.clone();
        self.poster.post(move |cx| {
            if mark.upgrade().is_some() {
                f(cx);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::post::{Posted, run_posted};
    use std::rc::Rc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    #[derive(Default)]
    struct Cx {
        posted: Posted<Cx>,
        got: Vec<i32>,
    }
    impl PostHost for Cx {
        fn posted(&mut self) -> &mut Posted<Self> {
            &mut self.posted
        }
    }

    /// Runs what was posted until `until` holds, as a frame loop would.
    fn pump(cx: &mut Cx, until: impl Fn(&Cx) -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs(5);
        while !until(cx) && Instant::now() < end {
            run_posted(cx);
            std::thread::sleep(Duration::from_millis(1));
        }
        run_posted(cx);
        until(cx)
    }

    #[test]
    fn the_result_comes_back_on_the_calling_thread() {
        let mut cx = Cx::default();
        let here = std::thread::current().id();
        let worked = Arc::new(Mutex::new(None));
        let w = worked.clone();
        // (an Rc in `done`: it never leaves this thread)
        let seen = Rc::new(Cell::new(false));
        let s = seen.clone();
        run(
            &mut cx,
            move || {
                *w.lock().unwrap() = Some(std::thread::current().id());
                6 * 7
            },
            move |cx: &mut Cx, v| {
                assert_eq!(std::thread::current().id(), here);
                s.set(true);
                cx.got.push(v);
            },
        );
        assert!(pump(&mut cx, |cx| !cx.got.is_empty()));
        assert_eq!(cx.got, [42]);
        assert!(seen.get());
        assert_ne!(worked.lock().unwrap().unwrap(), here);
    }

    #[test]
    fn an_owner_takes_the_answer_while_it_lives() {
        let mut cx = Cx::default();
        let alive = Alive::new();
        run_owned(&mut cx, &alive, || 3, |cx: &mut Cx, v| cx.got.push(v));
        assert!(pump(&mut cx, |cx| !cx.got.is_empty()));
        assert_eq!(cx.got, [3]);
    }

    #[test]
    fn an_owner_gone_first_drops_the_answer() {
        let mut cx = Cx::default();
        let release = Arc::new(AtomicBool::new(false));
        let r = release.clone();
        let held = Rc::new(());
        let h = held.clone();
        let alive = Alive::new();
        run_owned(
            &mut cx,
            &alive,
            move || {
                while !r.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(1));
                }
                1
            },
            move |cx: &mut Cx, v| {
                let _keep = &h;
                cx.got.push(v);
            },
        );
        drop(alive); // gone while the work still runs
        release.store(true, Ordering::SeqCst);
        // something started after it: when this is back, the first has been through
        run(&mut cx, || 9, |cx: &mut Cx, v| cx.got.push(v));
        assert!(pump(&mut cx, |cx| cx.got.contains(&9)));
        for _ in 0..20 {
            run_posted(&mut cx);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(cx.got, [9]);
        // what `done` held went with it, here
        assert_eq!(Rc::strong_count(&held), 1);
    }

    #[test]
    fn a_workers_queue_keeps_the_order() {
        let mut cx = Cx::default();
        let mut w = SerialWorker::new();
        for i in 0..20 {
            run_on(&mut cx, &mut w, move || i, |cx: &mut Cx, v| cx.got.push(v));
        }
        assert!(pump(&mut cx, |cx| cx.got.len() == 20));
        assert_eq!(cx.got, (0..20).collect::<Vec<_>>());
    }

    #[test]
    fn many_at_once_all_come_back() {
        let mut cx = Cx::default();
        let sum = Arc::new(AtomicUsize::new(0));
        let n = 200;
        for i in 1..=n {
            let s = sum.clone();
            run(
                &mut cx,
                move || {
                    s.fetch_add(i, Ordering::SeqCst);
                    i as i32
                },
                |cx: &mut Cx, v| cx.got.push(v),
            );
        }
        assert!(pump(&mut cx, |cx| cx.got.len() == n));
        assert_eq!(sum.load(Ordering::SeqCst), n * (n + 1) / 2);
    }

    #[test]
    fn an_alive_post_runs_while_its_owner_is_there_and_not_after() {
        let mut cx = Cx::default();
        let poster = cx.posted.poster();
        let alive = Alive::new();
        alive.post(&poster, |cx: &mut Cx| cx.got.push(1));
        run_posted(&mut cx);
        assert_eq!(cx.got, [1]);

        // from another thread, as a worker reports
        let through = alive.poster(&poster);
        std::thread::spawn(move || through.post(|cx: &mut Cx| cx.got.push(10))).join().unwrap();
        run_posted(&mut cx);
        assert_eq!(cx.got, [1, 10]);

        // posted, and the owner gone before the frame thread gets to it
        alive.post(&poster, |cx: &mut Cx| cx.got.push(100));
        drop(alive);
        run_posted(&mut cx);
        assert_eq!(cx.got, [1, 10]);

        // a clone has a life of its own
        let first = Alive::new();
        let second = first.clone();
        second.post(&poster, |cx: &mut Cx| cx.got.push(1000));
        drop(first);
        run_posted(&mut cx);
        assert_eq!(cx.got, [1, 10, 1000]);
    }
}
