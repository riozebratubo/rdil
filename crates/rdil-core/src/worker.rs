//! Work off the frame thread (DIL's `dil_worker.h` and `dil_coalescer.h`).
//!
//! `SerialWorker`: one thread of its own, a queue of tasks run in order, and an optional
//! periodic tick on the same thread. For what must not block the frame thread (a BLE
//! write, a call into an audio engine). To touch a screen from a task, post to the frame
//! thread with a `post::Poster`. The thread starts with the first `post` or `tick` and
//! stops when the worker is dropped (or `stop`), which drops what is still queued.
//!
//! `Coalescer<K, V>`: the last value per key, batched for a window, plus an immediate
//! lane for values that must not wait. `put`/`put_now` from any thread; `pump` once per
//! window (typically from a worker's tick).

use crate::hash::FxHashMap;
use std::collections::VecDeque;
use std::hash::Hash;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{JoinHandle, ThreadId};
use std::time::{Duration, Instant};

type Task = Box<dyn FnOnce() + Send>;
type TickFn = Box<dyn FnMut() + Send>;

struct Tick {
    every: Duration,
    next: Instant,
    /// Taken out while it runs.
    f: Option<TickFn>,
    /// Which tick this is: a `tick()` call while one runs replaces it.
    generation: u64,
}

#[derive(Default)]
struct Inner {
    queue: VecDeque<Task>,
    tick: Option<Tick>,
    tick_generation: u64,
    stop: bool,
}

#[derive(Default)]
struct Shared {
    inner: Mutex<Inner>,
    cv: Condvar,
}

fn guard<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// One owned thread running posted tasks in order, plus an optional tick.
#[derive(Default)]
pub struct SerialWorker {
    shared: Arc<Shared>,
    thread: Option<(JoinHandle<()>, ThreadId)>,
}

impl core::fmt::Debug for SerialWorker {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "SerialWorker({})", if self.thread.is_some() { "running" } else { "idle" })
    }
}

impl SerialWorker {
    pub fn new() -> Self {
        Self::default()
    }

    fn ensure_thread(&mut self) {
        if self.thread.is_some() {
            return;
        }
        let shared = self.shared.clone();
        let h = std::thread::Builder::new()
            .name("rdil-worker".into())
            .spawn(move || run(shared))
            .expect("rdil: could not start a worker thread");
        let id = h.thread().id();
        self.thread = Some((h, id));
    }

    /// Queued to run on the worker's thread, in the order posted.
    pub fn post(&mut self, f: impl FnOnce() + Send + 'static) {
        {
            let mut g = guard(&self.shared.inner);
            if g.stop {
                return;
            }
            g.queue.push_back(Box::new(f));
        }
        self.ensure_thread();
        self.shared.cv.notify_one();
    }

    /// Runs `f` every `ms` milliseconds (at least 1) on the worker's thread, first about
    /// `ms` from now. One tick at a time: a second call replaces the first.
    pub fn tick(&mut self, ms: u64, f: impl FnMut() + Send + 'static) {
        let every = Duration::from_millis(ms.max(1));
        {
            let mut g = guard(&self.shared.inner);
            if g.stop {
                return;
            }
            g.tick_generation += 1;
            let generation = g.tick_generation;
            g.tick = Some(Tick { every, next: Instant::now() + every, f: Some(Box::new(f)), generation });
        }
        self.ensure_thread();
        self.shared.cv.notify_one();
    }

    /// Stops the tick. Queued tasks still run.
    pub fn cancel_tick(&mut self) {
        guard(&self.shared.inner).tick = None;
        self.shared.cv.notify_one();
    }

    /// Stops the thread and joins it, dropping anything queued. Safe to call twice, and
    /// from a task running on the worker itself (it then does not wait for itself).
    pub fn stop(&mut self) {
        {
            let mut g = guard(&self.shared.inner);
            g.stop = true;
            g.queue.clear();
            g.tick = None;
        }
        self.shared.cv.notify_all();
        if let Some((h, id)) = self.thread.take()
            && id != std::thread::current().id()
        {
            let _ = h.join();
        }
    }
}

impl Drop for SerialWorker {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run(shared: Arc<Shared>) {
    let mut g = guard(&shared.inner);
    loop {
        if g.stop {
            return;
        }
        // queued tasks go before a tick falling due at the same moment
        if let Some(task) = g.queue.pop_front() {
            drop(g);
            task();
            g = guard(&shared.inner);
            continue;
        }
        let now = Instant::now();
        let wait = match &mut g.tick {
            Some(t) if t.f.is_some() && t.next <= now => {
                let mut f = t.f.take();
                let generation = t.generation;
                t.next = now + t.every;
                drop(g);
                if let Some(f) = f.as_mut() {
                    f();
                }
                g = guard(&shared.inner);
                // put it back unless it was cancelled or replaced meanwhile
                if let Some(t) = g.tick.as_mut()
                    && t.generation == generation
                {
                    t.f = f;
                }
                continue;
            }
            Some(t) if t.f.is_some() => Some(t.next - now),
            _ => None,
        };
        g = match wait {
            Some(d) => shared.cv.wait_timeout(g, d).unwrap_or_else(|p| p.into_inner()).0,
            None => shared.cv.wait(g).unwrap_or_else(|p| p.into_inner()),
        };
    }
}

type FlushFn<K, V> = Box<dyn FnMut(&K, &V) + Send>;

struct Pending<K, V> {
    immediate: Vec<(K, V)>,
    batched: FxHashMap<K, V>,
}

/// Last value per key on a window, with an immediate lane (see the module).
pub struct Coalescer<K, V> {
    pending: Mutex<Pending<K, V>>,
    /// The flush callback and the containers the last pump emptied (kept for their
    /// capacity: a knob dragged for a while allocates nothing per window).
    flushing: Mutex<Flushing<K, V>>,
}

type Flushing<K, V> = (Option<FlushFn<K, V>>, Pending<K, V>);

impl<K: Eq + Hash, V> Default for Coalescer<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K, V> core::fmt::Debug for Coalescer<K, V> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Coalescer")
    }
}

impl<K: Eq + Hash, V> Coalescer<K, V> {
    pub fn new() -> Self {
        Coalescer {
            pending: Mutex::new(Pending { immediate: Vec::new(), batched: FxHashMap::default() }),
            flushing: Mutex::new((None, Pending { immediate: Vec::new(), batched: FxHashMap::default() })),
        }
    }

    pub fn on_flush(&self, f: impl FnMut(&K, &V) + Send + 'static) {
        guard(&self.flushing).0 = Some(Box::new(f));
    }

    /// Replaces whatever was pending for this key.
    pub fn put(&self, key: K, value: V) {
        guard(&self.pending).batched.insert(key, value);
    }

    /// Goes out ahead of the batch on the next pump, in call order; drops the key's
    /// batched value, which is older and would otherwise flush after it.
    pub fn put_now(&self, key: K, value: V) {
        let mut p = guard(&self.pending);
        p.batched.remove(&key);
        p.immediate.push((key, value));
    }

    /// Drops the key's batched value without queuing one.
    pub fn cancel(&self, key: &K) {
        guard(&self.pending).batched.remove(key);
    }

    /// Drops everything pending without flushing it.
    pub fn clear(&self) {
        let mut p = guard(&self.pending);
        p.batched.clear();
        p.immediate.clear();
    }

    /// Whether `put`/`put_now` queued something not yet pumped.
    pub fn is_pending(&self) -> bool {
        let p = guard(&self.pending);
        !p.immediate.is_empty() || !p.batched.is_empty()
    }

    /// Flushes: every immediate value in call order, then each batched key (in no
    /// particular order). Not from inside the flush callback.
    pub fn pump(&self) {
        let mut fl = guard(&self.flushing);
        let (flush, spare) = &mut *fl;
        {
            let mut p = guard(&self.pending);
            core::mem::swap(&mut p.immediate, &mut spare.immediate);
            core::mem::swap(&mut p.batched, &mut spare.batched);
        }
        if let Some(f) = flush.as_mut() {
            for (k, v) in &spare.immediate {
                f(k, v);
            }
            for (k, v) in &spare.batched {
                f(k, v);
            }
        }
        spare.immediate.clear();
        spare.batched.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn tasks_run_in_order_on_another_thread() {
        let (tx, rx) = mpsc::channel();
        let mut w = SerialWorker::new();
        let main = std::thread::current().id();
        for i in 0..5 {
            let tx = tx.clone();
            w.post(move || {
                assert_ne!(std::thread::current().id(), main);
                tx.send(i).unwrap();
            });
        }
        let got: Vec<i32> = (0..5).map(|_| rx.recv_timeout(Duration::from_secs(5)).unwrap()).collect();
        assert_eq!(got, [0, 1, 2, 3, 4]);
    }

    #[test]
    fn tick_fires_repeatedly_and_cancels() {
        let (tx, rx) = mpsc::channel();
        let mut w = SerialWorker::new();
        w.tick(2, move || {
            let _ = tx.send(());
        });
        for _ in 0..3 {
            rx.recv_timeout(Duration::from_secs(5)).expect("tick fired");
        }
        w.cancel_tick();
        // drain what was in flight, then nothing more arrives
        std::thread::sleep(Duration::from_millis(20));
        while rx.try_recv().is_ok() {}
        std::thread::sleep(Duration::from_millis(20));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn stop_drops_the_queue_and_post_after_stop_is_ignored() {
        let (tx, rx) = mpsc::channel::<i32>();
        let mut w = SerialWorker::new();
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let g2 = gate.clone();
        w.post(move || {
            let (m, cv) = &*g2;
            let mut open = m.lock().unwrap();
            while !*open {
                open = cv.wait(open).unwrap();
            }
        });
        let tx2 = tx.clone();
        w.post(move || tx2.send(1).unwrap());
        {
            // stop while the first task blocks: the second must be dropped
            let mut shared = guard(&w.shared.inner);
            shared.stop = true;
            shared.queue.clear();
        }
        {
            let (m, cv) = &*gate;
            *m.lock().unwrap() = true;
            cv.notify_all();
        }
        w.stop();
        w.post(move || tx.send(2).unwrap());
        assert!(rx.recv_timeout(Duration::from_millis(50)).is_err());
    }

    #[test]
    fn coalescer_keeps_last_and_immediates_first() {
        let c: Coalescer<i32, i32> = Coalescer::new();
        let out = Arc::new(Mutex::new(Vec::new()));
        let o = out.clone();
        c.on_flush(move |k, v| o.lock().unwrap().push((*k, *v)));
        c.put(1, 10);
        c.put(1, 11);
        c.put(2, 20);
        c.put_now(2, 21); // drops the batched 20
        c.put_now(3, 30);
        assert!(c.is_pending());
        c.pump();
        let mut got = out.lock().unwrap().clone();
        assert_eq!(&got[..2], &[(2, 21), (3, 30)], "immediates first, in call order");
        got.sort();
        assert_eq!(got, [(1, 11), (2, 21), (3, 30)]);
        assert!(!c.is_pending());
        c.put(4, 40);
        c.clear();
        out.lock().unwrap().clear();
        c.pump();
        assert!(out.lock().unwrap().is_empty());
    }
}
