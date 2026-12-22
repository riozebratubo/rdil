//! Tasks for the frame thread (DIL's `dil::post`).
//!
//! - From the frame thread: `cx.posted().post_local(f)`. `f` may hold anything,
//!   `Rc`s included.
//! - From any thread: a `Poster` (`cx.posted().poster()`, Clone + Send) posts a
//!   `FnOnce(&mut C) + Send` and wakes the host, so an idle app draws one frame for it.
//!   This is how a worker hands a result back to a screen.
//!
//! `run_posted(cx)` runs what was posted before it started: the frame thread's tasks
//! and the other threads' tasks, each in the order they were posted. A task posted while
//! they run waits for the next call, so a task that re-posts itself is not an endless
//! loop.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

type LocalTask<C> = Box<dyn FnOnce(&mut C)>;
type SendTask<C> = Box<dyn FnOnce(&mut C) + Send>;
type Wake = Arc<dyn Fn() + Send + Sync>;

/// A context that holds posted tasks.
pub trait PostHost: Sized + 'static {
    fn posted(&mut self) -> &mut Posted<Self>;
}

struct Remote<C> {
    queue: Mutex<VecDeque<SendTask<C>>>,
    pending: AtomicBool,
    wake: Mutex<Option<Wake>>,
}

/// The tasks waiting for the frame thread.
pub struct Posted<C> {
    local: VecDeque<LocalTask<C>>,
    remote: Arc<Remote<C>>,
}

impl<C> core::fmt::Debug for Posted<C> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Posted({} local)", self.local.len())
    }
}

impl<C: 'static> Default for Posted<C> {
    fn default() -> Self {
        Self::new()
    }
}

impl<C: 'static> Posted<C> {
    pub fn new() -> Self {
        Posted {
            local: VecDeque::new(),
            remote: Arc::new(Remote {
                queue: Mutex::new(VecDeque::new()),
                pending: AtomicBool::new(false),
                wake: Mutex::new(None),
            }),
        }
    }

    /// Posts from the frame thread.
    pub fn post_local(&mut self, f: impl FnOnce(&mut C) + 'static) {
        self.local.push_back(Box::new(f));
    }

    /// Something any thread can post with.
    pub fn poster(&self) -> Poster<C> {
        Poster(self.remote.clone())
    }

    /// What the host calls when another thread posts: wake the loop for a frame.
    pub fn set_wake(&mut self, wake: impl Fn() + Send + Sync + 'static) {
        *lock(&self.remote.wake) = Some(Arc::new(wake));
    }

    /// Whether anything waits to run.
    pub fn has_pending(&self) -> bool {
        !self.local.is_empty() || self.remote.pending.load(Ordering::Acquire)
    }

    /// Drops everything waiting, without running it (a test screen's teardown).
    pub fn clear(&mut self) {
        self.local.clear();
        lock(&self.remote.queue).clear();
        self.remote.pending.store(false, Ordering::Release);
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    // a task that panicked while posting cannot leave the queue half-changed (push is
    // the only thing done under the lock), so a poisoned lock is still usable
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// Posts to the frame thread from any thread. Clone + Send + Sync.
pub struct Poster<C>(Arc<Remote<C>>);

impl<C> Clone for Poster<C> {
    fn clone(&self) -> Self {
        Poster(self.0.clone())
    }
}

impl<C> core::fmt::Debug for Poster<C> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Poster")
    }
}

impl<C: 'static> Poster<C> {
    /// Runs `f` on the frame thread at the top of the next frame, and wakes the host.
    pub fn post(&self, f: impl FnOnce(&mut C) + Send + 'static) {
        lock(&self.0.queue).push_back(Box::new(f));
        self.0.pending.store(true, Ordering::Release);
        let wake = lock(&self.0.wake).clone();
        if let Some(w) = wake {
            w();
        }
    }
}

impl<C> Poster<C> {
    /// Wakes the host for a frame without posting anything (DIL's wake_host): what a
    /// thread that must not allocate (an audio callback) calls when a frame task has work.
    pub fn wake(&self) {
        let wake = lock(&self.0.wake).clone();
        if let Some(w) = wake {
            w();
        }
    }
}

/// Runs what was posted before this call started. Returns how many tasks ran.
pub fn run_posted<C: PostHost>(cx: &mut C) -> usize {
    let local = core::mem::take(&mut cx.posted().local);
    let remote = {
        let r = cx.posted().remote.clone();
        let mut q = lock(&r.queue);
        r.pending.store(false, Ordering::Release);
        core::mem::take(&mut *q)
    };
    let n = local.len() + remote.len();
    for t in remote {
        t(cx);
    }
    for t in local {
        t(cx);
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Cx {
        posted: Posted<Cx>,
        log: Vec<i32>,
    }
    impl PostHost for Cx {
        fn posted(&mut self) -> &mut Posted<Self> {
            &mut self.posted
        }
    }

    #[test]
    fn local_in_order_and_reposting_waits() {
        let mut cx = Cx::default();
        cx.posted.post_local(|cx| cx.log.push(1));
        cx.posted.post_local(|cx| {
            cx.log.push(2);
            cx.posted.post_local(|cx| cx.log.push(3));
        });
        assert_eq!(run_posted(&mut cx), 2);
        assert_eq!(cx.log, [1, 2]);
        assert!(cx.posted.has_pending());
        run_posted(&mut cx);
        assert_eq!(cx.log, [1, 2, 3]);
        assert!(!cx.posted.has_pending());
    }

    #[test]
    fn from_threads_with_wake() {
        use std::sync::atomic::AtomicUsize;
        let mut cx = Cx::default();
        let woken = Arc::new(AtomicUsize::new(0));
        let w = woken.clone();
        cx.posted.set_wake(move || {
            w.fetch_add(1, Ordering::SeqCst);
        });
        let p = cx.posted.poster();
        let threads: Vec<_> = (0..4)
            .map(|i| {
                let p = p.clone();
                std::thread::spawn(move || p.post(move |cx: &mut Cx| cx.log.push(i)))
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        assert!(cx.posted.has_pending());
        assert_eq!(run_posted(&mut cx), 4);
        cx.log.sort();
        assert_eq!(cx.log, [0, 1, 2, 3]);
        assert_eq!(woken.load(Ordering::SeqCst), 4);
    }

    #[test]
    fn clear_drops_without_running() {
        let mut cx = Cx::default();
        cx.posted.post_local(|cx| cx.log.push(1));
        cx.posted.poster().post(|cx: &mut Cx| cx.log.push(2));
        cx.posted.clear();
        assert_eq!(run_posted(&mut cx), 0);
        assert!(cx.log.is_empty());
    }
}
